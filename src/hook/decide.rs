//! The decision for one merge: allow, warn, or block.

use gh_pr_merge_hook::{Merge, Via};

use super::Guard;
use super::error::CheckError;
use super::github::{self, PrInfo};
use super::registry;
use super::rest;
use super::target;
use crate::config::Config;
use crate::http;
use crate::store;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Allow,
    Warn(String),
    Block(String),
}

/// What is known about the merge when a check fails.
#[derive(Default)]
struct Seen {
    repo: Option<String>,
    repo_id: Option<u64>,
    /// The directory's remotes, when the call names no repository.
    remotes: rest::Remotes,
    /// Why those remotes could not be listed.
    remote_error: Option<String>,
}

pub fn check(guard: &Guard, merge: &Merge, cwd: Option<&str>, command: &str) -> Outcome {
    let mut seen = Seen::default();
    match verify(guard, merge, cwd, command, &mut seen) {
        Ok(None) => Outcome::Allow,
        Ok(Some(message)) => Outcome::Block(message),
        Err(err) => unverified(guard.config, &seen, &err),
    }
}

fn verify(
    guard: &Guard,
    merge: &Merge,
    cwd: Option<&str>,
    command: &str,
    seen: &mut Seen,
) -> anyhow::Result<Option<String>> {
    // `gh api repos/{owner}/{repo}/...` means the repository of the directory:
    // `-R {owner}/{repo}` would be taken literally.
    let mut merge = merge.clone();
    // A call that names no repository still runs in one: keep its remotes, so
    // a failed lookup can tell that it is tracked.
    // A URL names its repository, also one of another host.
    let named = merge.repo.as_deref().is_some_and(|r| r != "{owner}/{repo}")
        || merge.pr.as_deref().is_some_and(|pr| pr.contains("://"));
    if !named
        && merge.via != Via::Mcp
        && let Some(dir) = target::merge_dir(cwd, command, merge.cd.as_deref())
    {
        match rest::remote_slugs(&dir) {
            Ok(remotes) => seen.remotes = remotes,
            Err(err) => seen.remote_error = Some(format!("{err:#}")),
        }
    }
    if merge.repo.as_deref() == Some("{owner}/{repo}") {
        // GH_REPO fills the placeholder with a repository the hook cannot read,
        // and a lookup would fill it from the directory instead.
        if command.contains("GH_REPO") {
            return Err(CheckError::UnknownRepository.into());
        }
        merge.repo = None;
    }
    let merge = &merge;
    // Record the repository the call names first, so a later failure still
    // knows it, in the form tracked.json uses.
    let in_url = merge
        .pr
        .as_deref()
        .and_then(|pr| github::PR_URL.captures(pr))
        .map(|caps| caps[1].to_owned());
    seen.repo = in_url.or_else(|| {
        merge
            .repo
            .as_deref()
            .map(|repo| rest::slug(repo).unwrap_or_else(|_| repo.to_owned()))
    });
    if merge.via == Via::GraphQl && merge.pr.is_none() {
        return Err(CheckError::UnknownGraphqlTarget.into());
    }
    if merge.via == Via::Mcp && (merge.pr.is_none() || merge.repo.is_none()) {
        return Err(CheckError::UnknownMcpTarget.into());
    }
    // An MCP call names its repository and pull request. The working directory does not apply.
    let dir = match merge.via {
        Via::Mcp => None,
        _ => target::merge_dir(cwd, command, merge.cd.as_deref()),
    };
    if dir.is_none() && !(merge.repo.is_some() && merge.pr.is_some()) {
        return Err(CheckError::UnknownDirectory.into());
    }
    let info: PrInfo = github::resolve(guard.gh, merge, dir.as_deref())?;
    seen.repo = Some(info.repo.clone());
    seen.repo_id = Some(info.repo_id);
    // The repository is known now, so the directory no longer speaks for it.
    seen.remotes = rest::Remotes::default();
    seen.remote_error = None;
    let verdict = registry::check(guard.config, guard.tokens, &info)?;
    if verdict.is_none()
        && let Some(pinned) = pinned_head(&merge.args)
        && !info.sha.starts_with(&pinned)
    {
        // gh would merge a different commit than the one FidesLayer checked.
        let short: String = info.sha.chars().take(12).collect();
        return Ok(Some(format!(
            "FidesLayer merge hook blocked this merge: --match-head-commit {pinned} is not the checked commit {short}. Retry with the approved commit. (trace code: {})\n",
            http::trace_id()
        )));
    }
    Ok(verdict)
}

/// The commit named by `--match-head-commit`, in either argument form.
fn pinned_head(args: &[String]) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--match-head-commit" {
            return iter.next().cloned();
        }
        if let Some(value) = arg.strip_prefix("--match-head-commit=") {
            return Some(value.to_owned());
        }
    }
    None
}

/// Block when the repository is tracked. Otherwise allow with a visible warning.
fn unverified(config: &Config, seen: &Seen, err: &anyhow::Error) -> Outcome {
    let tracked = store::tracked(config);
    // GitHub names ignore letter case.
    let is_tracked = |repo: &String| tracked.keys().any(|key| key.eq_ignore_ascii_case(repo));
    let by_name = seen.repo.as_ref().is_some_and(is_tracked);
    let by_id = seen
        .repo_id
        .is_some_and(|id| tracked.values().any(|v| v.as_u64() == Some(id)));
    let why = format!("{err:#}");
    // A token source can carry the code of its own failed call in its text.
    let tag = if why.contains("(trace code: ") {
        String::new()
    } else {
        let id = err
            .downcast_ref::<CheckError>()
            .and_then(CheckError::trace_id)
            .map_or_else(|| http::trace_id().to_owned(), str::to_owned);
        format!(" (trace code: {id})")
    };
    let why = match &seen.remote_error {
        Some(remote) => format!("{why}. The remotes of the directory were not read: {remote}"),
        None => why,
    };
    let why = if seen.remotes.unread.is_empty() {
        why
    } else {
        let unread = seen.remotes.unread.join(", ");
        format!("{why}. These remotes of the directory were not read: {unread}")
    };
    let subject = if by_name || by_id {
        Some("This repository is tracked.".to_owned())
    } else {
        seen.remotes.slugs.iter().find(|r| is_tracked(r)).map(|remote| {
            format!(
                "{remote}, a remote of this directory, is tracked. If the merge is for another repository, name it with -R owner/repo."
            )
        })
    };
    if let Some(subject) = subject {
        Outcome::Block(format!(
            "FidesLayer merge hook blocked this merge: {why}.\n{subject} Fix the cause, then retry.{tag}\n"
        ))
    } else {
        Outcome::Warn(format!(
            "FidesLayer merge hook could not check this merge: {why}. Allowing it.{tag}"
        ))
    }
}
