//! The PreToolUse hook. The library finds merges in a Bash command. This
//! module checks each merge and writes the answer.

pub mod decide;
pub mod github;
pub mod registry;
mod rest;
pub mod target;

use std::cell::RefCell;
use std::io::{Read, Write};
use std::process::ExitCode;

use gh_pr_merge_hook::{HookResponse, handle};
use serde_json::{Value, json};

use crate::TokenSource;
use crate::config::Config;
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
    if input.read_to_end(&mut raw).is_err() {
        return ExitCode::SUCCESS;
    }
    let event = match polyhook::read_from(&mut raw.as_slice()) {
        Ok(event) => event,
        Err(err) => {
            eprintln!("merge-hook: cannot read the hook event: {err}");
            // Block only input that may be a merge. Other bad input passes.
            let text = String::from_utf8_lossy(&raw).to_lowercase();
            let may_merge = text.contains("gh") && text.contains("merge");
            return ExitCode::from(if may_merge { 2 } else { 0 });
        }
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

    match response {
        Some(block @ HookResponse::BlockResponse(_)) => {
            if polyhook::respond_to(&mut out, &block).is_err() {
                return ExitCode::from(2);
            }
        }
        _ => {
            let warnings = warnings.into_inner();
            if !warnings.is_empty() {
                let message = warnings.join("\n");
                let _ = writeln!(out, "{}", json!({ "systemMessage": message.trim() }));
            }
        }
    }
    ExitCode::SUCCESS
}
