//! The real `gh` runner. A missing or signed-out `gh` gives a message that
//! names the problem and the command to run. No token is printed.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use merge_hook::hook::error::CheckError;
use merge_hook::hook::github::{Cli, Gh};

/// One test at a time: a script cannot run while another thread's fork still
/// holds it open for writing ("Text file busy").
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A `gh` stand-in: a shell script with `body` as its commands.
fn fake_gh(dir: &tempfile::TempDir, body: &str) -> PathBuf {
    let path = dir.path().join("gh");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn run_error(program: PathBuf) -> String {
    let cli = Cli { program };
    cli.run(&["pr".to_owned(), "view".to_owned()], None)
        .unwrap_err()
        .to_string()
}

#[test]
fn missing_directory_is_not_blamed_on_gh() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let gh = fake_gh(&dir, "exit 0");
    let missing = dir.path().join("no-such-dir");
    let cli = Cli { program: gh };
    let message = cli
        .run(&["pr".to_owned(), "view".to_owned()], Some(&missing))
        .unwrap_err()
        .to_string();
    assert_eq!(
        message,
        format!(
            "cannot run gh: the directory {} does not exist.",
            missing.display()
        )
    );
}

#[test]
fn missing_gh_says_install_it() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        run_error(dir.path().join("no-such-gh")),
        "gh is not installed. Install the GitHub CLI (gh), then run `gh auth login`."
    );
}

#[test]
fn signed_out_gh_says_run_auth_login() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    // Exit code 4 is gh's "authentication required". The token in stderr must not show.
    let gh = fake_gh(&dir, "echo 'token ghp_SECRET' >&2\nexit 4");
    let message = run_error(gh);
    assert_eq!(message, "gh is not signed in. Run `gh auth login`.");
    assert!(!message.contains("ghp_"));
}

#[test]
fn other_failure_without_stderr_gives_exit_code() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let gh = fake_gh(&dir, "exit 1");
    assert_eq!(run_error(gh), "gh failed with exit code 1.");
}

#[test]
fn a_graphql_refusal_is_told_apart_from_other_failures() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let body =
        "echo 'HTTP 403: GitHub GraphQL is not available from Claude Code sessions' >&2\nexit 1";
    let cli = Cli {
        program: fake_gh(&dir, body),
    };
    let err = cli.run(&["pr".to_owned()], None).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<CheckError>(),
        Some(CheckError::GraphqlRefused)
    ));
}

#[test]
fn a_large_answer_does_not_stall_gh() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let cli = Cli {
        program: fake_gh(&dir, "head -c 200000 /dev/zero | tr '\\0' x"),
    };
    assert_eq!(cli.run(&["api".to_owned()], None).unwrap().len(), 200_000);
}

#[test]
fn a_child_that_keeps_the_pipe_open_does_not_outlive_the_time_limit() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    // `gh` exits at once, but its child keeps stdout open past the 15-second limit.
    let gh = fake_gh(&dir, "sleep 30 &\nexit 0");
    let started = std::time::Instant::now();
    assert_eq!(run_error(gh), "gh pr timed out");
    assert!(started.elapsed() < std::time::Duration::from_secs(25));
}
