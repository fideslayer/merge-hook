//! Private JSON files: the sign-in, the tracked repositories and Claude Code's
//! settings. Writes are atomic and keep the file mode.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::config::Config;

/// Read a JSON file. A missing or invalid file reads as `None`.
pub fn load_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The mode of an existing file, or `0600` for a new one.
pub fn file_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o777)
        .unwrap_or(0o600)
}

/// Write `value` to `path` atomically with `mode`. Creates the folder as `0700`.
pub fn save_json(path: &Path, value: &Value, mode: u32) -> Result<()> {
    let dir = path.parent().context("path has no folder")?;
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let name = path.file_name().context("path has no file name")?;
    // Unique per process and call, so two writers never share a temp file.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_file_name(format!(
        "{}.{}.{nonce}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)?;
    file.write_all(format!("{}\n", serde_json::to_string_pretty(value)?).as_bytes())?;
    drop(file);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Repositories that have a System, mapped to their numeric id.
pub fn tracked(config: &Config) -> Map<String, Value> {
    match load_json(&config.tracked_path()) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

pub fn remember_tracked(config: &Config, repo: &str, repo_id: u64) -> Result<()> {
    let mut map = tracked(config);
    map.insert(repo.to_owned(), Value::from(repo_id));
    save_json(&config.tracked_path(), &Value::Object(map), 0o600)
}

/// Read Claude Code settings. A missing file is an empty object. Invalid JSON
/// is an error, so the file is never overwritten.
pub fn read_settings(path: &Path) -> Result<Map<String, Value>> {
    if !path.exists() {
        return Ok(Map::new());
    }
    match load_json(path) {
        Some(Value::Object(map)) => Ok(map),
        _ => bail!(
            "{} is not a valid JSON object; fix it, then install again",
            path.display()
        ),
    }
}
