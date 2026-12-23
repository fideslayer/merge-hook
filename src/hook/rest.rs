//! The same lookup as `gh pr view`, over the REST API. Cloud agent sessions
//! refuse GitHub's GraphQL API, which `gh pr view` uses.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::github::Gh;

/// Return the pull request as `gh pr view --json headRefOid,url` would.
/// `pr` is a number, a URL, a branch, `owner:branch`, or `None` for the
/// current branch. `repo` is the `-R` value. Without it, `gh api` fills
/// `{owner}/{repo}` from the directory the merge runs in.
pub fn view(
    gh: &dyn Gh,
    pr: Option<&str>,
    repo: Option<&str>,
    dir: Option<&Path>,
) -> Result<Value> {
    let repo = repo.map_or_else(|| "{owner}/{repo}".to_owned(), slug);
    let pull = match pr {
        Some(pr) if pr.contains("://") => {
            let (repo, number) = from_url(pr)?;
            get(gh, &format!("repos/{repo}/pulls/{number}"), dir)?
        }
        Some(pr) if is_number(pr) => {
            let number = pr.trim_start_matches('#');
            get(gh, &format!("repos/{repo}/pulls/{number}"), dir)?
        }
        branch => by_branch(gh, &repo, branch, dir)?,
    };
    let sha = pull["head"]["sha"]
        .as_str()
        .context("the pull request has no head commit")?;
    let url = pull["html_url"]
        .as_str()
        .context("the pull request has no URL")?;
    Ok(serde_json::json!({ "headRefOid": sha, "url": url }))
}

fn by_branch(gh: &dyn Gh, repo: &str, branch: Option<&str>, dir: Option<&Path>) -> Result<Value> {
    let branch = match branch {
        Some(branch) => branch.to_owned(),
        None => current_branch(dir)?,
    };
    let full_name = get(gh, &format!("repos/{repo}"), dir)?["full_name"]
        .as_str()
        .context("the repository has no full name")?
        .to_owned();
    let head = if branch.contains(':') {
        branch.clone()
    } else {
        let owner = full_name.split('/').next().unwrap_or_default();
        format!("{owner}:{branch}")
    };
    let args = [
        "api",
        "-X",
        "GET",
        &format!("repos/{full_name}/pulls"),
        "-f",
        &format!("head={head}"),
        "-f",
        "state=open",
    ]
    .map(str::to_owned);
    let list: Value = serde_json::from_str(&gh.run(&args, dir)?).context("gh api gave bad JSON")?;
    match list.as_array().map(Vec::as_slice) {
        Some([pull]) => Ok(pull.clone()),
        Some([]) => bail!("no open pull request for branch {branch}"),
        Some(_) => bail!("branch {branch} has more than one open pull request"),
        None => bail!("gh api gave no list of pull requests"),
    }
}

fn get(gh: &dyn Gh, path: &str, dir: Option<&Path>) -> Result<Value> {
    let args = ["api".to_owned(), path.to_owned()];
    serde_json::from_str(&gh.run(&args, dir)?).context("gh api gave bad JSON")
}

/// The checked-out branch. `gh pr view` with no argument uses the same one.
fn current_branch(dir: Option<&Path>) -> Result<String> {
    let dir = dir.context("cannot tell which directory the merge runs in")?;
    let output = std::process::Command::new("git")
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .current_dir(dir)
        .output()
        .context("cannot run git")?;
    let branch = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || branch.is_empty() {
        bail!("cannot tell the current branch");
    }
    Ok(branch)
}

/// `owner/name` from any `-R` form: `owner/name`, `host/owner/name` or a URL.
fn slug(repo: &str) -> String {
    let mut parts: Vec<&str> = repo
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .rsplit('/')
        .take(2)
        .collect();
    parts.reverse();
    parts.join("/")
}

fn from_url(url: &str) -> Result<(String, String)> {
    let parsed = url::Url::parse(url).context("bad pull request URL")?;
    let parts: Vec<&str> = parsed
        .path_segments()
        .context("bad pull request URL")?
        .collect();
    match parts.as_slice() {
        [owner, name, "pull", number, ..] if is_number(number) => {
            Ok((format!("{owner}/{name}"), (*number).to_owned()))
        }
        _ => bail!("unexpected pull request URL"),
    }
}

fn is_number(pr: &str) -> bool {
    let digits = pr.strip_prefix('#').unwrap_or(pr);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}
