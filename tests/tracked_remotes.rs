//! Which repository a merge is for, and when the directory's remotes decide.

mod support;

use merge_hook::store;
use serde_json::json;
use support::*;

/// A git clone in a fresh folder, with each `(name, url)` remote.
fn clone_with(remotes: &[(&str, &str)]) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    git_in(repo.path(), &["init", "-q"]);
    for (name, url) in remotes {
        git_in(repo.path(), &["remote", "add", name, url]);
    }
    repo
}

const PLACEHOLDER: &str = "gh api -X PUT repos/{owner}/{repo}/pulls/5/merge";

#[test]
fn gh_repo_names_a_tracked_repository_over_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let command = format!("GH_REPO=github.com/acme/api {PLACEHOLDER}");
    let out = answer(&home, &FakeGh::new(&[], 42), &command, cwd);
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository is tracked"), "{out}");
}

#[test]
fn unsafe_gh_repo_falls_back_to_the_directory_and_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = repo.path().to_str().unwrap();
    let command = format!("GH_REPO=$X {PLACEHOLDER}");
    let out = answer(&home, &FakeGh::new(&[], 42), &command, cwd);
    assert!(denied(&out), "{out}");
}

#[test]
fn gh_repo_read_after_a_shell_echo_is_not_a_name() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(
        &home,
        &FakeGh::new(&[], 42),
        "echo $GH_REPO; gh pr merge 5",
        cwd,
    );
    assert!(!denied(&out), "{out}");
    assert!(warning(&out).contains("could not check"), "{out}");
}

#[test]
fn plain_gh_repo_names_the_repository_for_the_lookup() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(
        &home,
        &FakeGh::new(&[], 42),
        "GH_REPO=acme/api gh pr merge 5",
        cwd,
    );
    assert!(denied(&out), "{out}");
}

#[test]
fn a_failure_after_the_lookup_does_not_read_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "other/x", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[("5", "abc123def456789")], 7);
    let out = answer(&home, &gh, "gh pr merge 5", cwd);
    assert!(!denied(&out), "{out}");
    assert!(warning(&out).contains("cannot reach FidesLayer"), "{out}");
}

#[test]
fn rest_placeholder_with_a_tracked_remote_blocks_with_the_pr_merge_advice() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), PLACEHOLDER, cwd);
    assert!(denied(&out), "{out}");
    assert!(
        out.contains("gh pr merge <number> -R owner/repo instead"),
        "{out}"
    );
}

#[test]
fn a_tracked_upstream_beside_an_untracked_origin_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[
        ("origin", "git@github.com:other/x.git"),
        ("upstream", "git@github.com:acme/api.git"),
    ]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    assert!(denied(&out), "{out}");
    assert!(
        out.contains("acme/api, a remote of this directory"),
        "{out}"
    );
}

#[test]
fn mcp_call_from_a_tracked_clone_is_not_judged_by_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = repo.path().to_str().unwrap();
    let input = json!({ "owner": "other", "repo": "repo", "pull_number": 5 });
    let out = answer_mcp(&home, &FakeGh::new(&[], 42), input, cwd);
    assert!(!denied(&out), "{out}");
    assert!(warning(&out).contains("could not check"), "{out}");
    assert!(!out.contains("This repository is tracked"), "{out}");
}

#[test]
fn clone_whose_remotes_are_all_untracked_warns() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    assert!(!denied(&out), "{out}");
    assert!(warning(&out).contains("could not check"), "{out}");
}

#[test]
fn www_github_com_remote_of_a_tracked_repository_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "https://www.github.com/acme/api.git")]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    assert!(denied(&out), "{out}");
}

#[test]
fn unread_gh_repo_in_a_chain_is_not_looked_up_in_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[("5", "abc123def456789")], 7);
    let out = answer(&home, &gh, "GH_REPO=acme/api gh pr merge 5 && echo ok", cwd);
    assert_eq!(gh.call_count(), 0, "{out}");
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository is tracked"), "{out}");
}

#[test]
fn unread_gh_repo_exported_is_not_looked_up_in_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[("5", "abc123def456789")], 7);
    let out = answer(&home, &gh, "export GH_REPO=acme/api; gh pr merge 5", cwd);
    assert_eq!(gh.call_count(), 0, "{out}");
    assert!(!denied(&out), "{out}");
    assert!(
        warning(&out).contains("cannot tell which repository GH_REPO names"),
        "{out}"
    );
}

#[test]
fn unread_gh_repo_after_a_cd_is_not_looked_up_in_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[("5", "abc123def456789")], 7);
    let command = format!("cd {cwd} && GH_REPO=acme/api gh pr merge 5");
    let out = answer(&home, &gh, &command, cwd);
    assert_eq!(gh.call_count(), 0, "{out}");
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository is tracked"), "{out}");
}

#[test]
fn graphql_merge_with_gh_repo_reports_the_missing_target() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[], 7);
    let command = r#"GH_REPO=acme/api gh api graphql -f query='mutation { mergePullRequest(input: {pullRequestId: "PR_1"}) { clientMutationId } }'"#;
    let out = answer(&home, &gh, command, cwd);
    assert_eq!(gh.call_count(), 0, "{out}");
    assert!(
        warning(&out).contains("cannot tell which pull request the GraphQL merge targets"),
        "{out}"
    );
}

#[test]
fn watch_quoted_cd_is_the_merge_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let here = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let there = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = here.path().to_str().unwrap();
    let command = format!(
        r#"watch -t "cd {} && gh pr merge 5" "#,
        there.path().to_str().unwrap()
    );
    let gh = FakeGh::new(&[], 42);
    let out = answer(&home, &gh, &command, cwd);
    assert!(denied(&out), "{out}");
}

#[test]
fn chained_watch_quoted_cd_is_the_merge_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let here = clone_with(&[("origin", "git@github.com:other/x.git")]);
    let there = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = here.path().to_str().unwrap();
    let command = format!(
        r#"gh auth status && watch -t "cd {} && gh pr merge 5" "#,
        there.path().to_str().unwrap()
    );
    let gh = FakeGh::new(&[], 42);
    let out = answer(&home, &gh, &command, cwd);
    assert!(denied(&out), "{out}");
}

#[test]
fn unread_gh_repo_with_a_tracked_remote_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = clone_with(&[("origin", "git@github.com:acme/api.git")]);
    let cwd = repo.path().to_str().unwrap();
    let gh = FakeGh::new(&[("5", "abc123def456789")], 42);
    let out = answer(&home, &gh, "export GH_REPO=x/y; gh pr merge 5", cwd);
    assert_eq!(gh.call_count(), 0, "{out}");
    assert!(denied(&out), "{out}");
}
