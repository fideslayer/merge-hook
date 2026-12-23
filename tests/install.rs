//! Install and uninstall edit only this tool's hook entry. Maps the Python
//! SettingsTests cases.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use merge_hook::install;
use serde_json::{Value, json};
use support::*;

fn fake_binary(home: &Home) -> std::path::PathBuf {
    let exe = home.dir.path().join("downloaded-merge-hook");
    fs::write(&exe, b"binary").unwrap();
    exe
}

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn original() -> Value {
    json!({
        "model": "x",
        "hooks": { "PreToolUse": [{ "matcher": "Write", "hooks": [{ "type": "command", "command": "echo keep" }] }] }
    })
}

fn write_settings(home: &Home, value: &Value) {
    fs::create_dir_all(&home.config.claude_dir).unwrap();
    fs::write(home.config.settings_path(), value.to_string()).unwrap();
}

fn commands(settings: &Value) -> Vec<String> {
    settings["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["hooks"].as_array().unwrap().clone())
        .map(|h| h["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn install_keeps_other_settings_and_is_idempotent() {
    let home = home("http://127.0.0.1:1");
    write_settings(&home, &original());
    let exe = fake_binary(&home);
    install::install(&home.config, &exe).unwrap();
    let first = fs::read_to_string(home.config.settings_path()).unwrap();
    install::install(&home.config, &exe).unwrap();
    assert_eq!(
        fs::read_to_string(home.config.settings_path()).unwrap(),
        first
    );

    let data: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(data["model"], "x");
    let cmds = commands(&data);
    assert!(cmds.contains(&"echo keep".to_owned()));
    assert_eq!(
        cmds.iter()
            .filter(|c| c.contains("fideslayer/merge-hook"))
            .count(),
        1
    );
    assert_eq!(
        data["hooks"]["PreToolUse"][1]["matcher"],
        "Bash|mcp__.*merge_pull_request"
    );
}

#[test]
fn install_replaces_an_older_entry_of_this_hook() {
    let home = home("http://127.0.0.1:1");
    write_settings(
        &home,
        &json!({ "hooks": { "PreToolUse": [
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": "\"/old/fideslayer/merge-hook\" hook" }] },
            { "matcher": "Write", "hooks": [{ "type": "command", "command": "echo keep" }] }
        ] } }),
    );
    install::install(&home.config, &fake_binary(&home)).unwrap();
    let data: Value =
        serde_json::from_str(&fs::read_to_string(home.config.settings_path()).unwrap()).unwrap();
    let cmds = commands(&data);
    assert!(!cmds.iter().any(|c| c.contains("/old/")), "{cmds:?}");
    assert!(cmds.contains(&"echo keep".to_owned()));
    let pre = data["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[1]["matcher"], "Bash|mcp__.*merge_pull_request");
}

#[test]
fn install_copies_the_binary_as_executable() {
    let home = home("http://127.0.0.1:1");
    let exe = fake_binary(&home);
    install::install(&home.config, &exe).unwrap();
    assert_eq!(fs::read(home.config.binary_path()).unwrap(), b"binary");
    assert_eq!(mode(&home.config.binary_path()), 0o755);
}

#[test]
fn invalid_settings_are_refused_and_not_overwritten() {
    let home = home("http://127.0.0.1:1");
    fs::create_dir_all(&home.config.claude_dir).unwrap();
    fs::write(home.config.settings_path(), "{not json").unwrap();
    assert!(install::install(&home.config, &fake_binary(&home)).is_err());
    assert_eq!(
        fs::read_to_string(home.config.settings_path()).unwrap(),
        "{not json"
    );
}

#[test]
fn uninstall_removes_only_the_hook() {
    let home = home("http://127.0.0.1:1");
    write_settings(&home, &original());
    install::install(&home.config, &fake_binary(&home)).unwrap();
    install::uninstall(&home.config).unwrap();
    let data: Value =
        serde_json::from_str(&fs::read_to_string(home.config.settings_path()).unwrap()).unwrap();
    assert_eq!(data, original());
}

#[test]
fn install_keeps_existing_settings_mode() {
    let home = home("http://127.0.0.1:1");
    write_settings(&home, &json!({}));
    fs::set_permissions(
        home.config.settings_path(),
        fs::Permissions::from_mode(0o640),
    )
    .unwrap();
    install::install(&home.config, &fake_binary(&home)).unwrap();
    assert_eq!(mode(&home.config.settings_path()), 0o640);
}

#[test]
fn uninstall_keeps_existing_settings_mode() {
    let home = home("http://127.0.0.1:1");
    write_settings(&home, &json!({}));
    fs::set_permissions(
        home.config.settings_path(),
        fs::Permissions::from_mode(0o640),
    )
    .unwrap();
    install::install(&home.config, &fake_binary(&home)).unwrap();
    install::uninstall(&home.config).unwrap();
    assert_eq!(mode(&home.config.settings_path()), 0o640);
}

#[test]
fn new_settings_file_is_mode_0600() {
    let home = home("http://127.0.0.1:1");
    install::install(&home.config, &fake_binary(&home)).unwrap();
    assert_eq!(mode(&home.config.settings_path()), 0o600);
}

#[test]
fn uninstall_without_settings_does_nothing() {
    let home = home("http://127.0.0.1:1");
    assert!(install::uninstall(&home.config).unwrap().is_none());
}
