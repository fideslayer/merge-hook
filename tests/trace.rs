//! The trace code: each registry call carries a traceparent, and each block and
//! warning ends with a code. A fake registry and a fake `gh`, no network.

mod support;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use merge_hook::hook::{self, Guard};
use serde_json::{Value, json};
use support::*;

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
