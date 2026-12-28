//! The decision for one merge: allow, warn, or block.

use std::path::PathBuf;

use gh_pr_merge_hook::{Merge, Via};

use super::Guard;
use super::error::CheckError;
use super::github::{self, PrInfo};
use super::registry;
use super::rest;
use super::target;
use crate::config::Config;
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
    /// The directory the merge runs in, read for its remotes only if the lookup fails.
    dir: Option<PathBuf>,
    /// A REST call with a `{owner}/{repo}` placeholder: `-R` does not apply to it.
    api_call: bool,
}

pub fn check(guard: &Guard, merge: &Merge, cwd: Option<&str>, command: &str) -> Outcome {
    let mut seen = Seen::default();
    match verify(guard, merge, cwd, command, &mut seen) {
        Ok(None) => Outcome::Allow,
        Ok(Some(message)) => Outcome::Block(message),
        Err(err) => {
            // Only a failed lookup leaves the repository to the directory's remotes.
            if seen.repo_id.is_none()
                && let Some(dir) = seen.dir.take()
            {
                match rest::remote_slugs(&dir) {
                    Ok(remotes) => seen.remotes = remotes,
                    Err(e) => seen.remote_error = Some(format!("{e:#}")),
                }
            }
            unverified(guard.config, &seen, &format!("{err:#}"))
        }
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
    // A call that names no repository still runs in one: keep its directory, so
    // a failed lookup can tell that it is tracked.
    // A URL names its repository, also one of another host. GH_REPO names one too.
    // GraphQL takes its repository from the query, not from GH_REPO.
    let gh_repo = if merge.via == Via::GraphQl {
        None
    } else {
        target::gh_repo_prefix(command)?
    };
    let named = merge.repo.as_deref().is_some_and(|r| r != "{owner}/{repo}")
        || merge.pr.as_deref().is_some_and(|pr| pr.contains("://"))
        || gh_repo.is_some();
    if !named && merge.via != Via::Mcp {
        seen.dir = target::merge_dir(cwd, command, merge.cd.as_deref());
    }
    if merge.repo.as_deref() == Some("{owner}/{repo}") {
        seen.api_call = true;
        match gh_repo.clone() {
            Some(repo) => merge.repo = Some(repo),
            // A GH_REPO the hook cannot read: a lookup would fill the placeholder from the directory.
            None if command.contains("GH_REPO") => {
                return Err(CheckError::UnknownRepository.into());
            }
            None => merge.repo = None,
        }
    } else if merge.repo.is_none()
        && let Some(repo) = &gh_repo
    {
        // gh reads GH_REPO as the repository of a call that names none.
        merge.repo = Some(repo.clone());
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
    // An unnamed call already read its directory above: reuse it.
    let dir = match merge.via {
        Via::Mcp => None,
        _ if !named => seen.dir.clone(),
        _ => target::merge_dir(cwd, command, merge.cd.as_deref()),
    };
    if dir.is_none() && !(merge.repo.is_some() && merge.pr.is_some()) {
        return Err(CheckError::UnknownDirectory.into());
    }
    // gh reads GH_REPO, which the hook could not read: the directory's pull request is not the one merged.
    if merge.via != Via::GraphQl && gh_repo.is_none() && command.contains("GH_REPO") {
        return Err(CheckError::UnknownRepository.into());
    }
    let info: PrInfo = github::resolve(guard.gh, merge, dir.as_deref())?;
    seen.repo = Some(info.repo.clone());
    seen.repo_id = Some(info.repo_id);
    let verdict = registry::check(guard.config, guard.tokens, &info)?;
    if verdict.is_none()
        && let Some(pinned) = pinned_head(&merge.args)
        && !info.sha.starts_with(&pinned)
    {
        // gh would merge a different commit than the one FidesLayer checked.
        let short: String = info.sha.chars().take(12).collect();
        return Ok(Some(format!(
            "FidesLayer merge hook blocked this merge: --match-head-commit {pinned} is not the checked commit {short}. Retry with the approved commit.\n"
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
fn unverified(config: &Config, seen: &Seen, why: &str) -> Outcome {
    let tracked = store::tracked(config);
    // GitHub names ignore letter case.
    let is_tracked = |repo: &String| tracked.keys().any(|key| key.eq_ignore_ascii_case(repo));
    let by_name = seen.repo.as_ref().is_some_and(is_tracked);
    let by_id = seen
        .repo_id
        .is_some_and(|id| tracked.values().any(|v| v.as_u64() == Some(id)));
    let why = match &seen.remote_error {
        Some(err) => format!("{why}. The remotes of the directory were not read: {err}"),
        None => why.to_owned(),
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
            let fix = if seen.api_call {
                "merge with gh pr merge <number> -R owner/repo instead"
            } else {
                "name it with -R owner/repo"
            };
            format!(
                "{remote}, a remote of this directory, is tracked. If the merge is for another repository, {fix}."
            )
        })
    };
    if let Some(subject) = subject {
        Outcome::Block(format!(
            "FidesLayer merge hook blocked this merge: {why}.\n{subject} Fix the cause, then retry.\n"
        ))
    } else {
        Outcome::Warn(format!(
            "FidesLayer merge hook could not check this merge: {why}. Allowing it."
        ))
    }
}
