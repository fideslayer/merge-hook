//! Private JSON files: the tracked repositories. Writes are atomic.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Map, Value};

use crate::config::Config;
use crate::hook::error::{CheckError, SaveCause};

/// Write `value` to `path` atomically with `mode`. Creates the folder as `0700`.
/// Windows has no mode bits, so there `mode` is ignored.
pub fn save_json(path: &Path, value: &Value, mode: u32) -> Result<(), CheckError> {
    write_json(path, value, mode).map_err(|cause| CheckError::TrackedSave(path.to_owned(), cause))
}

fn write_json(path: &Path, value: &Value, mode: u32) -> Result<(), SaveCause> {
    let dir = path
        .parent()
        .ok_or(SaveCause::BadPath("path has no folder"))?;
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(dir)?;
    let name = path
        .file_name()
        .ok_or(SaveCause::BadPath("path has no file name"))?;
    // Unique per process and call, so two writers never share a temp file.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_file_name(format!(
        "{}.{}.{nonce}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(mode);
    let mut file = options.open(&tmp)?;
    file.write_all(format!("{}\n", serde_json::to_string_pretty(value)?).as_bytes())?;
    drop(file);
    #[cfg(unix)]
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    #[cfg(not(unix))]
    let _ = mode;
    rename(&tmp, path)?;
    Ok(())
}

/// Rename `from` to `to`. Windows fails a rename while another process holds
/// the file, so it retries there: 10 more times, 50 ms apart. Unix does not retry.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let retries = if cfg!(windows) { 10 } else { 0 };
    for _ in 0..retries {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    fs::rename(from, to)
}

/// Repositories that have a System, mapped to their numeric id. A missing file is empty.
pub fn tracked(config: &Config) -> Result<Map<String, Value>> {
    let path = tracked_path(config);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(err) => return Err(CheckError::TrackedRead(path, err).into()),
    };
    serde_json::from_str::<Map<String, Value>>(&text)
        .map_err(|err| CheckError::TrackedParse(path, err).into())
}

fn tracked_path(config: &Config) -> std::path::PathBuf {
    config.state_dir.join("tracked.json")
}

pub fn remember_tracked(config: &Config, repo: &str, repo_id: u64) -> Result<()> {
    let mut map = tracked(config)?;
    map.insert(repo.to_owned(), Value::from(repo_id));
    Ok(save_json(
        &tracked_path(config),
        &Value::Object(map),
        0o600,
    )?)
}
