//! The PreToolUse hook. The library finds merges in a Bash command. This
//! module checks each merge and writes the answer.

pub mod decide;
pub mod error;
pub mod github;
pub mod registry;
mod rest;
pub mod target;

use std::cell::RefCell;
use std::io::{Read, Write};
use std::process::ExitCode;

use gh_pr_merge_hook::{HookError, HookResponse, handle};
use serde_json::{Value, json};

use crate::TokenSource;
use crate::config::Config;
use crate::http;
use decide::Outcome;
use github::Gh;

/// What the hook needs from its surroundings.
pub struct Guard<'a> {
    pub config: &'a Config,
    pub gh: &'a dyn Gh,
    pub tokens: &'a dyn TokenSource,
}

/// Read one hook event from `input`, check every merge in it, write the answer.
pub fn run(mut input: impl Read, mut out: impl Write, guard: &Guard) -> ExitCode {
    let mut raw = Vec::new();
    if let Err(err) = input.read_to_end(&mut raw) {
        // What was read can already name a merge.
        return unreadable(&raw, err.to_string());
    }
    let event = match polyhook::read_from(&mut raw.as_slice()) {
        Ok(event) => event,
        Err(cause) => return unreadable(&raw, cause),
    };
    let cwd = serde_json::from_slice::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("cwd").and_then(Value::as_str).map(str::to_owned));
    let command = event
        .input
        .as_ref()
        .and_then(|i| i.get("command"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    let warnings = RefCell::new(Vec::new());
    let response = handle(&event, |merge, _| {
        match decide::check(guard, merge, cwd.as_deref(), &command) {
            Outcome::Allow => HookResponse::approve(),
            Outcome::Warn(message) => {
                warnings.borrow_mut().push(message);
                HookResponse::approve()
            }
            Outcome::Block(message) => HookResponse::block(&message),
        }
    });

    let written = match response {
        Some(block @ HookResponse::BlockResponse(_)) => {
            polyhook::respond_to(&mut out, &block).map_err(|e| e.to_string())
        }
        _ => {
            let warnings = warnings.into_inner();
            if warnings.is_empty() {
                Ok(())
            } else {
                let message = warnings.join("\n");
                writeln!(out, "{}", json!({ "systemMessage": message.trim() }))
                    .map_err(|e| e.to_string())
            }
        }
    };
    // An answer left in the buffer is lost without a word: the merge would run.
    match written.and_then(|()| out.flush().map_err(|e| e.to_string())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(cause) => {
            let error = HookError::Respond(cause);
            eprintln!("merge-hook: {error} (trace code: {})", http::trace_id());
            ExitCode::from(2)
        }
    }
}

/// Report input that is not a hook event. The library owns the rule: only
/// input that may be a merge blocks, in any letter case.
fn unreadable(raw: &[u8], cause: String) -> ExitCode {
    let error = HookError::unreadable(&raw.to_ascii_lowercase(), cause);
    eprintln!("merge-hook: {error} (trace code: {})", http::trace_id());
    ExitCode::from(if error.blocks() { 2 } else { 0 })
}
