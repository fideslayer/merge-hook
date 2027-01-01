//! The same lookup as `gh pr view`, over the REST API. Cloud agent sessions
//! refuse GitHub's GraphQL API, which `gh pr view` uses.

use std::path::Path;
use std::process::{Command, Output};

use anyhow::Result;
use serde_json::Value;
use url::Url;

use super::error::CheckError;
use super::github::{Gh, PR_URL, finish};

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
    let repo = match repo {
        Some(repo) => slug(repo)?,
        None => "{owner}/{repo}".to_owned(),
    };
    let pull = match pr {
        Some(pr) if pr.contains("://") => {
            let caps = PR_URL
                .captures(pr)
                .ok_or_else(|| CheckError::BadUrl(pr.to_owned()))?;
            get(gh, &format!("repos/{}/pulls/{}", &caps[1], &caps[2]), dir)?
        }
        Some(pr) if is_number(pr) => {
            let number = pr.trim_start_matches('#');
            get(gh, &format!("repos/{repo}/pulls/{number}"), dir)?
        }
        Some(branch) => by_head(gh, &repo, None, branch, dir)?,
        None => by_current_branch(gh, &repo, dir)?,
    };
    let sha = pull["head"]["sha"]
        .as_str()
        .ok_or(CheckError::NoHeadCommit)?;
    let url = pull["html_url"].as_str().ok_or(CheckError::NoPrUrl)?;
    Ok(serde_json::json!({ "headRefOid": sha, "url": url }))
}

/// The pull request `gh pr view` shows with no argument: the one the branch
/// tracks, which can differ from the local name and can be in a fork.
fn by_current_branch(gh: &dyn Gh, repo: &str, dir: Option<&Path>) -> Result<Value> {
    let dir_path = dir.ok_or_else(|| CheckError::NoBranch(Box::new(CheckError::NoDirectory)))?;
    let branch = git(dir_path, &["symbolic-ref", "--short", "HEAD"])?;
    let config = |key: String| git_config(dir_path, &key);
    let merge = config(format!("branch.{branch}.merge"))?;
    if let Some(number) = merge
        .as_deref()
        .and_then(|m| m.strip_prefix("refs/pull/"))
        .and_then(|m| m.strip_suffix("/head"))
    {
        return get(gh, &format!("repos/{repo}/pulls/{number}"), dir);
    }
    // gh takes the tracked name only when pushes go to it. Otherwise a branch
    // cut from main would be read as main.
    let pushes_upstream = matches!(
        config("push.default".to_owned())?.as_deref(),
        Some("upstream" | "tracking")
    );
    let name = merge
        .as_deref()
        .and_then(|m| m.strip_prefix("refs/heads/"))
        .filter(|_| pushes_upstream)
        .unwrap_or(&branch);
    let mut remote = config(format!("branch.{branch}.pushRemote"))?;
    if remote.is_none() {
        remote = config("remote.pushDefault".to_owned())?;
    }
    if remote.is_none() {
        remote = config(format!("branch.{branch}.remote"))?;
    }
    // A remote is a name or a URL. "." is this repository.
    let owner = match remote.as_deref() {
        None | Some(".") => None,
        Some(url) if url.contains(':') => owner_of(url),
        Some(name) => owner_of(&git(dir_path, &["remote", "get-url", name])?),
    };
    by_head(gh, repo, owner.as_deref(), name, dir)
}

/// The one open pull request whose head is `branch` or `owner:branch`.
fn by_head(
    gh: &dyn Gh,
    repo: &str,
    owner: Option<&str>,
    branch: &str,
    dir: Option<&Path>,
) -> Result<Value> {
    let full_name = get(gh, &format!("repos/{repo}"), dir)?["full_name"]
        .as_str()
        .ok_or(CheckError::NoRepositoryName)?
        .to_owned();
    let base_owner = full_name.split('/').next().unwrap_or_default();
    let head = if branch.contains(':') {
        branch.to_owned()
    } else {
        format!("{}:{branch}", owner.unwrap_or(base_owner))
    };
    let path = format!("repos/{full_name}/pulls");
    let filter = format!("head={head}");
    let args = ["api", "-X", "GET", &path, "-f", &filter, "-f", "state=open"];
    let list = json(gh, &args, &path, dir)?;
    match list.as_array().map(Vec::as_slice) {
        Some([pull]) => Ok(pull.clone()),
        Some([]) => Err(CheckError::NoOpenPr(head).into()),
        Some(_) => Err(CheckError::ManyOpenPrs(head).into()),
        None => Err(CheckError::NotAList(path).into()),
    }
}

