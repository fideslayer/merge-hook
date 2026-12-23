//! The REST fallback, for sessions that refuse GraphQL. A fake `gh`, no network.

use std::path::Path;
use std::sync::Mutex;

use gh_pr_merge_hook::{Merge, detect};
use merge_hook::hook::error::CheckError;
use merge_hook::hook::github::{self, Gh};
use serde_json::json;

/// `gh pr` is refused. `gh api` answers like GitHub's REST API.
struct CloudGh {
    open: usize,
    calls: Mutex<Vec<String>>,
}

impl Gh for CloudGh {
    fn run(&self, args: &[String], _: Option<&Path>) -> anyhow::Result<String> {
        let line = args.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        if args[0] == "pr" {
            return Err(CheckError::GraphqlRefused.into());
        }
        let pull = json!({
            "head": { "sha": "abc123" },
            "html_url": "https://github.com/acme/api/pull/7",
        });
        Ok(if line.contains("-X GET") {
            json!(vec![pull; self.open]).to_string()
        } else if line.contains("/pulls/") {
            pull.to_string()
        } else {
            json!({ "id": 42, "full_name": "acme/api" }).to_string()
        })
    }
}

fn cloud(open: usize) -> CloudGh {
    CloudGh {
        open,
        calls: Mutex::new(Vec::new()),
    }
}

fn merge(pr: Option<&str>, repo: Option<&str>) -> Merge {
    let mut command = "gh pr merge".to_owned();
    if let Some(pr) = pr {
        command.push_str(&format!(" '{pr}'"));
    }
    if let Some(repo) = repo {
        command.push_str(&format!(" -R {repo}"));
    }
    detect(&command).remove(0)
}

fn resolved(gh: &CloudGh, pr: Option<&str>, repo: Option<&str>) -> github::PrInfo {
    github::resolve(gh, &merge(pr, repo), None).unwrap()
}

#[test]
fn number_url_and_repo_forms_resolve_over_rest() {
    for (pr, repo, path) in [
        ("7", Some("acme/api"), "api repos/acme/api/pulls/7"),
        (
            "#7",
            Some("github.com/acme/api"),
            "api repos/acme/api/pulls/7",
        ),
        ("7", None, "api repos/{owner}/{repo}/pulls/7"),
        (
            "https://github.com/acme/api/pull/7",
            None,
            "api repos/acme/api/pulls/7",
        ),
    ] {
        let gh = cloud(1);
        let info = resolved(&gh, Some(pr), repo);
        assert_eq!((info.sha.as_str(), info.repo_id), ("abc123", 42), "{pr}");
        assert_eq!(gh.calls.lock().unwrap()[1], path);
    }
}

#[test]
fn a_branch_resolves_to_its_one_open_pull_request() {
    let gh = cloud(1);
    assert_eq!(resolved(&gh, Some("feat/x"), Some("acme/api")).number, "7");
    assert!(
        gh.calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "api -X GET repos/acme/api/pulls -f head=acme:feat/x -f state=open")
    );
}

#[test]
fn an_unclear_branch_is_an_error() {
    for open in [0, 2] {
        let gh = cloud(open);
        assert!(github::resolve(&gh, &merge(Some("feat/x"), None), None).is_err());
    }
}

#[test]
fn the_current_branch_resolves_by_the_branch_it_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(done.success(), "{args:?}");
    };
    git(&["init", "-q", "-b", "local-name"]);
    // Over any global setting of the machine that runs the test.
    git(&["config", "push.default", "simple"]);
    git(&["remote", "add", "fork", "https://github.com/other/api.git"]);
    git(&["config", "branch.local-name.remote", "fork"]);
    git(&[
        "config",
        "branch.local-name.merge",
        "refs/heads/upstream-name",
    ]);
    let cut_from_it = cloud(1);
    github::resolve(&cut_from_it, &merge(None, None), Some(dir.path())).unwrap();
    let calls = cut_from_it.calls.lock().unwrap().join("\n");
    assert!(calls.contains("head=other:local-name"), "{calls}");
    git(&["config", "push.default", "upstream"]);
    let gh = cloud(1);
    github::resolve(&gh, &merge(None, None), Some(dir.path())).unwrap();
    let calls = gh.calls.lock().unwrap().join("\n");
    assert!(calls.contains("head=other:upstream-name"), "{calls}");
}

#[test]
fn another_host_is_not_checked_as_github() {
    let gh = cloud(1);
    let other = merge(Some("7"), Some("ghe.example.com/acme/api"));
    assert!(github::resolve(&gh, &other, None).is_err());
}
