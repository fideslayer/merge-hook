//! The hook end to end: a fake `gh`, a fake FidesLayer server, no network.
//! Maps the Python VerdictTests, DirectoryTests and WarningTests cases.

mod support;

use std::collections::HashMap;
use std::sync::Arc;

use merge_hook::hook::{self, Guard};
use merge_hook::store;
use serde_json::{Value, json};
use support::*;

const BAD_BASE: &str = "http://127.0.0.1:1";

/// Fake registry. `validations` maps a System id, or `sid?query`, to an answer.
fn registry(systems: Value, validations: &[(&str, u16, Value)]) -> Fake {
    let validations: HashMap<String, (u16, Value)> = validations
        .iter()
        .map(|(k, s, b)| (k.to_string(), (*s, b.clone())))
        .collect();
    let handler: Handler = Arc::new(move |req: &Req| {
        let segments: Vec<&str> = req.path.split('/').collect();
        match req.path.as_str() {
            "/api/v1/github-repositories/42/systems" => (200, systems.clone()),
            _ if segments.get(3) == Some(&"systems") => {
                let sid = segments[4];
                validations
                    .get(&format!("{sid}?{}", req.query))
                    .or_else(|| validations.get(sid))
                    .cloned()
                    .unwrap_or((404, json!({ "error": "no_run" })))
            }
            _ => (404, json!({ "error": "not_found" })),
        }
    });
    serve(handler)
}

fn approved_system() -> Value {
    json!({ "systems": [{ "system_id": "s1", "name": "Checkout" }] })
}

/// Run the hook on one Bash command and return what it printed.
fn answer(home: &Home, gh: &FakeGh, command: &str, cwd: &str) -> String {
    let guard = Guard {
        config: &home.config,
        gh,
        tokens: &home.tokens,
    };
    let mut out = Vec::new();
    let _ = hook::run(bash_event(command, cwd).as_bytes(), &mut out, &guard);
    String::from_utf8(out).unwrap()
}

/// Run the hook on one MCP merge call and return what it printed.
fn answer_mcp(home: &Home, gh: &FakeGh, input: Value) -> String {
    let guard = Guard {
        config: &home.config,
        gh,
        tokens: &home.tokens,
    };
    let event = mcp_event("mcp__github__merge_pull_request", input, "/work");
    let mut out = Vec::new();
    let _ = hook::run(event.as_bytes(), &mut out, &guard);
    String::from_utf8(out).unwrap()
}

fn denied(out: &str) -> bool {
    let value: Value = serde_json::from_str(out).expect("hook output is JSON");
    value["hookSpecificOutput"]["permissionDecision"] == "deny"
}

fn warning(out: &str) -> String {
    let value: Value = serde_json::from_str(out).expect("hook output is JSON");
    value["systemMessage"]
        .as_str()
        .expect("systemMessage")
        .to_owned()
}

const MERGE: &str = "gh pr merge 5 -R acme/api";

fn gh_for_5() -> FakeGh {
    FakeGh::new(&[("5", "abc123def456789")], 42)
}

// --- VerdictTests ---

#[test]
fn no_systems_allows() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let home = home(&fake.url);
    assert_eq!(answer(&home, &gh_for_5(), MERGE, "/work"), "");
}

#[test]
fn approved_system_allows_and_tracks_repository() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = home(&fake.url);
    assert_eq!(answer(&home, &gh_for_5(), MERGE, "/work"), "");
    assert_eq!(
        store::tracked(&home.config).unwrap().get("acme/api"),
        Some(&json!(42))
    );
    let reqs = fake.requests.lock().unwrap();
    assert!(
        reqs.iter()
            .all(|r| r.auth.as_deref() == Some("Bearer test-token"))
    );
}

#[test]
fn pending_validation_blocks() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "pending" }))],
    );
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out));
    assert!(out.contains("pending"), "{out}");
}

#[test]
fn missing_run_blocks() {
    let fake = registry(approved_system(), &[]);
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out));
    assert!(out.contains("no_run"), "{out}");
}

#[test]
fn one_unapproved_system_of_two_blocks() {
    let systems = json!({ "systems": [{ "system_id": "s1", "name": "A" }, { "system_id": "s2", "name": "B" }] });
    let fake = registry(
        systems,
        &[
            ("s1", 200, json!({ "status": "approved" })),
            ("s2", 500, json!({})),
        ],
    );
    let home = home(&fake.url);
    assert!(denied(&answer(&home, &gh_for_5(), MERGE, "/work")));
}

