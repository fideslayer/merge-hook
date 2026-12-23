//! Where the hook keeps its files and which FidesLayer servers it calls.

use std::path::PathBuf;

use anyhow::{Context, Result};

pub const MCP_URL: &str = "https://mcp.fideslayer.com";
pub const REGISTRY_URL: &str = "https://registry.fideslayer.com";

#[derive(Debug, Clone)]
pub struct Config {
    /// `~/.fideslayer`: the binary, `auth.json` and `tracked.json`.
    pub state_dir: PathBuf,
    /// `$CLAUDE_CONFIG_DIR`, or `~/.claude`.
    pub claude_dir: PathBuf,
    pub mcp_url: String,
    pub registry_url: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        Ok(Self {
            state_dir: home.join(".fideslayer"),
            claude_dir,
            mcp_url: MCP_URL.to_owned(),
            registry_url: REGISTRY_URL.to_owned(),
        })
    }

    pub fn binary_path(&self) -> PathBuf {
        self.state_dir.join("merge-hook")
    }

    pub fn auth_path(&self) -> PathBuf {
        self.state_dir.join("auth.json")
    }

    pub fn tracked_path(&self) -> PathBuf {
        self.state_dir.join("tracked.json")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.claude_dir.join("settings.json")
    }
}
