//! Resolves a merge's pull request with the `gh` CLI, in the merge's directory.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::Result;
use duct::Expression;
use gh_pr_merge_hook::Merge;
use regex::Regex;
use serde_json::Value;

use super::error::CheckError;
use super::rest;

const CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// Exit code gh uses for "authentication required".
const GH_AUTH_REQUIRED: i32 = 4;
/// The text of the refusal in a session that has no GraphQL API.
const NO_GRAPHQL: &str = "GraphQL is not available";
pub(super) static PR_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https?://github\.com/([^/\s]+/[^/\s]+)/pull/(\d+)").expect("valid regex")
});

/// Runs `gh`. A trait so tests can fake it.
pub trait Gh {
    fn run(&self, args: &[String], dir: Option<&Path>) -> Result<String>;
}

/// Runs the `gh` program. `program` is `gh` unless a test points it elsewhere.
pub struct Cli {
    pub program: PathBuf,
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            program: PathBuf::from("gh"),
        }
    }
}

impl Gh for Cli {
    fn run(&self, args: &[String], dir: Option<&Path>) -> Result<String> {
        // `as_os_str`: duct turns a relative `PathBuf` into `./gh`, which skips `PATH`.
        let mut cmd = duct::cmd(self.program.as_os_str(), args);
        if let Some(dir) = dir {
            // A missing directory makes spawn fail with NotFound, like a missing gh.
            if !dir.is_dir() {
                return Err(CheckError::GhNoDirectory(dir.display().to_string()).into());
            }
            cmd = cmd.dir(dir);
        }
        let command = args.first().cloned().unwrap_or_default();
        let output = finish(cmd)
            .map_err(|err| {
                if err.kind() == ErrorKind::NotFound {
                    CheckError::GhNotInstalled
                } else {
                    CheckError::GhSpawn(err.to_string())
                }
            })?
            .ok_or(CheckError::GhTimedOut(command))?;
        if !output.status.success() {
            // gh exits 4 when no account is signed in. Its stderr is not shown:
            // it can hold a token.
            if output.status.code() == Some(GH_AUTH_REQUIRED) {
                return Err(CheckError::GhNotSignedIn.into());
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.contains(NO_GRAPHQL) {
                return Err(CheckError::GraphqlRefused.into());
            }
            if !stderr.is_empty() {
                return Err(CheckError::GhFailed(stderr).into());
            }
            match output.status.code() {
                Some(code) => {
                    let why = format!("gh failed with exit code {code}.");
                    return Err(CheckError::GhFailed(why).into());
                }
                None => return Err(CheckError::GhFailed("gh failed.".to_owned()).into()),
            }
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// Runs `cmd` and captures its output. `None` means the time limit passed, either
/// before the program exited or before every holder of its output pipes closed them.
pub(super) fn finish(cmd: Expression) -> std::io::Result<Option<Output>> {
    let handle = cmd.stdout_capture().stderr_capture().unchecked().start()?;
    let output = handle.wait_timeout(CALL_TIMEOUT)?.cloned();
    if output.is_none() {
        // Ignored, as before: the child may already have exited.
        let _ = handle.kill();
    }
    Ok(output)
}

/// The pull request a merge targets, with the commit and repository id.
#[derive(Debug, Clone)]
pub struct PrInfo {
    pub repo: String,
    pub number: String,
    pub sha: String,
    pub repo_id: u64,
}

/// Ask `gh` for the pull request. The number, URL or branch comes from the
/// library. A URL's repository wins over `-R`.
pub fn resolve(gh: &dyn Gh, merge: &Merge, dir: Option<&Path>) -> Result<PrInfo> {
    let mut view = vec!["pr".to_owned(), "view".to_owned()];
    let is_url = merge.pr.as_deref().is_some_and(|pr| pr.contains("://"));
    if let Some(pr) = &merge.pr {
        view.push(pr.clone());
    }
    if let (Some(repo), false) = (&merge.repo, is_url) {
        view.extend(["-R".to_owned(), repo.clone()]);
    }
    view.extend(["--json".to_owned(), "headRefOid,url".to_owned()]);
    let info: Value = match gh.run(&view, dir) {
        Ok(out) => serde_json::from_str(&out)
            .map_err(|e| CheckError::BadJson("gh pr view".to_owned(), e))?,
        // Cloud agent sessions refuse GraphQL, so ask the REST API instead.
        Err(err)
            if matches!(
                err.downcast_ref::<CheckError>(),
                Some(CheckError::GraphqlRefused)
            ) =>
        {
            rest::view(gh, merge.pr.as_deref(), merge.repo.as_deref(), dir)?
        }
        Err(err) => return Err(err),
    };
    let sha = info["headRefOid"]
        .as_str()
        .ok_or(CheckError::NoHeadCommit)?
        .to_owned();
    let url = info["url"].as_str().ok_or(CheckError::NoPrUrl)?;
    let caps = PR_URL.captures(url).ok_or(CheckError::UnexpectedPrUrl)?;
    let repo = caps[1].to_owned();
    let number = caps[2].to_owned();
    let repository = rest::get(gh, &format!("repos/{repo}"), dir)?;
    let repo_id = repository["id"]
        .as_u64()
        .ok_or(CheckError::NoRepositoryId)?;
    Ok(PrInfo {
        repo,
        number,
        sha,
        repo_id,
    })
}
