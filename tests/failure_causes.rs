//! Each failure names its cause and its next step. Fake registry, fake `gh`, no network.

mod support;

use std::collections::HashMap;
use std::sync::Arc;

use merge_hook::hook::error::CheckError;
use merge_hook::hook::{self, Guard};
use merge_hook::store;
use merge_hook::{TokenError, TokenSource};
use serde_json::{Value, json};
use support::*;

const BAD_BASE: &str = "http://127.0.0.1:1";
const MERGE: &str = "gh pr merge 5 -R acme/api";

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

fn approved_system() -> Value {
    json!({ "systems": [{ "system_id": "s1", "name": "Checkout" }] })
}

/// Write `text` as the tracked.json of `home`.
fn write_tracked(home: &Home, text: &str) {
    std::fs::create_dir_all(&home.config.state_dir).unwrap();
    std::fs::write(home.config.state_dir.join("tracked.json"), text).unwrap();
}

/// A damaged tracked.json blocks the merge, names the file once, and is left as it was.
fn assert_damaged_blocks(fake: &Fake, text: &str) {
    let home = home(&fake.url);
    write_tracked(&home, text);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert_eq!(out.matches("tracked.json").count(), 1, "{out}");
    let path = home.config.state_dir.join("tracked.json");
    assert_eq!(std::fs::read(&path).unwrap(), text.as_bytes());
}

/// Fake registry whose systems lookup answers `status` with `body`.
fn systems_answer(status: u16, body: Value) -> Fake {
    let handler: Handler = Arc::new(move |req: &Req| match req.path.as_str() {
        "/api/v1/github-repositories/42/systems" => (status, body.clone()),
        _ => (404, json!({ "error": "not_found" })),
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

fn gh_for_5() -> FakeGh {
    FakeGh::new(&[("5", "abc123def456789")], 42)
}

/// A token source that fails with an error that has a cause.
struct NoToken;

impl TokenSource for NoToken {
    fn token(&self) -> Result<String, TokenError> {
        Err(TokenError::SignedOut(
            "signed out, run `test sign-in`".into(),
        ))
    }
}

#[test]
fn damaged_tracked_file_blocks_an_unreachable_untracked_repository() {
    let home = home(BAD_BASE);
    write_tracked(&home, "{");
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("cannot reach FidesLayer"), "{out}");
    assert_eq!(out.matches("tracked.json").count(), 1, "{out}");
}

#[test]
fn damaged_tracked_file_blocks_a_system_that_is_not_approved() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "pending" }))],
    );
    assert_damaged_blocks(&fake, "{");
}

#[test]
fn damaged_tracked_file_blocks_a_system_that_is_approved() {
    let fake = registry(
        approved_system(),
        &[("s1", 200, json!({ "status": "approved" }))],
    );
    assert_damaged_blocks(&fake, "{");
}

#[test]
fn tracked_file_that_is_not_an_object_blocks() {
    let home = home(BAD_BASE);
    write_tracked(&home, "[]");
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert_eq!(out.matches("tracked.json").count(), 1, "{out}");
}

#[test]
fn missing_tracked_file_warns_and_allows_an_unreachable_repository() {
    let home = home(BAD_BASE);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(!denied(&out), "{out}");
    assert!(warning(&out).contains("could not check"), "{out}");
}

#[test]
fn token_error_is_the_source_of_check_error_token() {
    let err = CheckError::Token(TokenError::SignedOut("signed out".into()));
    let cause = std::error::Error::source(&err).expect("a cause");
    assert_eq!(cause.to_string(), "signed out");
}

#[test]
fn token_cause_is_shown_once() {
    let home = home(BAD_BASE);
    let gh = gh_for_5();
    let guard = Guard {
        config: &home.config,
        gh: &gh,
        tokens: &NoToken,
    };
    let mut out = Vec::new();
    let _ = hook::run(bash_event(MERGE, "/work").as_bytes(), &mut out, &guard);
    let text = warning(&String::from_utf8(out).unwrap());
    assert!(text.contains("cannot get a FidesLayer token"), "{text}");
    assert_eq!(text.matches("signed out").count(), 1, "{text}");
}

#[test]
fn registry_403_hides_its_text_and_names_the_next_step() {
    let fake = systems_answer(403, json!({ "error": "forbidden_for_user" }));
    let home = home(&fake.url);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(!out.contains("forbidden_for_user"), "{out}");
    assert!(out.contains("Check your FidesLayer access"), "{out}");
    assert!(out.contains("Fix the cause"), "{out}");
}

#[test]
fn registry_503_blames_the_registry_and_has_no_fix_the_cause() {
    let fake = systems_answer(503, json!({ "error": "down_for_maintenance" }));
    let home = home(&fake.url);
    store::remember_tracked(&home.config, "acme/api", 42).unwrap();
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(!out.contains("down_for_maintenance"), "{out}");
    assert!(out.contains("side of FidesLayer"), "{out}");
    assert!(!out.contains("Fix the cause"), "{out}");
}

#[test]
fn validation_503_names_the_validation_lookup() {
    let fake = registry(
        approved_system(),
        &[("s1", 503, json!({ "error": "down_for_maintenance" }))],
    );
    let home = home(&fake.url);
    let out = answer(&home, &gh_for_5(), MERGE, "/work");
    assert!(denied(&out), "{out}");
    assert!(out.contains("validation lookup"), "{out}");
    assert!(!out.contains("systems lookup"), "{out}");
    assert!(!out.contains("down_for_maintenance"), "{out}");
    assert!(out.contains("side of FidesLayer"), "{out}");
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
