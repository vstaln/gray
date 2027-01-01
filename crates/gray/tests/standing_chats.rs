use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

const OLD: u64 = 1_577_836_800_000;

fn gray(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gray"))
        .args(args)
        .current_dir(home)
        .env("GRAY_HOME", home)
        .env("GRAY_BASE_URL", "http://127.0.0.1:9")
        .env("GRAY_API_KEY", "none")
        .env("GRAY_NO_UPDATE_CHECK", "1")
        .env_remove("GRAY_USER_HOME")
        .env_remove("GRAY_SESSION_ID")
        .output()
        .expect("gray runs")
}

fn ok(home: &Path, args: &[&str]) -> String {
    let out = gray(home, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn old_chat(home: &Path, id: &str) {
    let dir = home.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let head = json!({"version": 1, "id": id, "timestamp": OLD, "cwd": home, "model": "mock"});
    let said = json!({"entry_id": 0, "parent_id": null, "timestamp": OLD,
        "message": {"role": "user", "content": [{"type": "text", "text": format!("hello from {id}")}]}});
    std::fs::write(dir.join(format!("{id}.jsonl")), format!("{head}\n{said}\n")).unwrap();
}

fn record(home: &Path, id: &str) -> Value {
    let path = home.join("sessions").join(format!("{id}.standing"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn kept(home: &Path, id: &str) -> bool {
    home.join("sessions").join(format!("{id}.jsonl")).exists()
}

#[test]
fn a_standing_chat_has_its_name_and_changes_one_thing_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    old_chat(home, "scout");
    ok(
        home,
        &[
            "sessions",
            "keep",
            "scout",
            "--name",
            "Build scout",
            "--by",
            "mybots",
            "--model",
            "small",
            "--effort",
            "low",
        ],
    );
    assert!(ok(home, &["sessions", "list", "--all"]).contains("Build scout"));

    let path = home.join("sessions/scout.standing");
    let mut theirs = record(home, "scout");
    theirs["note"] = json!("mine");
    std::fs::write(&path, theirs.to_string()).unwrap();
    ok(
        home,
        &[
            "sessions", "keep", "scout", "--paused", "true", "--effort", "",
        ],
    );
    assert_eq!(
        record(home, "scout"),
        json!({"by": "mybots", "model": "small", "paused": true, "note": "mine"})
    );
    assert!(ok(home, &["sessions", "list", "--all"]).contains("Build scout"));

    ok(home, &["sessions", "release", "scout"]);
    assert!(!path.exists() && kept(home, "scout"));
    assert!(
        !gray(home, &["sessions", "release", "scout"])
            .status
            .success()
    );
}

#[test]
fn pruning_leaves_standing_chats_and_general() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for id in ["scout", "general", "broken", "plain"] {
        old_chat(home, id);
    }
    ok(home, &["sessions", "keep", "scout"]);
    std::fs::write(home.join("sessions/broken.standing"), "{").unwrap();
    std::fs::write(home.join("main-chat.json"), r#"{"session":"general"}"#).unwrap();
    ok(home, &["sessions", "prune"]);
    assert!(kept(home, "scout") && kept(home, "general") && kept(home, "broken"));
    assert!(!kept(home, "plain"));

    ok(home, &["sessions", "release", "scout"]);
    ok(home, &["sessions", "prune"]);
    assert!(!kept(home, "scout"));
}

#[test]
fn only_a_saved_session_can_be_kept() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    std::fs::create_dir_all(home.join("sessions")).unwrap();
    for id in ["nobody", "../escape"] {
        assert!(!gray(home, &["sessions", "keep", id]).status.success());
    }
    assert_eq!(std::fs::read_dir(home.join("sessions")).unwrap().count(), 0);
}

#[test]
fn a_new_standing_chat_starts_empty_and_is_listed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let said = ok(
        home,
        &["sessions", "keep", "--new", "--name", "Build scout"],
    );
    let said: Value = serde_json::from_str(&said).unwrap();
    let id = said["session"].as_str().unwrap();
    assert!(kept(home, id));
    assert_eq!(record(home, id), json!({}));
    let listed = ok(home, &["sessions", "list"]);
    assert!(
        listed.contains(id) && listed.contains("Build scout"),
        "{listed}"
    );
    for wrong in [&["--new"][..], &["--new", "--name", "x", id], &[]] {
        let args = [&["sessions", "keep"], wrong].concat();
        assert!(!gray(home, &args).status.success(), "{args:?}");
    }
}
