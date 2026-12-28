//! The trace code: each registry call carries a traceparent, and each block and
//! warning ends with a code. A fake registry and a fake `gh`, no network.

mod support;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use merge_hook::hook::{self, Guard};
use merge_hook::store;
use serde_json::{Value, json};
use support::*;

const BAD_BASE: &str = "http://127.0.0.1:1";

/// Fake registry. `validations` maps a System id to an answer.
fn registry(systems: Value, validations: &[(&str, u16, Value)]) -> Fake {
    let validations: HashMap<String, (u16, Value)> = validations
        .iter()
        .map(|(k, s, b)| (k.to_string(), (*s, b.clone())))
        .collect();
    let handler: Handler = Arc::new(move |req: &Req| {
        let segments: Vec<&str> = req.path.split('/').collect();
        match req.path.as_str() {
            "/api/v1/github-repositories/42/systems" => (200, systems.clone()),
            _ if segments.get(3) == Some(&"systems") => validations
                .get(segments[4])
                .cloned()
                .unwrap_or((404, json!({ "error": "no_run" }))),
            _ => (404, json!({ "error": "not_found" })),
        }
    });
    serve(handler)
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

const MERGE: &str = "gh pr merge 5 -R acme/api";

fn gh_for_5() -> FakeGh {
    FakeGh::new(&[("5", "abc123def456789")], 42)
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Check a traceparent and return its trace id and span id.
fn split(value: &str) -> (String, String) {
    let parts: Vec<&str> = value.split('-').collect();
    assert_eq!(parts.len(), 4, "{value}");
    assert_eq!((parts[0], parts[3]), ("00", "01"), "{value}");
    assert!(is_hex(parts[1], 32) && is_hex(parts[2], 16), "{value}");
    assert!(parts[1].bytes().any(|b| b != b'0'), "{value}");
    assert!(parts[2].bytes().any(|b| b != b'0'), "{value}");
    (parts[1].to_owned(), parts[2].to_owned())
}

#[test]
fn every_request_carries_one_trace_and_its_own_span() {
    let systems = json!({ "systems": [{ "system_id": "s1" }, { "system_id": "s2" }] });
    let approved = json!({ "status": "approved" });
    let fake = registry(
        systems,
        &[("s1", 200, approved.clone()), ("s2", 200, approved)],
    );
    let home = home(&fake.url);
    assert_eq!(answer(&home, &gh_for_5(), MERGE, "/work"), "");
    let requests = fake.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    let ids: Vec<(String, String)> = requests
        .iter()
        .map(|r| split(r.traceparent.as_deref().expect("traceparent")))
        .collect();
    assert!(ids.iter().all(|(trace, _)| *trace == ids[0].0));
    let spans: HashSet<&String> = ids.iter().map(|(_, span)| span).collect();
    assert_eq!(spans.len(), 3);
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

/// The trace id that the fake registry got on its first request.
fn sent_trace(fake: &Fake) -> String {
    let requests = fake.requests.lock().unwrap();
    let value = requests[0].traceparent.as_deref().expect("traceparent");
    split(value).0
}

#[test]
fn each_line_of_the_block_has_the_code_of_its_answer() {
    let systems = json!({ "systems": [{ "system_id": "s1", "name": "A" }, { "system_id": "s2", "name": "B" }] });
    let fake = registry(
        systems,
        &[
            (
                "s1",
                200,
                json!({ "status": "pending", "trace_id": "reg-1" }),
            ),
            ("s2", 200, json!({ "status": "pending" })),
        ],
    );
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("- A: pending (trace code: reg-1)"), "{out}");
    let sent = sent_trace(&fake);
    assert!(
        out.contains(&format!("- B: pending (trace code: {sent})")),
        "{out}"
    );
}

#[test]
fn registry_401_and_500_show_the_code_of_their_answer() {
    for (status, code) in [(401, "reg-401"), (500, "reg-500")] {
        let handler: Handler = Arc::new(move |req: &Req| match req.path.as_str() {
            "/api/v1/github-repositories/42/systems" => {
                (status, json!({ "error": "x", "trace_id": code }))
            }
            _ => (404, json!({ "error": "not_found" })),
        });
        let fake = serve(handler);
        let home = home(&fake.url);
        store::remember_tracked(&home.config, "acme/api", 42).unwrap();
        let out = answer(&home, &gh_for_5(), MERGE, "/work");
        assert!(denied(&out), "{out}");
        assert!(out.contains(&format!("(trace code: {code})")), "{out}");
        assert!(!out.contains(&sent_trace(&fake)), "{out}");
    }
}

#[test]
fn untracked_warning_and_pinned_block_show_the_sent_code() {
    let handler: Handler = Arc::new(|req: &Req| match req.path.as_str() {
        "/api/v1/github-repositories/42/systems" => (500, json!({ "error": "x" })),
        _ => (404, json!({ "error": "not_found" })),
    });
    let fake = serve(handler);
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(!denied(&out), "{out}");
    let sent = sent_trace(&fake);
    assert!(
        warning(&out).ends_with(&format!("(trace code: {sent})")),
        "{out}"
    );

    let fake = registry(
        json!({ "systems": [{ "system_id": "s1" }] }),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    let home = support::home(&fake.url);
    let pinned = format!("{MERGE} --match-head-commit deadbeef");
    let out = answer(&home, &gh_for_5(), &pinned, "/work");
    assert!(denied(&out), "{out}");
    let sent = sent_trace(&fake);
    assert!(out.contains(&format!("(trace code: {sent})")), "{out}");
}

#[test]
fn token_failure_with_its_own_code_has_one_code() {
    let fake = registry(json!({ "systems": [] }), &[]);
    let mut home = home(&fake.url);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    home.tokens = Tokens(Err("renewal failed (trace code: abc)".to_owned()));
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("(trace code: abc)"), "{out}");
    assert_eq!(out.matches("(trace code: ").count(), 1, "{out}");
}

#[test]
fn input_that_is_not_a_hook_event_has_a_code() {
    let exe = std::env::current_exe().unwrap();
    let child = std::process::Command::new(exe)
        .args(["--exact", "unreadable_input_helper", "--nocapture"])
        .env("TRACE_CHILD", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&child.stderr);
    assert!(err.contains("merge-hook: "), "{err}");
    assert!(err.contains("(trace code: "), "{err}");
}

/// Runs only in the child process of the test above.
#[test]
fn unreadable_input_helper() {
    if std::env::var_os("TRACE_CHILD").is_none() {
        return;
    }
    let home = home(BAD_BASE);
    let gh = FakeGh::new(&[], 42);
    let guard = Guard {
        config: &home.config,
        gh: &gh,
        tokens: &home.tokens,
    };
    let _ = hook::run(&b"gh pr merge 5"[..], Vec::new(), &guard);
}