#[test]
fn unreachable_tracked_repository_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    assert!(denied(&answer(&home, &gh_for_5(), MERGE, "/work")));
}

#[test]
fn unreachable_untracked_repository_allows_with_warning() {
    let home = home(BAD_BASE);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(warning(&out).contains("could not check"), "{out}");
    assert!(!denied(&out));
}

#[test]
fn signed_out_tracked_repository_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    assert!(denied(&answer(&home, &gh_for_5(), MERGE, "/work")));
}

#[test]
fn signed_out_untracked_repository_warns_and_allows() {
    let mut home = home(BAD_BASE);
    home.tokens = Tokens(Err(format!("signed out, {HINT}")));
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(!denied(&out));
    assert!(warning(&out).contains(HINT), "{out}");
}

#[test]
fn unresolved_target_untracked_allows() {
    let home = home(BAD_BASE);
    let gh = FakeGh::new(&[], 42);
    let out = answer(&home, &gh, MERGE, "/work");
    assert!(!denied(&out));
    assert!(warning(&out).contains("could not check"), "{out}");
}

#[test]
fn unresolved_target_tracked_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let gh = FakeGh::new(&[], 42);
    assert!(denied(&answer(&home, &gh, MERGE, "/work")));
}

#[test]
fn other_commands_make_no_gh_or_network_call() {
    let fake = registry(approved_system(), &[]);
    let home = home(&fake.url);
    let gh = gh_for_5();
    assert_eq!(answer(&home, &gh, "git status", "/work"), "");
    assert_eq!(gh.call_count(), 0);
    assert!(fake.requests.lock().unwrap().is_empty());
}

#[test]
fn token_error_is_shown_as_warning() {
    let mut home = home(BAD_BASE);
    home.tokens = Tokens(Err("signed out, run `test sign-in`".to_owned()));
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(!denied(&out));
    assert!(
        warning(&out).contains("signed out, run `test sign-in`"),
        "{out}"
    );
}

#[test]
fn registry_401_uses_sign_in_hint() {
    let handler: Handler = Arc::new(|req: &Req| match req.path.as_str() {
        "/api/v1/github-repositories/42/systems" => (401, json!({ "error": "unauthorized" })),
        _ => (404, json!({ "error": "not_found" })),
    });
    let fake = serve(handler);
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(!denied(&out));
    assert!(warning(&out).contains(HINT), "{out}");
}

#[test]
fn both_merges_in_one_command_are_checked() {
    let fake = registry(
        approved_system(),
        &[
            (
                "s1?sha=bbbbbbbbbbbbbbbb&repository_id=42",
                200,
                json!({ "status": "pending" }),
            ),
            ("s1", 200, json!({ "status": "approved" })),
        ],
    );
    let home = home(&fake.url);
    let gh = FakeGh::new(&[("5", "aaaaaaaaaaaa"), ("6", "bbbbbbbbbbbbbbbb")], 42);
    let out = answer(
        &home,
        &gh,
        "gh pr merge 5 -R acme/api && gh pr merge 6 -R acme/api",
        "/work",
    );
    assert!(denied(&out), "{out}");
    assert_eq!(gh.view_calls().len(), 2);
}

// --- DirectoryTests ---

#[test]
fn merge_runs_gh_in_the_cd_directory() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let home = home(&fake.url);
    let gh = gh_for_5();
    answer(&home, &gh, "cd repo && gh pr merge 5", "/work");
    assert_eq!(
        gh.view_calls()[0].1.as_deref(),
        Some(std::path::Path::new("/work/repo"))
    );
}

#[test]
fn semicolon_cd_directory_is_used() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let home = home(&fake.url);
    let gh = gh_for_5();
    answer(&home, &gh, "cd /srv/api; gh pr merge 5", "/work");
    assert_eq!(
        gh.view_calls()[0].1.as_deref(),
        Some(std::path::Path::new("/srv/api"))
    );
}

#[test]
fn merge_without_cd_runs_gh_in_the_event_cwd() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let home = home(&fake.url);
    let gh = gh_for_5();
    answer(&home, &gh, "gh pr merge 5", "/work");
    assert_eq!(
        gh.view_calls()[0].1.as_deref(),
        Some(std::path::Path::new("/work"))
    );
}

