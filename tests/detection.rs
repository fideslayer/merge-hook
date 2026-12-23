//! Merge detection, as the library reports it. Maps the Python
//! DetectionTests cases, including the MCP-tool cases.

use gh_pr_merge_hook::{HookResponse, Merge, Via, detect, handle};
use serde_json::{Value, json};

fn only(command: &str) -> Merge {
    let merges = detect(command);
    assert_eq!(
        merges.len(),
        1,
        "expected one merge in {command:?}, got {merges:?}"
    );
    merges.into_iter().next().unwrap()
}

#[test]
fn cli_merge_with_repo_flag_is_detected() {
    let merge = only("gh pr merge 5 -R acme/api --squash");
    assert_eq!(merge.via, Via::Cli);
    assert_eq!(
        (merge.pr.as_deref(), merge.repo.as_deref()),
        (Some("5"), Some("acme/api"))
    );
}

#[test]
fn merge_after_a_chain_with_pr_url_is_detected() {
    let merge = only("cd repo && gh pr merge https://github.com/acme/api/pull/7");
    assert_eq!(
        merge.pr.as_deref(),
        Some("https://github.com/acme/api/pull/7")
    );
}

#[test]
fn api_merge_call_is_detected() {
    let merge = only("gh api -X PUT repos/acme/api/pulls/9/merge");
    assert_eq!(merge.via, Via::Rest);
    assert_eq!(
        (merge.pr.as_deref(), merge.repo.as_deref()),
        (Some("9"), Some("acme/api"))
    );
}

#[test]
fn other_gh_and_shell_commands_are_ignored() {
    for command in [
        "gh pr view 5",
        "git status",
        "gh api repos/acme/api/pulls/9",
    ] {
        assert!(detect(command).is_empty(), "{command:?} is not a merge");
    }
}

#[test]
fn option_values_are_not_the_pr_number() {
    let merge = only("gh pr merge -t 7 -b 8 -F 3 -A 4 --match-head-commit 6 5 -R acme/api");
    assert_eq!(merge.pr.as_deref(), Some("5"));
}

#[test]
fn branch_argument_is_kept_as_the_target() {
    let merge = only("gh pr merge feature-x -R acme/api");
    assert_eq!(merge.pr.as_deref(), Some("feature-x"));
}

#[test]
fn read_only_api_call_is_not_a_merge() {
    for command in [
        "gh api repos/acme/api/pulls/9/merge",
        "gh api -X GET repos/acme/api/pulls/9/merge",
    ] {
        assert!(detect(command).is_empty(), "{command:?} is not a merge");
    }
}

#[test]
fn api_repo_comes_from_the_same_url_as_the_pr() {
    let merge =
        only("gh api repos/acme/api/pulls/1 && gh api -X PUT repos/other/lib/pulls/2/merge");
    assert_eq!(
        (merge.pr.as_deref(), merge.repo.as_deref()),
        (Some("2"), Some("other/lib"))
    );
}

#[test]
fn cd_before_merge_is_reported_as_directory() {
    assert_eq!(only("cd repo && gh pr merge 5").cd.as_deref(), Some("repo"));
    assert_eq!(
        only("cd /srv/api; gh pr merge 5").cd.as_deref(),
        Some("/srv/api")
    );
    assert_eq!(only("gh pr merge 5").cd, None);
}

#[test]
fn every_merge_in_one_command_is_reported() {
    assert_eq!(
        detect("gh pr merge 5 -R acme/api && gh pr merge 6 -R acme/api").len(),
        2
    );
}

/// The merges an MCP tool call makes, as the library reports them.
fn mcp_merges(tool: &str, input: Value) -> Vec<Merge> {
    let raw = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
        "cwd": "/work",
        "session_id": "s1",
    })
    .to_string();
    let event = polyhook::read_from(&mut raw.as_bytes()).expect("event");
    let mut merges = Vec::new();
    handle(&event, |merge, _| {
        merges.push(merge.clone());
        HookResponse::approve()
    });
    merges
}

#[test]
fn mcp_merge_tool_is_detected() {
    let input = json!({ "owner": "acme", "repo": "api", "pull_number": 5 });
    let merges = mcp_merges("mcp__github__merge_pull_request", input);
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].via, Via::Mcp);
    assert_eq!(merges[0].repo.as_deref(), Some("acme/api"));
    assert_eq!(merges[0].pr.as_deref(), Some("5"));
}

#[test]
fn other_mcp_tools_are_ignored() {
    let input = json!({ "owner": "acme", "repo": "api", "pull_number": 5 });
    assert!(mcp_merges("mcp__github__create_pull_request", input.clone()).is_empty());
    assert!(mcp_merges("mcp__github__get_pull_request", input).is_empty());
}

#[test]
fn auto_merge_routes_are_detected() {
    let merge = only("gh api -X PUT repos/acme/api/pulls/9/ccr/auto_merge");
    assert_eq!(merge.pr.as_deref(), Some("9"));
    let call = br#"{"hook_event_name":"PreToolUse","tool_name":"mcp__github__enable_pr_auto_merge","tool_input":{"owner":"acme","repo":"api","pull_number":9}}"#;
    let mut seen = 0;
    let event = polyhook::read_from(&mut &call[..]).unwrap();
    handle(&event, |_, _| {
        seen += 1;
        HookResponse::approve()
    });
    assert_eq!(seen, 1);
}
