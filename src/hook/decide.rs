//! The decision for one merge: allow, warn, or block.

use gh_pr_merge_hook::{Merge, Via};

use super::Guard;
use super::github::{self, PrInfo};
use super::registry;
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
}

pub fn check(guard: &Guard, merge: &Merge, cwd: Option<&str>, command: &str) -> Outcome {
    let mut seen = Seen::default();
    match verify(guard, merge, cwd, command, &mut seen) {
        Ok(None) => Outcome::Allow,
        Ok(Some(message)) => Outcome::Block(message),
        Err(err) => unverified(guard.config, &seen, &err.to_string()),
    }
}

fn verify(
    guard: &Guard,
    merge: &Merge,
    cwd: Option<&str>,
    command: &str,
    seen: &mut Seen,
) -> anyhow::Result<Option<String>> {
    let dir = target::merge_dir(cwd, command, merge.cd.as_deref());
    if merge.via == Via::GraphQl && merge.pr.is_none() {
        anyhow::bail!("cannot tell which pull request the GraphQL merge targets");
    }
    if dir.is_none() && !(merge.repo.is_some() && merge.pr.is_some()) {
        anyhow::bail!("cannot tell which directory the merge runs in");
    }
    seen.repo = merge.repo.clone();
    let info: PrInfo = github::resolve(guard.gh, merge, dir.as_deref())?;
    seen.repo = Some(info.repo.clone());
    seen.repo_id = Some(info.repo_id);
    registry::check(guard.config, &info)
}

/// Block when the repository is tracked. Otherwise allow with a visible warning.
fn unverified(config: &Config, seen: &Seen, why: &str) -> Outcome {
    let tracked = store::tracked(config);
    let by_name = seen
        .repo
        .as_ref()
        .is_some_and(|repo| tracked.contains_key(repo));
    let by_id = seen
        .repo_id
        .is_some_and(|id| tracked.values().any(|v| v.as_u64() == Some(id)));
    if by_name || by_id {
        Outcome::Block(format!(
            "FidesLayer merge hook blocked this merge: {why}.\nThis repository is tracked. Fix the cause, then retry.\n"
        ))
    } else {
        Outcome::Warn(format!(
            "FidesLayer merge hook could not check this merge: {why}. Allowing it."
        ))
    }
}