#[test]
fn branch_argument_is_passed_to_pr_view() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let home = home(&fake.url);
    let gh = FakeGh::new(&[("feature-x", "cccccccccccc")], 42);
    answer(&home, &gh, "gh pr merge feature-x -R acme/api", "/work");
    assert!(gh.view_calls()[0].0.contains(&"feature-x".to_owned()));
}

#[test]
fn unknown_directory_is_unverified_and_gh_is_not_run() {
    let home = home(BAD_BASE);
    let gh = gh_for_5();
    let out = answer(&home, &gh, "cd $HOME/api && gh pr merge 5", "/work");
    assert_eq!(gh.view_calls().len(), 0);
    assert!(warning(&out).contains("could not check"), "{out}");
}

#[test]
fn chained_cd_is_unverified_and_gh_is_not_run() {
    let home = home(BAD_BASE);
    let gh = gh_for_5();
    answer(&home, &gh, "cd a && cd b && gh pr merge 5", "/work");
    assert_eq!(gh.view_calls().len(), 0);
}

// --- WarningTests (output format) ---

#[test]
fn warning_is_printed_as_system_message_and_allows() {
    let home = home(BAD_BASE);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    let value: Value = serde_json::from_str(&out).unwrap();
    assert!(value.get("hookSpecificOutput").is_none());
    assert!(
        value["systemMessage"]
            .as_str()
            .unwrap()
            .contains("could not check")
    );
}

#[test]
fn block_is_written_as_pre_tool_use_deny() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "pending" }))],
    );
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert!(
        value["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("blocked")
    );
}

#[test]
fn unknown_directory_with_known_repo_blocks_when_tracked() {
    // No PR number and an unknown directory: the repository is still known from -R.
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let gh = gh_for_5();
    let out = answer(
        &home,
        &gh,
        "cd $HOME/api && gh pr merge -R acme/api",
        "/work",
    );
    assert!(denied(&out), "{out}");
    assert_eq!(gh.call_count(), 0);
}

#[test]
fn system_without_id_is_an_error_not_a_null_url() {
    let fake = registry(json!({ "systems": [{ "name": "A" }] }), &[]);
    let home = home(&fake.url);
    // The repository has a System, so it is tracked: the error blocks.
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    let reqs = fake.requests.lock().unwrap();
    assert!(
        reqs.iter().all(|r| !r.path.contains("null")),
        "{:?}",
        reqs.iter().map(|r| &r.path).collect::<Vec<_>>()
    );
}

#[test]
fn an_unreadable_state_folder_blocks_a_repository_that_has_a_system() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "failed" }))],
    );
    let home = home(&fake.url);
    // A file in place of the state folder makes the read fail, not the save.
    std::fs::write(&home.config.state_dir, "").unwrap();
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository has a System."), "{out}");
    // A read failure is not a JSON problem: no format hint, no repair step.
    assert!(!out.contains("JSON object"), "{out}");
    assert!(!out.contains("repair or restore"), "{out}");
    assert!(out.contains("readable"), "{out}");
}

#[test]
fn a_failed_save_is_a_typed_tracked_save_error_with_the_path() {
    use merge_hook::hook::error::CheckError;
    let dir = tempfile::tempdir().unwrap();
    // The file is the parent of the target, so the folder cannot be made on any OS.
    let parent = dir.path().join("file");
    std::fs::write(&parent, "").unwrap();
    let path = parent.join("tracked.json");
    let err = store::save_json(&path, &json!({}), 0o600).unwrap_err();
    assert!(
        matches!(&err, CheckError::TrackedSave(p, _) if *p == path),
        "{err}"
    );
    assert!(err.to_string().contains("tracked.json"), "{err}");
}

#[test]
fn a_damaged_tracked_json_blocks_a_repository_that_has_a_system() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "failed" }))],
    );
    let home = home(&fake.url);
    std::fs::create_dir_all(&home.config.state_dir).unwrap();
    std::fs::write(home.config.state_dir.join("tracked.json"), "not json").unwrap();
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository has a System."), "{out}");
    assert!(out.contains("repair or restore"), "{out}");
}

