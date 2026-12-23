//! Resolves a merge's pull request with the `gh` CLI, in the merge's directory.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use gh_pr_merge_hook::Merge;
use regex::Regex;
use serde_json::Value;

use super::error::LookupError;
use super::rest;

const GH_TIMEOUT: Duration = Duration::from_secs(15);
/// Exit code gh uses for "authentication required".
const GH_AUTH_REQUIRED: i32 = 4;
const NOT_INSTALLED: &str =
    "gh is not installed. Install the GitHub CLI (gh), then run `gh auth login`.";
const NOT_SIGNED_IN: &str = "gh is not signed in. Run `gh auth login`.";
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
        let mut cmd = Command::new(&self.program);
        cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(dir) = dir {
            // A missing directory makes spawn fail with NotFound, like a missing gh.
            if !dir.is_dir() {
                bail!(
                    "cannot run gh: the directory {} does not exist.",
                    dir.display()
                );
            }
            cmd.current_dir(dir);
        }
        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                anyhow!(NOT_INSTALLED)
            } else {
                anyhow!("cannot run gh: {err}")
            }
        })?;
        let deadline = Instant::now() + GH_TIMEOUT;
        loop {
            if child.try_wait()?.is_some() {
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("gh {} timed out", args.first().map_or("", String::as_str));
            }
            sleep(Duration::from_millis(20));
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            // gh exits 4 when no account is signed in. Its stderr is not shown:
            // it can hold a token.
            if output.status.code() == Some(GH_AUTH_REQUIRED) {
                bail!(NOT_SIGNED_IN);
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.contains(NO_GRAPHQL) {
                return Err(LookupError::GraphqlRefused.into());
            }
            if !stderr.is_empty() {
                bail!("{stderr}");
            }
            match output.status.code() {
                Some(code) => bail!("gh failed with exit code {code}."),
                None => bail!("gh failed."),
            }
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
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
        Ok(out) => serde_json::from_str(&out).context("gh pr view gave bad JSON")?,
        // Cloud agent sessions refuse GraphQL, so ask the REST API instead.
        Err(err)
            if matches!(
                err.downcast_ref::<LookupError>(),
                Some(LookupError::GraphqlRefused)
            ) =>
        {
            rest::view(gh, merge.pr.as_deref(), merge.repo.as_deref(), dir)?
        }
        Err(err) => return Err(err),
    };
    let sha = info["headRefOid"]
        .as_str()
        .context("gh pr view gave no head commit")?
        .to_owned();
    let url = info["url"].as_str().context("gh pr view gave no URL")?;
    let caps = PR_URL
        .captures(url)
        .context("unexpected pull request URL")?;
    let repo = caps[1].to_owned();
    let number = caps[2].to_owned();
    let repository = rest::get(gh, &format!("repos/{repo}"), dir)?;
    let repo_id = repository["id"]
        .as_u64()
        .context("repository has no numeric id")?;
    Ok(PrInfo {
        repo,
        number,
        sha,
        repo_id,
    })
}
