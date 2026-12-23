//! The REST fallback, for sessions that refuse GraphQL. A fake `gh`, no network.

use std::path::Path;
use std::sync::Mutex;

use gh_pr_merge_hook::{Merge, detect};
use merge_hook::hook::github::{self, Gh};
use serde_json::json;

const REFUSED: &str = "HTTP 403: GitHub GraphQL is not available from Claude Code sessions";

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
            anyhow::bail!(REFUSED);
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
