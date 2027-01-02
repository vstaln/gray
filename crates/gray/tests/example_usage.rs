#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const GRAY: &str = env!("CARGO_BIN_EXE_gray");
const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/plugins/usage/gray-usage"
);
/// Answers the one request the plugin makes, and counts how often it is asked.
const ANSWERS: &str = r#"#!/bin/sh
echo asked >> "$GRAY_HOME/asked"
echo '{"type":"result","id":1,"ok":true,"context_used":230000,"context_window":256000,"items":[]}'
"#;

fn page(home: &Path, session: Option<&str>) -> Value {
    let path = format!("{}:{}", home.display(), std::env::var("PATH").unwrap());
    let mut ask = Command::new(PLUGIN);
    ask.arg("page").env("GRAY_HOME", home).env("PATH", path);
    match session {
        Some(id) => ask.env("GRAY_SESSION_ID", id),
        None => ask.env_remove("GRAY_SESSION_ID"),
    };
    let said = ask.output().unwrap();
    assert!(said.status.success(), "{said:?}");
    serde_json::from_slice(&said.stdout).unwrap()
}

#[test]
fn the_usage_tab_shows_limits_and_context() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let nothing = page(home, None);
    assert_eq!(nothing["version"], 1);
    assert_eq!(nothing["sections"][0]["title"], "Plan limits");
    assert!(nothing["sections"][0]["empty"].is_string());

    let now = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap()
        .as_secs();
    let window = |id: &str, label: &str, used: f64, resets: u64| {
        json!({"provider": "anthropic", "account": null, "window": id, "label": label,
               "last_seen_pct": used, "resets_at": resets, "seen_at": now})
    };
    let windows = json!({"version": 1, "windows": [
        window("five_hour", "5 hours", 42., now + 7230),
        window("seven_day", "Week", 94., now + 3 * 86_400 + 30),
        window("old", "Opus", 97., now - 60),
    ]});
    fs::write(home.join("usage-cache.json"), windows.to_string()).unwrap();
    fs::create_dir(home.join("sessions")).unwrap();
    fs::write(home.join("sessions/chat.jsonl"), "{}\n").unwrap();
    fs::write(home.join("gray"), ANSWERS).unwrap();
    fs::set_permissions(home.join("gray"), fs::Permissions::from_mode(0o755)).unwrap();

    let said = page(home, Some("chat"));
    let plan = &said["sections"][0];
    assert_eq!(plan["title"], "Claude");
    assert_eq!(plan["logo"], "anthropic");
    assert_eq!(plan["rows"][0]["amount"], "58% left");
    assert_eq!(plan["rows"][0]["detail"], "resets in 2h 0m");
    assert_eq!(plan["rows"][0]["meter"], json!([58.0, 100]));
    assert!(plan["rows"][0]["tone"].is_null());
    assert_eq!(plan["rows"][1]["amount"], "6% left");
    assert_eq!(plan["rows"][1]["detail"], "resets in 3d 0h");
    assert_eq!(plan["rows"][1]["tone"], "warn");
    assert_eq!(
        plan["rows"][2]["amount"], "100% left",
        "a window that reset"
    );

    let chat = &said["sections"][1]["rows"][0];
    assert_eq!(chat["amount"], "10% left");
    assert_eq!(chat["detail"], "230k used");
    page(home, Some("chat"));
    let asked = fs::read_to_string(home.join("asked")).unwrap();
    assert_eq!(asked.lines().count(), 1, "a chat that did not grow");
}

#[test]
fn the_usage_plugin_installs_as_a_side_panel_tab() {
    let home = tempfile::tempdir().unwrap();
    let gray = |args: &[&str]| {
        let mut run = Command::new(GRAY);
        let said = run.args(args).env("GRAY_HOME", home.path()).output();
        let said = said.unwrap();
        assert!(said.status.success(), "{args:?}: {said:?}");
        String::from_utf8(said.stdout).unwrap()
    };
    gray(&["plugin", "install", "--yes", PLUGIN]);
    let manifest: Value = serde_json::from_str(&gray(&["usage", "manifest"])).unwrap();
    assert_eq!(manifest["pages"][0]["place"], "pane");
    assert_eq!(manifest["capabilities"], json!([]));
}
