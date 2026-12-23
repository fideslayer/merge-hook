//! FidesLayer merge hook. Blocks an AI agent's pull request merge until
//! FidesLayer approves the exact commit. The `gh-pr-merge-hook` library finds
//! the merge; this crate decides.

pub mod account;
pub mod config;
pub mod hook;
pub mod http;
pub mod install;
pub mod store;
