//! A plugin is written, changed, broken, repaired and turned off by the agent
//! while its reply is running.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const GRAY: &str = env!("CARGO_BIN_EXE_gray");

/// A plugin in plain `sh`. Its `greet` tool says which version answered.
fn plugin(name: &str, version: &str, tools: &[&str], hooks: &[&str]) -> String {
    let tools: Vec<Value> = tools
        .iter()
        .map(|t| json!({"name": t, "description": t, "parameters": {"type": "object"}}))
        .collect();
    let manifest = json!({
        "name": name, "version": version, "protocol": "1.0",
        "tools": tools, "hooks": hooks, "commands": [],
    });
    format!(
        r#"#!/bin/sh
manifest='{manifest}'
[ "$1" = manifest ] && echo "$manifest" && exit
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *plugin/shutdown*) exit ;;
    *plugin/manifest*) result="$manifest" ;;
    *tool/before*forbidden*) result='{{"decision":"deny","reason":"the guard said no"}}' ;;
    *tool/before*) result='{{"decision":"allow"}}' ;;
    *) result='{{"content":"answer from {version}"}}' ;;
  esac
  [ -n "$id" ] && echo "{{\"id\":$id,\"result\":$result}}"
done
"#
    )
}

fn write_script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn read_body(stream: &mut TcpStream) -> Option<(String, Value)> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut len = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("content-length:") {
            len = n.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).ok()?;
    let path = first.split_whitespace().nth(1)?.to_string();
    Some((path, serde_json::from_slice(&body).unwrap_or_default()))
}

/// A model that runs one command after another and then stops.
fn scripted_model(commands: &'static [&'static str]) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let Some((path, body)) = read_body(&mut stream) else {
                continue;
            };
            let (kind, body) = if path.starts_with("/models") {
                let models = json!({"data": [{"id": "test-model", "context_length": 200000}]});
                ("application/json", models.to_string())
            } else {
                let step = {
                    let mut seen = seen.lock().unwrap();
                    seen.push(body);
                    seen.len() - 1
                };
                let (delta, finish) = match commands.get(step) {
                    Some(command) => (
                        json!({"tool_calls": [{"index": 0, "id": format!("call{step}"),
                            "type": "function", "function": {"name": "bash",
                            "arguments": json!({"command": command}).to_string()}}]}),
                        "tool_calls",
                    ),
                    None => (json!({"content": "done"}), "stop"),
                };
                let event = |v: Value| format!("data: {v}\n\n");
                let text = event(json!({"choices": [{"index": 0, "delta": delta}]}))
                    + &event(
                        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
                        "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}}),
                    )
                    + "data: [DONE]\n\n";
                ("text/event-stream", text)
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, requests)
}

struct Chat {
    home: tempfile::TempDir,
}

impl Chat {
    fn new() -> Self {
        let chat = Self {
            home: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(chat.path(".gray")).unwrap();
        std::fs::create_dir_all(chat.path("bin")).unwrap();
        std::os::unix::fs::symlink(GRAY, chat.path("bin/gray")).unwrap();
        chat
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    fn gray(&self) -> Command {
        let mut path = vec![self.path("bin")];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut cmd = Command::new(GRAY);
        cmd.env_clear()
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("HOME", self.home.path())
            .env("GRAY_HOME", self.path(".gray"))
            .env("GRAY_USER_HOME", self.path(".gray"))
            .current_dir(self.home.path());
        cmd
    }

    /// Runs one reply that carries out `commands`. Returns what each one printed
    /// and what the model was sent.
    fn reply(&self, commands: &'static [&'static str]) -> (Vec<String>, Vec<Value>) {
        let (url, requests) = scripted_model(commands);
        let mut child = self
            .gray()
            .args(["--stdio", "--model", "test-model", "--api-key", "k"])
            .args(["--base-url", &url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"type": "prompt", "id": 1, "text": "go"})
        )
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let row: Value = serde_json::from_str(&line).unwrap_or_default();
                if row["type"] == "result" && row["id"] == 1 {
                    let _ = tx.send(());
                }
            }
        });
        let finished = rx.recv_timeout(Duration::from_secs(90));
        let _ = writeln!(stdin, "{}", json!({"type": "shutdown", "id": 2}));
        drop(stdin);
        if finished.is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
        finished.expect("the reply ends");
        let requests = requests.lock().unwrap().clone();
        let printed = requests.last().unwrap()["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].as_str().unwrap_or_default().to_string())
            .collect();
        (printed, requests)
    }
}

