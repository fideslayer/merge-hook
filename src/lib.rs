//! FidesLayer local merge check. The hook reads an agent hook event, finds
//! a GitHub pull request merge with `gh-pr-merge-hook`, and asks FidesLayer
//! whether the exact commit is approved. The CLI supplies the sign-in and the
//! config; this crate decides.

use std::io;
use std::process::ExitCode;

pub mod hook;
mod http;
pub mod store;

mod config;
pub use config::Config;

/// Why the token source has no token. Its text is the cause the hook shows.
#[derive(Debug)]
pub struct TokenError(pub String);

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TokenError {}

/// Supplies the FidesLayer access token. The `Err` names the cause; the hook shows it.
pub trait TokenSource {
    fn token(&self) -> Result<String, TokenError>;
}

/// Read one agent hook event from stdin, check its merges, write the decision to stdout.
pub fn run(tokens: &dyn TokenSource, config: &Config) -> ExitCode {
    let guard = hook::Guard {
        config,
        gh: &hook::github::Cli::default(),
        tokens,
    };
    hook::run(io::stdin().lock(), io::stdout().lock(), &guard)
}
