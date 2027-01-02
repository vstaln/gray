#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const GRAY: &str = env!("CARGO_BIN_EXE_gray");
const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/plugins/backup/gray-backup"
);

/// A folder for Gray with a few things in it, and one for the copies.
struct Desk(tempfile::TempDir);

impl Desk {
    fn new() -> Self {
        let desk = Self(tempfile::tempdir().unwrap());
        desk.write("memory/user.md", "likes tea");
        desk.write("sessions/chat.jsonl", "{\"n\":1}\n{\"half");
        desk.write("auth.json", r#"{"openai": "sk-hidden"}"#);
        desk.write("unknown/file", "sk-hidden");
        let config = json!({"provider": "openai", "api_key": "sk-hidden"});
        desk.write("config.json", &config.to_string());
        let copies = desk.copies();
        assert!(
            desk.run(&["folder", copies.to_str().unwrap()])
                .status
                .success()
        );
        desk
    }

    fn gray(&self) -> PathBuf {
        self.0.path().join("gray")
    }

    fn copies(&self) -> PathBuf {
        self.0.path().join("copies")
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.gray().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.gray().join(path)).unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut run = Command::new(PLUGIN);
        run.args(args).env("GRAY_HOME", self.gray());
        run.env("HOME", self.0.path()).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let said = self.run(args);
        assert!(said.status.success(), "{args:?}: {said:?}");
        String::from_utf8(said.stdout).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let all = fs::read_dir(self.copies().join("copies")).unwrap();
        let mut names: Vec<String> = all
            .map(|f| {
                f.unwrap()
                    .path()
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .into()
            })
            .collect();
        names.sort();
        names
    }
}

fn manifest(desk: &Desk, name: &str) -> (PathBuf, Value) {
    let file = desk.copies().join("copies").join(format!("{name}.json"));
    let said = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    (file, said)
}

#[test]
fn a_copy_brings_back_what_was_changed_and_keeps_the_change() {
    let desk = Desk::new();
    assert!(desk.ok(&["now"]).contains("Copied 3 files"));
    assert!(desk.ok(&["now"]).contains("Nothing changed"));
    let first = desk.names().remove(0);

    desk.write("memory/user.md", "likes coffee");
    desk.write("memory/new.md", "stays");
    let config = json!({"provider": "other", "api_key": "sk-new"});
    desk.write("config.json", &config.to_string());
    let said = desk.ok(&["restore", &first]);
    assert!(said.contains("Brought back"), "{said}");
    assert_eq!(desk.read("memory/user.md"), "likes tea");
    assert_eq!(desk.read("memory/new.md"), "stays");
    let config: Value = serde_json::from_str(&desk.read("config.json")).unwrap();
    assert_eq!(config, json!({"provider": "openai", "api_key": "sk-new"}));

    let names = desk.names();
    assert_eq!(names.len(), 2, "what was there is copied first");
    assert!(said.contains(&names[1]), "{said}");
    desk.ok(&["restore", &names[1], "memory/user.md"]);
    assert_eq!(desk.read("memory/user.md"), "likes coffee");
}

#[test]
fn bringing_back_twice_keeps_what_was_brought_back() {
    let desk = Desk::new();
    let chat = "sessions/chat.jsonl";
    desk.ok(&["now"]);
    for wanted in [&["restore", "latest", chat][..], &["restore", "latest"]] {
        desk.write(chat, "");
        desk.write("memory/user.md", "");
        desk.ok(wanted);
        for _ in 0..2 {
            let said = desk.ok(wanted);
            assert!(said.contains("Nothing was different"), "{said}");
            assert_eq!(desk.read(chat), "{\"n\":1}\n");
        }
    }
    assert_eq!(desk.read("memory/user.md"), "likes tea");

    // The damage is already in the newest copy, so an older one is brought back.
    let good = desk.names().remove(0);
    desk.write(chat, "");
    desk.write("memory/user.md", "likes coffee");
    desk.ok(&["now"]);
    desk.ok(&["restore", &good, chat]);
    desk.ok(&["restore", "latest"]);
    assert_eq!(desk.read(chat), "{\"n\":1}\n");
    assert_eq!(desk.read("memory/user.md"), "likes coffee");
}

#[test]
fn keys_and_unknown_folders_stay_out() {
    let desk = Desk::new();
    desk.ok(&["now"]);
    let (_, said) = manifest(&desk, &desk.names()[0]);
    let files: Vec<&String> = said["files"].as_object().unwrap().keys().collect();
    assert_eq!(
        files,
        ["config.json", "memory/user.md", "sessions/chat.jsonl"]
    );

    let home = tempfile::tempdir().unwrap();
    let mut fresh = Command::new(PLUGIN);
    fresh.env("GRAY_HOME", home.path()).env("HOME", home.path());
    let folder = desk.copies();
    assert!(
        fresh
            .args(["folder", folder.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let mut bring = Command::new(PLUGIN);
    bring.env("GRAY_HOME", home.path()).env("HOME", home.path());
    assert!(
        bring
            .args(["restore", "latest"])
            .status()
            .unwrap()
            .success()
    );
    let read = |path: &str| fs::read_to_string(home.path().join(path)).unwrap();
    assert_eq!(
        read("sessions/chat.jsonl"),
        "{\"n\":1}\n",
        "only whole lines"
    );
    assert!(!read("config.json").contains("sk-hidden"));
}

#[test]
fn a_damaged_or_forged_copy_changes_nothing() {
    let desk = Desk::new();
    desk.ok(&["now"]);
    let name = desk.names().remove(0);
    let (file, mut said) = manifest(&desk, &name);
    let row = said["files"]["memory/user.md"].clone();

    let whole = said.clone();
    said["files"] = json!({"memory/../../outside": row, "/etc/outside": row, "auth.json": row});
    fs::write(&file, said.to_string()).unwrap();
    assert!(!desk.run(&["restore", &name]).status.success());
    assert!(!desk.0.path().join("outside").exists());
    assert!(desk.read("auth.json").contains("sk-hidden"));

    fs::write(&file, whole.to_string()).unwrap();
    let sha = row["sha"].as_str().unwrap();
    let blob = desk.copies().join("files").join(&sha[..2]);
    fs::write(blob.join(format!("{sha}.gz")), "broken").unwrap();
    desk.write("memory/user.md", "newer");
    desk.write("sessions/chat.jsonl", "{\"n\":2}\n");
    assert!(!desk.run(&["restore", &name]).status.success());
    assert_eq!(desk.read("memory/user.md"), "newer");
    assert_eq!(desk.read("sessions/chat.jsonl"), "{\"n\":2}\n");
}

#[test]
fn the_backup_plugin_installs_with_its_command() {
    let home = tempfile::tempdir().unwrap();
    let gray = |args: &[&str], home: &Path| {
        let mut run = Command::new(GRAY);
        let said = run.args(args).env("GRAY_HOME", home).env("HOME", home);
        let said = said.output().unwrap();
        assert!(said.status.success(), "{args:?}: {said:?}");
        String::from_utf8(said.stdout).unwrap()
    };
    gray(&["plugin", "install", "--yes", PLUGIN], home.path());
    let manifest: Value =
        serde_json::from_str(&gray(&["backup", "manifest"], home.path())).unwrap();
    assert_eq!(manifest["pages"][0]["place"], "settings");
    assert_eq!(manifest["capabilities"], json!([]));
    let list = gray(&["backup", "list"], home.path());
    assert!(list.contains("There is no copy yet."), "{list}");
}