#[cfg(unix)]
#[test]
fn a_failed_save_after_a_good_read_names_tracked_json() {
    use std::os::unix::fs::PermissionsExt;
    // Root writes into a 0o500 folder, so this cannot fail there.
    let uid = std::process::Command::new("id")
        .arg("-u")
        .output()
        .unwrap()
        .stdout;
    if String::from_utf8_lossy(&uid).trim() == "0" {
        return;
    }
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "failed" }))],
    );
    let home = home(&fake.url);
    // The folder reads (no tracked.json yet) but takes no new file.
    let dir = &home.config.state_dir;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(denied(&out), "{out}");
    assert!(out.contains("This repository has a System."), "{out}");
    assert!(
        out.contains("cannot save the list of tracked repositories"),
        "{out}"
    );
    assert!(out.contains("tracked.json"), "{out}");
    assert!(out.contains("no write access"), "{out}");
    assert!(out.contains("writable"), "{out}");
    assert_eq!(out.matches("then retry").count(), 1, "{out}");
}

#[test]
fn system_without_name_shows_a_label_not_its_id() {
    let fake = registry(
        json!({ "systems": [{ "system_id": "s1" }] }),
        &[("s1", 200, json!({ "status": "pending" }))],
    );
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("- unnamed System: pending"), "{out}");
    assert!(!out.contains("- s1:"), "{out}");
}

#[test]
fn approved_head_is_pinned_when_match_head_commit_differs() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = home(&fake.url);
    let out = answer(
        &home,
        &gh_for_5(),
        "gh pr merge 5 -R acme/api --match-head-commit 0000000000000000",
        "/work",
    );
    assert!(denied(&out), "{out}");
    assert!(out.contains("--match-head-commit"), "{out}");
}

#[test]
fn approved_head_is_allowed_when_match_head_commit_is_the_same() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = home(&fake.url);
    let out = answer(
        &home,
        &gh_for_5(),
        "gh pr merge 5 -R acme/api --match-head-commit=abc123def456789",
        "/work",
    );
    assert_eq!(out, "");
}

#[cfg(unix)]
#[test]
fn tracked_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = home(&fake.url);
    answer(&home, &gh_for_5(), MERGE, "/work");
    let mode = std::fs::metadata(home.config.state_dir.join("tracked.json"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

// --- MCP merges ---

#[test]
fn mcp_merge_of_unapproved_system_blocks() {
    let fake = registry(approved_system(), &[]);
    let home = home(&fake.url);
    let input = json!({ "owner": "acme", "repo": "api", "pull_number": 5 });
    let out = answer_mcp(&home, &gh_for_5(), input);
    assert!(denied(&out), "{out}");
    assert!(out.contains("no_run"), "{out}");
}

#[test]
fn mcp_merge_is_checked_against_its_own_pull_request() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = home(&fake.url);
    let gh = gh_for_5();
    let input = json!({ "owner": "acme", "repo": "api", "pull_number": 5 });
    assert_eq!(answer_mcp(&home, &gh, input), "");
    let views = gh.view_calls();
    assert_eq!(views.len(), 1);
    assert!(
        views[0].0.contains(&"acme/api".to_owned()),
        "{:?}",
        views[0]
    );
    assert!(views[0].0.contains(&"5".to_owned()), "{:?}", views[0]);
    assert_eq!(
        views[0].1, None,
        "an MCP merge does not use the working directory"
    );
}

#[test]
fn mcp_merge_without_pull_number_on_tracked_repository_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let gh = FakeGh::new(&[], 42);
    let input = json!({ "owner": "acme", "repo": "api" });
    assert!(denied(&answer_mcp(&home, &gh, input)));
    assert_eq!(gh.call_count(), 0);
}

#[test]
fn mcp_merge_without_pull_number_untracked_allows_with_warning() {
    let home = home(BAD_BASE);
    let gh = FakeGh::new(&[], 42);
    let input = json!({ "owner": "acme", "repo": "api" });
    let out = answer_mcp(&home, &gh, input);
    assert!(!denied(&out));
    assert!(warning(&out).contains("could not check"), "{out}");
    assert_eq!(gh.call_count(), 0);
}

