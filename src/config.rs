//! What the check needs from the CLI.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    /// FidesLayer registry base URL.
    pub registry_url: String,
    /// Folder for `tracked.json`.
    pub state_dir: PathBuf,
    /// Shown when the registry refuses the sign-in, e.g. "run `fideslayer login`".
    pub sign_in_hint: String,
}
