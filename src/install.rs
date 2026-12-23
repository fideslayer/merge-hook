//! Copies the binary into `~/.fideslayer` and edits Claude Code's settings.
//! Only the hook entry this tool owns is added or removed.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::store;

/// Marks a hook command as ours. Also matches the old Python hook path.
const MARK: &str = "fideslayer/merge-hook";
/// Bash commands, and MCP tools that merge a pull request.
const MATCHER: &str = "Bash|mcp__.*merge_pull_request";

/// Copy `exe` into place and add one `PreToolUse` entry for it, replacing any older entry of ours.
/// Returns the settings file that changed.
pub fn install(config: &Config, exe: &Path) -> Result<PathBuf> {
    let dst = config.binary_path();
    if fs::canonicalize(exe).ok() != fs::canonicalize(&dst).ok() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&config.state_dir)?;
        fs::copy(exe, &dst)?;
    }
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755))?;

    let path = config.settings_path();
    let mut settings = store::read_settings(&path)?;
    let entry = json!({
        "matcher": MATCHER,
        "hooks": [{ "type": "command", "command": format!("\"{}\" hook", dst.display()) }],
    });
    let mut pre = pre_tool_use(&settings)?;
    pre = without_ours(pre);
    pre.push(entry);
    set_pre_tool_use(&mut settings, pre);
    store::save_json(&path, &Value::Object(settings), store::file_mode(&path))?;
    Ok(path)
}

/// Remove only this tool's hook entries. Returns the settings file, or `None`
/// when no settings file exists.
pub fn uninstall(config: &Config) -> Result<Option<PathBuf>> {
    let path = config.settings_path();
    if !path.exists() {
        return Ok(None);
    }
    let mut settings = store::read_settings(&path)?;
    if settings
        .get("hooks")
        .and_then(|h| h.get("PreToolUse"))
        .is_some()
    {
        let pre = without_ours(pre_tool_use(&settings)?);
        set_pre_tool_use(&mut settings, pre);
    }
    store::save_json(&path, &Value::Object(settings), store::file_mode(&path))?;
    Ok(Some(path))
}

fn pre_tool_use(settings: &Map<String, Value>) -> Result<Vec<Value>> {
    match settings.get("hooks").and_then(|h| h.get("PreToolUse")) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list.clone()),
        Some(_) => bail!("hooks.PreToolUse in settings.json is not a list; fix it, then try again"),
    }
}

fn set_pre_tool_use(settings: &mut Map<String, Value>, pre: Vec<Value>) {
    let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
    if let Some(map) = hooks.as_object_mut() {
        map.insert("PreToolUse".to_owned(), Value::Array(pre));
    }
}

fn is_ours(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(MARK))
}

/// Drop our hooks from each matcher entry. An entry left with no hooks is dropped.
/// An entry that had no hooks, or an empty list, is kept as it was.
fn without_ours(entries: Vec<Value>) -> Vec<Value> {
    let mut kept = Vec::new();
    for entry in entries {
        let Some(inner) = entry.get("hooks").and_then(Value::as_array).cloned() else {
            kept.push(entry);
            continue;
        };
        let left: Vec<Value> = inner.iter().filter(|h| !is_ours(h)).cloned().collect();
        if !left.is_empty() || inner.is_empty() {
            let mut entry = entry;
            entry["hooks"] = Value::Array(left);
            kept.push(entry);
        }
    }
    kept
}