/// `gh api <path>`, read as JSON.
pub fn get(gh: &dyn Gh, path: &str, dir: Option<&Path>) -> Result<Value> {
    json(gh, &["api", path], path, dir)
}

fn json(gh: &dyn Gh, args: &[&str], path: &str, dir: Option<&Path>) -> Result<Value> {
    // gh fills the placeholder. A message must not show it.
    let shown = path.replace("{owner}/{repo}", "<this repository>");
    let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
    let out = gh
        .run(&args, dir)
        .map_err(|e| CheckError::Read(shown.clone(), e))?;
    serde_json::from_str(&out).map_err(|e| CheckError::BadJson(format!("gh api {shown}"), e).into())
}

fn run_git(dir: &Path, args: &[&str]) -> Result<Output> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(dir);
    let output = finish(&mut cmd)
        .map_err(CheckError::GitSpawn)?
        .ok_or(CheckError::GitTimedOut)?;
    Ok(output)
}

/// A `git config` value. Exit code 1 means the key is not set.
fn git_config(dir: &Path, key: &str) -> Result<Option<String>> {
    let output = run_git(dir, &["config", "--get", key])?;
    if output.status.success() {
        let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        return Ok(Some(value));
    }
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let failed = CheckError::GitFailed {
        command: "config".to_owned(),
        status: output.status,
        stderr,
    };
    Err(CheckError::NoBranch(Box::new(failed)).into())
}

/// One line of `git` output, with git's own words when it fails.
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = run_git(dir, args)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let failed = CheckError::GitFailed {
            command: args[0].to_owned(),
            status: output.status,
            stderr,
        };
        return Err(CheckError::NoBranch(Box::new(failed)).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The owner in a remote URL: the part before the repository name.
fn owner_of(url: &str) -> Option<String> {
    let path = url.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.rsplit(['/', ':']);
    parts.next()?;
    parts.next().filter(|o| !o.is_empty()).map(str::to_owned)
}

/// What the remotes of a directory say about its repository.
#[derive(Default)]
pub(super) struct Remotes {
    /// `owner/name` of each github.com remote.
    pub slugs: Vec<String>,
    /// Each remote that gave no name, with the reason. Never its URL, which
    /// can hold a token.
    pub unread: Vec<String>,
}

/// The github.com remotes of `dir`.
pub(super) fn remote_slugs(dir: &Path) -> Result<Remotes> {
    let output = run_git(dir, &["remote", "-v"])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let failed = CheckError::GitFailed {
            command: "remote".to_owned(),
            status: output.status,
            stderr,
        };
        return Err(CheckError::Remotes(Box::new(failed)).into());
    }
    let mut remotes = Remotes::default();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut fields = line.split_whitespace();
        let (Some(name), Some(url)) = (fields.next(), fields.next()) else {
            continue;
        };
        match remote_slug(url, ssh_hostname) {
            Ok(slug) => remotes.slugs.push(slug),
            Err(why) => {
                let entry = format!("{name} ({why})");
                // Fetch and push lines often repeat one remote.
                if !remotes.unread.contains(&entry) {
                    remotes.unread.push(entry);
                }
            }
        }
    }
    Ok(remotes)
}