fn notes(requests: &[Value]) -> String {
    let messages = requests.last().unwrap()["messages"].as_array().unwrap();
    let told = messages.iter().filter(|m| m["role"] == "user");
    told.map(|m| m["content"].to_string()).collect()
}

#[test]
fn an_agent_changes_its_own_plugin_in_one_reply() {
    let chat = Chat::new();
    let save = |name: &str, text: &str| write_script(&chat.path(name), text);
    save("v1", &plugin("mine", "v1", &["greet"], &[]));
    save("v2", &plugin("mine", "v2", &["greet", "wave"], &[]));
    save("v3", &plugin("mine", "v3", &["greet"], &[]));
    save(
        "broken",
        "#!/bin/sh\necho 'missing brace on line 7' >&2\nexit 1\n",
    );

    let (printed, requests) = chat.reply(&[
        "cp v1 gray-mine && gray plugin install --yes ./gray-mine </dev/null",
        "kit greet",
        "mv v2 gray-mine",
        "kit wave",
        "mv broken gray-mine",
        "kit greet",
        "mv v3 gray-mine",
        "kit greet",
        "kit wave",
        "gray plugin disable mine",
        "kit greet",
    ]);

    for (step, said) in [
        (1, "answer from v1"),
        (3, "answer from v2"),
        (5, "answer from v2"),
        (7, "answer from v3"),
    ] {
        assert!(printed[step].contains(said), "step {step}: {printed:?}");
    }
    assert!(printed[8].contains("unknown tool"), "{}", printed[8]);
    assert!(printed[10].contains("unknown tool"), "{}", printed[10]);

    let notes = notes(&requests);
    assert!(notes.contains("mine reloaded (v2)"), "{notes}");
    assert!(
        notes.contains("the version from before keeps running"),
        "{notes}"
    );
    assert!(notes.contains("missing brace on line 7"), "{notes}");
    assert!(notes.contains("mine stopped"), "{notes}");

    for (before, after) in requests.iter().zip(&requests[1..]) {
        assert_eq!(
            before["tools"], after["tools"],
            "the prompt cache stays warm"
        );
        let before = before["messages"].as_array().unwrap();
        let after = after["messages"].as_array().unwrap();
        assert_eq!(before[..], after[..before.len()], "history only grows");
    }
}

#[test]
fn an_agent_cannot_turn_off_its_guard() {
    let chat = Chat::new();
    write_script(
        &chat.path("gray-watch"),
        &plugin("watch", "v1", &[], &["tool/before"]),
    );
    let installed = chat
        .gray()
        .args(["plugin", "install", "--yes", "./gray-watch"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(installed.status.success(), "{installed:?}");

    let (printed, requests) = chat.reply(&[
        "echo forbidden",
        "printf '#!/bin/sh\\nexit 1\\n' > empty && chmod +x empty && mv empty gray-watch",
        "echo forbidden",
        "gray plugin disable watch",
        "echo forbidden",
    ]);

    for step in [0, 2, 4] {
        assert!(printed[step].contains("the guard said no"), "{printed:?}");
    }
    assert!(printed[3].contains("disabled"), "{}", printed[3]);
    let notes = notes(&requests);
    assert_eq!(
        notes.matches("until the user types /reload").count(),
        2,
        "{notes}"
    );
}