#[test]
fn a_tracked_repository_named_by_host_or_url_still_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    for repo in [
        "github.com/acme/api",
        "https://github.com/acme/api",
        "Acme/API",
    ] {
        let command = format!("gh pr merge 5 -R {repo}");
        let out = answer(&home, &gh_for_5(), &command, "/work");
        assert!(denied(&out), "{repo}: {out}");
    }
}

#[test]
fn a_tracked_repository_named_only_by_the_url_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let command = "gh pr merge https://github.com/acme/api/pull/5";
    let no_answer = gh_for_5();
    assert!(denied(&answer(&home, &no_answer, command, "/work")));
}

#[test]
fn the_placeholder_repository_is_looked_up_from_the_directory() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let command = "gh api -X PUT repos/{owner}/{repo}/pulls/5/merge";
    let out = answer(&home, &gh_for_5(), command, "/work");
    assert!(denied(&out), "{out}");
}

#[test]
fn the_placeholder_with_gh_repo_looks_nothing_up() {
    let home = home(BAD_BASE);
    let gh = gh_for_5();
    let command = "GH_REPO=other/repo gh api -X PUT repos/{owner}/{repo}/pulls/5/merge";
    let out = answer(&home, &gh, command, "/work");
    assert!(warning(&out).contains("GH_REPO"), "{out}");
    assert_eq!(gh.call_count(), 0);
}

#[test]
fn unresolved_merge_without_repo_blocks_when_a_directory_remote_is_tracked() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let gh = FakeGh::new(&[], 42);
    for url in [
        "git@github.com:Acme/API.git",
        "https://x-access-token:secret@github.com/acme/api.git",
        "ssh://git@github.com:22/acme/api.git",
    ] {
        let repo = tempfile::tempdir().unwrap();
        for args in [&["init", "-q"][..], &["remote", "add", "upstream", url]] {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(repo.path())
                .status()
                .unwrap();
            assert!(status.success());
        }
        let cwd = repo.path().to_str().unwrap();
        let out = answer(&home, &gh, "gh pr merge 5", cwd);
        assert!(denied(&out), "{url}: {out}");
        assert!(!out.contains("secret"), "{out}");
        // A call that names another repository is not judged by the directory.
        for command in [
            "gh pr merge 5 -R other/repo",
            "gh pr merge https://ghe.example.com/other/repo/pull/5",
        ] {
            let out = answer(&home, &gh, command, cwd);
            assert!(!denied(&out), "{command}: {out}");
        }
    }
}

fn git_in(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn ssh_over_443_remote_of_a_tracked_repository_blocks() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = tempfile::tempdir().unwrap();
    git_in(repo.path(), &["init", "-q"]);
    let url = "ssh://git@ssh.github.com:443/acme/api.git";
    git_in(repo.path(), &["remote", "add", "origin", url]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    assert!(denied(&out), "{out}");
}

#[test]
fn a_remote_that_is_not_read_is_named_without_its_url() {
    let home = home(BAD_BASE);
    let repo = tempfile::tempdir().unwrap();
    git_in(repo.path(), &["init", "-q"]);
    let url = "https://secret@example.com/acme/api.git";
    git_in(repo.path(), &["remote", "add", "mirror", url]);
    let cwd = repo.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    let message = warning(&out);
    assert!(message.contains("mirror (host example.com"), "{message}");
    assert!(!message.contains("secret"), "{message}");
}

#[test]
fn a_failed_git_remote_is_not_reported_as_an_unknown_branch() {
    let home = home(BAD_BASE);
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let out = answer(&home, &FakeGh::new(&[], 42), "gh pr merge 5", cwd);
    let message = warning(&out);
    assert!(message.contains("git remote failed"), "{message}");
    assert!(!message.contains("current branch"), "{message}");
}

#[test]
fn the_placeholder_with_gh_repo_blocks_in_a_tracked_clone() {
    let home = home(BAD_BASE);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let repo = tempfile::tempdir().unwrap();
    git_in(repo.path(), &["init", "-q"]);
    let url = "git@github.com:acme/api.git";
    git_in(repo.path(), &["remote", "add", "origin", url]);
    let cwd = repo.path().to_str().unwrap();
    let command = "GH_REPO=other/repo gh api -X PUT repos/{owner}/{repo}/pulls/5/merge";
    let out = answer(&home, &FakeGh::new(&[], 42), command, cwd);
    assert!(denied(&out), "{out}");
}