/// `owner/name` of a remote URL on github.com. `resolve` gives the host name
/// behind an SSH host alias, as `gh` reads it.
fn remote_slug(
    url: &str,
    resolve: impl Fn(&str) -> Result<String, CheckError>,
) -> Result<String, CheckError> {
    let (host, path, ssh) = if url.contains("://") {
        let parsed = Url::parse(url).map_err(CheckError::BadRemoteUrl)?;
        let host = parsed
            .host_str()
            .ok_or(CheckError::NotGithubUrl)?
            .to_owned();
        let ssh = matches!(parsed.scheme(), "ssh" | "git+ssh");
        (host, parsed.path().to_owned(), ssh)
    } else {
        // The scp form, `user@host:owner/name`. A colon after a slash is part
        // of a local path.
        let (authority, path) = url
            .split_once(':')
            .filter(|(authority, _)| !authority.contains('/'))
            .ok_or(CheckError::NotGithubUrl)?;
        let host = authority.rsplit('@').next().unwrap_or(authority);
        (host.to_owned(), path.to_owned(), true)
    };
    let is_github = |host: &str| {
        ["github.com", "ssh.github.com"]
            .iter()
            .any(|known| host.eq_ignore_ascii_case(known))
    };
    if !is_github(&host) {
        let real = if ssh {
            resolve(&host).map_err(|e| CheckError::SshResolve(host.clone(), Box::new(e)))?
        } else {
            host.clone()
        };
        if !is_github(&real) {
            return Err(CheckError::NotGithubHost(host));
        }
    }
    slug(path.trim_start_matches('/')).map_err(|_| CheckError::NoOwnerName)
}

/// The host name `ssh` connects to for `host`, after its own configuration.
fn ssh_hostname(host: &str) -> Result<String, CheckError> {
    // ssh would read a leading "-" as an option.
    if host.starts_with('-') {
        return Err(CheckError::NotHostName);
    }
    let mut cmd = Command::new("ssh");
    cmd.args(["-G", host]);
    let output = finish(&mut cmd)
        .map_err(CheckError::SshSpawn)?
        .ok_or(CheckError::SshTimedOut)?;
    if !output.status.success() {
        return Err(CheckError::SshFailed(output.status));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("hostname "))
        .map(|name| name.trim().to_owned())
        .ok_or(CheckError::NoSshHostname)
}

/// `owner/name` from a `-R` value: `owner/name`, `github.com/owner/name` or its URL.
pub(super) fn slug(repo: &str) -> Result<String> {
    let trimmed = repo.trim_end_matches('/').trim_end_matches(".git");
    let rest = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let rest = rest
        .strip_prefix("git@")
        .unwrap_or(rest)
        .replacen(':', "/", 1);
    match rest.split('/').collect::<Vec<_>>().as_slice() {
        [owner, name] => Ok(format!("{owner}/{name}")),
        [host, owner, name] if host.eq_ignore_ascii_case("github.com") => {
            Ok(format!("{owner}/{name}"))
        }
        _ => Err(CheckError::OtherHost(repo.to_owned()).into()),
    }
}

fn is_number(pr: &str) -> bool {
    let digits = pr.strip_prefix('#').unwrap_or(pr);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::{CheckError, remote_slug};

    fn alias(host: &str) -> Result<String, CheckError> {
        match host {
            "github-work" => Ok("github.com".to_owned()),
            "broken" => Err(CheckError::SshTimedOut),
            other => Ok(other.to_owned()),
        }
    }

    #[test]
    fn reads_each_form_of_a_github_remote() {
        for url in [
            "https://github.com/acme/api.git",
            "https://token@github.com/acme/api",
            "ssh://git@ssh.github.com:443/acme/api.git",
            "git@github.com:acme/api.git",
            "git@github.com:/acme/api.git",
            "git@github-work:acme/api.git",
            "ssh://git@github-work/acme/api.git",
        ] {
            assert_eq!(
                remote_slug(url, alias).ok().as_deref(),
                Some("acme/api"),
                "{url}"
            );
        }
    }

    #[test]
    fn says_why_a_remote_is_not_read() {
        for (url, why) in [
            ("git@gitlab.com:acme/api.git", "not github.com"),
            ("https://github-work/acme/api", "not github.com"),
            ("git@broken:acme/api.git", "ssh timed out"),
            ("/srv/git/api.git", "not a github.com URL"),
            ("https://github.com/acme", "no owner/name"),
            ("https://token@[bad/acme/api", "bad URL"),
        ] {
            let err = remote_slug(url, alias).unwrap_err().to_string();
            assert!(err.contains(why), "{url}: {err}");
            assert!(!err.contains("token"), "{err}");
        }
    }
}
