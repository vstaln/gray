#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

const GRAY: &str = env!("CARGO_BIN_EXE_gray");
const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/plugins/code/gray-code"
);

/// Stands in for `gopls`: finds words, and calls every line with BAD in it an error.
const SERVER: &str = r#"#!/usr/bin/env python3
import json, pathlib, re, sys
from urllib.parse import unquote
open("started", "a").write("x")
texts = {}
def send(**said):
    body = json.dumps({"jsonrpc": "2.0", **said}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
def span(line): return {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}
while True:
    size = 0
    while (row := sys.stdin.buffer.readline().strip()):
        if row.startswith(b"Content-Length"): size = int(row.split(b":")[1])
    if not size: break
    ask = json.loads(sys.stdin.buffer.read(size))
    method, params = ask.get("method"), ask.get("params") or {}
    if method == "initialize":
        send(id=ask["id"], result={"capabilities": {"hoverProvider": True}})
    elif method == "initialized":
        send(id="w", method="window/workDoneProgress/create", params={"token": 1})
        send(method="$/progress", params={"token": 1, "value": {"kind": "begin"}})
        send(method="$/progress", params={"token": 1, "value": {"kind": "end"}})
    elif method in ("textDocument/didOpen", "textDocument/didChange"):
        file = params["textDocument"]
        text = file.get("text") or params["contentChanges"][0]["text"]
        texts[file["uri"]] = text
        wrong = [{"range": span(n), "severity": 1, "message": "this is bad"}
                 for n, line in enumerate(text.split("\n")) if "BAD" in line]
        send(method="textDocument/publishDiagnostics",
             params={"uri": file["uri"], "version": file["version"] - 1, "diagnostics": []})
        send(method="textDocument/publishDiagnostics",
             params={"uri": file["uri"], "version": file["version"], "diagnostics": wrong})
    elif method in ("textDocument/references", "textDocument/definition"):
        at = params["position"]
        line = texts[params["textDocument"]["uri"]].split("\n")[at["line"]]
        rest = line.encode("utf-16-le")[at["character"] * 2:].decode("utf-16-le")
        word, found = re.match(r"\w+", rest)[0], []
        for file in sorted(pathlib.Path().resolve().rglob("*.go")):
            for n, line in enumerate(file.read_text().split("\n")):
                if re.search(rf"\b{word}\b", line) and (method.endswith("references") or "func " + word in line):
                    found.append({"uri": file.as_uri(), "range": span(n)})
        send(id=ask["id"], result=found)
    elif method == "textDocument/hover":
        send(id=ask["id"], result={"contents": {"kind": "markdown", "value": "Adds one."}})
    elif method == "exit":
        break
    elif "id" in ask and method:
        send(id=ask["id"], result=None)
"#;

struct Chat {
    home: tempfile::TempDir,
    plugin: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Chat {
    fn new(server: Option<&str>) -> Self {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(home.path().join("work dir/shop")).unwrap();
        // Only what the test puts there can be found, not what the computer has.
        for tool in ["python3", "git", "env"] {
            let real = Command::new("sh")
                .args(["-c", &format!("command -v {tool}")])
                .output()
                .unwrap();
            let real = String::from_utf8(real.stdout).unwrap();
            std::os::unix::fs::symlink(real.trim(), bin.join(tool)).unwrap();
        }
        if let Some(server) = server {
            fs::write(bin.join("gopls"), server).unwrap();
            fs::set_permissions(bin.join("gopls"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut plugin = Command::new(PLUGIN)
            .env("PATH", &bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (to, from) = (plugin.stdin.take(), plugin.stdout.take().unwrap());
        let chat = Self {
            home,
            plugin,
            to,
            from: BufReader::new(from),
        };
        chat.write("go.mod", "module shop\n");
        chat.write(
            "add.go",
            "package shop\n\nfunc add(n int) int { return n + 1 }\n",
        );
        chat.write(
            "shop/buy.go",
            "package buy\n\nvar badd = 1\nvar x = \"é𝄞\" + add(add(1))\n",
        );
        chat
    }

    fn work(&self) -> PathBuf {
        self.home.path().join("work dir")
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.work().join(path), text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let mut git = Command::new("git");
        assert!(
            git.args(args)
                .current_dir(self.work())
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    /// What the tool says, and whether it calls that an error.
    fn ask(&mut self, tool: &str, args: Value) -> (String, bool) {
        let session = json!({"id": "chat", "cwd": self.work()});
        let params = json!({"name": tool, "args": args, "session": session});
        let ask = json!({"id": 1, "method": "tool/call", "params": params});
        writeln!(self.to.as_ref().unwrap(), "{ask}").unwrap();
        let mut said = String::new();
        self.from.read_line(&mut said).unwrap();
        let said: Value = serde_json::from_str(&said).unwrap();
        let said = &said["result"];
        let text = said["content"].as_str().unwrap().to_string();
        (text, said["is_error"] == true)
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.plugin.wait();
    }
}

#[test]
fn gray_takes_the_plugin() {
    let home = tempfile::tempdir().unwrap();
    let said = Command::new(GRAY)
        .args(["plugin", "install", "--yes", PLUGIN])
        .env("GRAY_HOME", home.path())
        .output()
        .unwrap();
    assert!(said.status.success(), "{said:?}");
}

#[test]
fn finds_uses_and_definitions() {
    let mut chat = Chat::new(Some(SERVER));
    let (said, error) = chat.ask(
        "code_uses",
        json!({"file": "shop/buy.go", "name": "add", "line": 4}),
    );
    assert!(!error, "{said}");
    assert!(
        said.contains("add.go\n  3: func add(n int) int { return n + 1 }"),
        "{said}"
    );
    assert!(said.contains("shop/buy.go\n  4: var x"), "{said}");
    assert!(said.starts_with("2 places in 2 files"), "{said}");

    let (said, _) = chat.ask(
        "code_definition",
        json!({"file": "shop/buy.go", "name": "shop.add"}),
    );
    assert!(said.contains("add.go:3: func add"), "{said}");
    assert!(said.contains("Adds one."), "{said}");

    let (said, error) = chat.ask(
        "code_uses",
        json!({"file": "shop/buy.go", "name": "nothing"}),
    );
    assert!(error && said.contains("is not in shop/buy.go"), "{said}");

    // One server answered all of it.
    assert_eq!(
        fs::read_to_string(chat.work().join("started")).unwrap(),
        "x"
    );
}

#[test]
fn errors_follow_the_files() {
    let mut chat = Chat::new(Some(SERVER));
    chat.git(&["init"]);
    chat.git(&["add", "."]);
    chat.git(&[
        "-c",
        "user.name=a",
        "-c",
        "user.email=a@b.c",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "one",
    ]);
    let (said, _) = chat.ask("code_errors", json!({}));
    assert!(said.contains("no changed file"), "{said}");

    chat.write("shop/new file.go", "package buy\n// BAD\n");
    let (said, _) = chat.ask("code_errors", json!({}));
    assert_eq!(said, "shop/new file.go:2: error: this is bad");

    chat.write("shop/new file.go", "package buy\n");
    let (said, _) = chat.ask("code_errors", json!({}));
    assert_eq!(said, "No errors or warnings in shop/new file.go.");
}

#[test]
fn says_how_to_get_a_missing_server() {
    let ask = json!({"file": "add.go", "name": "add"});
    let (said, error) = Chat::new(None).ask("code_uses", ask.clone());
    assert!(
        error && said.contains("not installed") && said.contains("go install"),
        "{said}"
    );

    let (said, error) = Chat::new(Some("#!/bin/sh\nexit 1\n")).ask("code_uses", ask);
    assert!(
        error && said.contains("does not start") && said.contains("go install"),
        "{said}"
    );
}
