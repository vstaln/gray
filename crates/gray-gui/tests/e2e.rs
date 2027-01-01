use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

struct Gui {
    root: PathBuf,
    display: String,
    xvfb: Child,
    app: Child,
}

impl Gui {
    fn start(name: &str, display: u32, gray: &Path, config: &str, env: &[(&str, String)]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("gray-e2e")
            .join(name);
        let _ = fs::remove_dir_all(&root);
        for dir in ["project", "home", "gray", "xdg"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("gray/config.json"), config).unwrap();
        let ready = Command::new("sh")
            .args(["-c", "git init -q -b main && echo demo > README.md && git add -A && git -c user.email=e2e@gray -c user.name=e2e commit -qm init"])
            .current_dir(root.join("project"))
            .status()
            .unwrap();
        assert!(ready.success());
        let display = format!(":{}", 300 + std::process::id() % 1000 * 2 + display);
        let xvfb = Command::new("Xvfb")
            .args([&display, "-screen", "0", "1440x900x24", "-nolisten", "tcp"])
            .stderr(Stdio::null())
            .spawn()
            .expect("start Xvfb");
        sleep(Duration::from_secs(2));
        let log = fs::File::create(root.join("app.log")).unwrap();
        let app = Command::new(env!("CARGO_BIN_EXE_gray-gui"))
            .arg(root.join("project"))
            .env("DISPLAY", &display)
            .env("VK_ICD_FILENAMES", "/nonexistent.json")
            .env("XDG_RUNTIME_DIR", root.join("xdg"))
            .env("GRAY_HOME", root.join("gray"))
            .env("GRAY_GUI_HOME", root.join("home"))
            .env("GRAY_GUI_STATE", root.join("state.json"))
            .env("GRAY_GUI_GRAY_BIN", gray)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("start gray-gui");
        let gui = Self {
            root,
            display,
            xvfb,
            app,
        };
        gui.wait("the window", |s| s["commands"].is_array());
        let found = gui.xdo(&["search", "--onlyvisible", "--class", "gray-gui"]);
        gui.xdo(&["windowfocus", found.lines().next().expect("a window")]);
        sleep(Duration::from_millis(500));
        gui
    }

    fn wait(&self, what: &str, mut done: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let state: Value = fs::read(self.root.join("state.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            if done(&state) {
                return state;
            }
            if Instant::now() > deadline {
                self.shot("failure");
                panic!("timed out waiting for {what}\nstate: {state:#}");
            }
            sleep(Duration::from_millis(50));
        }
    }

    fn xdo(&self, args: &[&str]) -> String {
        let out = Command::new("xdotool")
            .args(args)
            .env("DISPLAY", &self.display)
            .output()
            .expect("run xdotool");
        sleep(Duration::from_millis(250));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn key(&self, key: &str) {
        self.xdo(&["key", key]);
    }

    fn type_text(&self, text: &str) {
        self.xdo(&["type", "--delay", "15", text]);
    }

    fn send(&self, text: &str) {
        self.type_text(text);
        self.wait("the draft", |s| s["draft"] == text);
        self.key("Return");
    }

    fn shot(&self, label: &str) {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-e2e-screenshots");
        let _ = fs::create_dir_all(&dir);
        let name = self.root.file_name().unwrap().to_string_lossy();
        let _ = Command::new("import")
            .args(["-window", "root"])
            .arg(dir.join(format!("{name}-{label}.png")))
            .env("DISPLAY", &self.display)
            .status();
    }
}

impl Drop for Gui {
    fn drop(&mut self) {
        for child in [&mut self.app, &mut self.xvfb] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

const TALKER: &str = r#"#!/usr/bin/env python3
import json, sys, time
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": sid, **row}), flush=True)
sid = None
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=[])
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "prompt":
        sid = "stub-session"
        out("turn_start", prompt=r["text"])
        for n in range(120):
            out("text", delta=f"line {n}\n\n"); time.sleep(0.05)
        out("turn_end", ok=True); done()
    elif kind == "shutdown": break
"#;

#[test]
fn a_reply_glides_up_and_settles_at_its_end() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-talker");
    fs::write(&stub, TALKER).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("talker", 7, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.send("talk");
    gui.wait("the reply to run behind its end", |s| {
        let behind = s["behind"].as_f64().unwrap_or_default();
        s["running"] == true && s["following"] == true && behind > 1. && behind < 300.
    });
    gui.wait("the reply to end", |s| {
        s["running"] == false && row(s, "text", "line 119")
    });
    gui.wait("the end in view", |s| {
        gui.key("a");
        s["following"] == true && s["behind"].as_f64().is_some_and(|behind| behind.abs() < 1.)
    });
}

fn row(state: &Value, kind: &str, text: &str) -> bool {
    state["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|r| r[kind].as_str().is_some_and(|t| t.contains(text)))
}

const STEPS: &str = r#"#!/usr/bin/env python3
import json, sys, time
sid = None
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": sid, **row}), flush=True)
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
def step(n, file, lasts):
    call = {"id": f"t{n}", "name": "bash", "args": {"command": f"cat {file}"}}
    for _ in range(round(lasts / 0.1)): out("tool_call", **call); time.sleep(0.1)
    out("tool_result", output="", **call)
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=[])
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "prompt":
        sid = "steps-session"
        out("turn_start", prompt=r["text"])
        time.sleep(0.5)
        for n, file in enumerate(["one", "two", "three", "four", "five"]): step(n, file, 0.1)
        step(9, "last", 2.5)
        out("text", delta="done"); out("turn_end", ok=True); out("result", id=r["id"], ok=True)
    elif kind == "shutdown": break
"#;

#[test]
fn a_step_label_stays_up_for_a_second() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-steps");
    fs::write(&stub, STEPS).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("steps", 2, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.send("read them all");
    let mut seen: Vec<(String, Instant)> = Vec::new();
    gui.wait("the answer", |s| {
        let rows = s["rows"].as_array().into_iter().flatten();
        let head = rows
            .filter_map(|r| r["head"].as_str())
            .next()
            .unwrap_or_default();
        if head.starts_with("Reading") && seen.last().is_none_or(|(last, _)| last != head) {
            seen.push((head.into(), Instant::now()));
        }
        row(s, "text", "done")
    });
    let names: Vec<&str> = seen.iter().map(|(head, _)| head.as_str()).collect();
    assert!(
        matches!(names[..], [_, "Reading last"]),
        "one quick step shows, and the ones after it are skipped: {names:?}"
    );
    let held = seen[1].1 - seen[0].1;
    assert!(held >= Duration::from_millis(850), "held for {held:?}");
}

struct MockLlm {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

fn mock_llm() -> MockLlm {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0usize;
            let mut first = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if first.is_empty() {
                    first = line.clone();
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let mut stream = stream;
            if !first.starts_with("POST") || !first.contains("/chat/completions") {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                );
                continue;
            }
            let body = String::from_utf8_lossy(&body).to_string();
            let n = if body.contains("\"tools\"") {
                let mut l = log.lock().unwrap();
                l.push(body.clone());
                l.len().to_string()
            } else {
                "side".to_string()
            };
            let mut resp = String::from(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
            );
            if n != "side" && !body.contains("\"role\":\"tool\"") {
                let call = serde_json::json!({"id": "c1", "object": "chat.completion.chunk", "model": "mock",
                    "choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {"tool_calls": [{
                        "index": 0, "id": "t1", "type": "function",
                        "function": {"name": "bash", "arguments": "{\"command\":\"echo made > made.txt; echo tool-output\"}"}}]}}]});
                resp.push_str(&format!("data: {call}\n\ndata: [DONE]\n\n"));
                let _ = stream.write_all(resp.as_bytes());
                continue;
            }
            for w in ["Hello ", "from ", "mock ", &format!("turn {n}")] {
                let chunk = serde_json::json!({"id": "c1", "object": "chat.completion.chunk", "model": "mock",
                    "choices": [{"index": 0, "delta": {"content": w}, "finish_reason": null}]});
                resp.push_str(&format!("data: {chunk}\n\n"));
            }
            let done = serde_json::json!({"id": "c1", "object": "chat.completion.chunk", "model": "mock",
                "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 5, "completion_tokens": 4, "total_tokens": 9}});
            resp.push_str(&format!("data: {done}\n\ndata: [DONE]\n\n"));
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    MockLlm { url, requests }
}

const CHATS: &str = r#"#!/usr/bin/env python3
import json, sys, time
now = int(time.time() * 1000)
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": None, **row}), flush=True)
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
chats = [{"id": f"chat-{n}", "cwd": "/tmp", "title": name, "model": "stub", "last_message_at": now - n * 1000, "last_end": "done"}
         for n, name in enumerate(["First", "Second", "Third", "Fourth"])]
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=chats)
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "shutdown": break
"#;

#[test]
fn chats_take_one_line_and_archive_in_one_click() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-chats");
    fs::write(&stub, CHATS).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("chats", 3, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.wait("the chats", |s| s["sessions"][3] == "Fourth");
    sleep(Duration::from_millis(500));
    let found = gui.xdo(&["search", "--onlyvisible", "--class", "gray-gui"]);
    let window = found.lines().next().expect("a window").to_string();
    // The third row, one line each, where its archive button shows on hover.
    let third = ["mousemove", "--window", &window, "184", "310"];
    gui.xdo(&third);
    sleep(Duration::from_millis(500));
    gui.shot("hover");
    gui.xdo(&["click", "1"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let saved = fs::read(gui.root.join("home/window.json")).unwrap_or_default();
        let saved: Value = serde_json::from_slice(&saved).unwrap_or_default();
        if saved["archived"][0].is_string() {
            assert_eq!(saved["archived"], serde_json::json!(["chat-2"]));
            break;
        }
        assert!(Instant::now() < deadline, "nothing was archived: {saved:#}");
        sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_session_streams_runs_tools_and_resumes_in_a_real_gray() {
    let gray = std::env::var_os("GRAY_GUI_E2E_GRAY_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/gray"));
    assert!(gray.exists(), "build gray first: {}", gray.display());
    let llm = mock_llm();
    let gui = Gui::start(
        "real",
        0,
        &gray,
        "{}",
        &[
            ("GRAY_BASE_URL", llm.url.clone()),
            ("GRAY_API_KEY", "e2e-key".into()),
            ("GRAY_MODEL", "mock".into()),
        ],
    );
    gui.send("USE A TOOL please");
    let done = gui.wait("the first answer", |s| {
        s["running"] == false && row(s, "text", "Hello from mock turn 2")
    });
    gui.shot("answer");
    assert!(gui.root.join("project/made.txt").exists());
    assert!(row(&done, "head", "Worked for"));
    let session = done["session"].clone();
    assert!(session.is_string());
    gui.wait("the session in the sidebar", |s| {
        s["sessions"][0] == "USE A TOOL please"
    });
    gui.key("ctrl+n");
    gui.wait("an empty session", |s| s["session"].is_null());
    gui.key("ctrl+k");
    gui.type_text("use a tool");
    gui.wait("the session in the palette", |s| {
        s["picker"]["items"][0] == "USE A TOOL please"
    });
    gui.key("Return");
    gui.wait("the saved transcript", |s| {
        s["session"] == session && row(s, "text", "Hello from mock turn 2")
    });
    gui.key("slash");
    gui.type_text("models");
    gui.key("Return");
    gui.wait("the models with an empty composer", |s| {
        s["picker"]["kind"] == "Models" && s["draft"] == ""
    });
    gui.key("Escape");
    gui.send("second question");
    gui.wait("the second answer", |s| {
        s["running"] == false && s["session"] == session && row(s, "text", "Hello from mock turn 3")
    });
    let last = llm.requests.lock().unwrap().last().cloned().unwrap();
    assert!(last.contains("USE A TOOL please") && last.contains("tool-output"));
}

const STATUS: &str = r#"#!/usr/bin/env python3
import json, sys, time
now = int(time.time() * 1000)
sid = sys.argv[sys.argv.index("--session") + 1] if "--session" in sys.argv else None
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": sid, **row}), flush=True)
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
chats = [{"id": f"chat-{n}", "cwd": "/tmp", "title": name, "model": "stub", "last_message_at": now - n * 1000, "last_end": "done"}
         for n, name in enumerate(["First", "Second", "Third", "Fourth"])]
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=chats)
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[], model="stub", provider_id="stub")
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "prompt":
        out("turn_start", prompt=r["text"])
        if r["text"] == "ask me":
            out("ask", ask_id=7, questions=[{"id": "a", "header": "", "question": "Go on?", "options": [{"label": "Yes", "description": ""}]}])
            continue
        time.sleep(4); out("text", delta="done"); out("turn_end", ok=True); out("result", id=r["id"], ok=True)
    elif kind == "shutdown": break
"#;

#[test]
fn chats_that_need_you_stand_first() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-status");
    fs::write(&stub, STATUS).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("status", 4, &stub, r#"{"lasting_chats": false}"#, &[]);
    let listed =
        |names: [&'static str; 4]| move |s: &Value| s["listed"] == serde_json::json!(names);
    gui.wait(
        "the chats by date",
        listed(["First", "Second", "Third", "Fourth"]),
    );
    let prompt = |chat: &str, text: &str| {
        gui.key("ctrl+k");
        gui.type_text(chat);
        gui.wait("the chat in the palette", |s| {
            s["picker"]["items"][0] == chat
        });
        gui.key("Return");
        gui.wait("the chat", |s| s["title"] == chat && s["loading"] == false);
        gui.send(text);
    };
    prompt("Fourth", "work");
    gui.wait(
        "the working chat on top",
        listed(["Fourth", "First", "Second", "Third"]),
    );
    prompt("Third", "ask me");
    gui.wait("the question above the working chat", |s| {
        listed(["Third", "Fourth", "First", "Second"])(s) && s["running"] == true
    });
    gui.key("ctrl+n");
    gui.wait("the finished chat above the rest", |s| {
        s["unread"][0] == "chat-3" && listed(["Third", "Fourth", "First", "Second"])(s)
    });
    sleep(Duration::from_millis(500));
    gui.shot("list");
}

const STUB: &str = r#"#!/usr/bin/env python3
import json, os, sys
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": sid, **row}), flush=True)
sid = None
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=[])
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "prompt":
        sid = "stub-session"
        if r["text"].startswith("die early"):
            print("the stub fell over", file=sys.stderr, flush=True); os._exit(3)
        out("turn_start", prompt=r["text"])
        out("ask", ask_id=7, questions=[
            {"id": "a", "header": "", "question": "Delete it?", "detail": "rm -rf build", "no_other": True, "options": [{"label": "Yes", "description": ""}, {"label": "No", "description": ""}]},
            {"id": "b", "header": "", "question": "Which?", "multi": True, "options": [{"label": "One", "description": ""}, {"label": "Two", "description": ""}, {"label": "Three", "description": ""}]},
            {"id": "c", "header": "", "question": "Name it", "options": []}]); prompt = r["id"]
    elif kind == "approve":
        done(); out("text", delta="answers " + json.dumps(r["answers"], sort_keys=True)); out("turn_end", ok=True); out("result", id=prompt, ok=True)
    elif kind == "shutdown": break
"#;

const PICTURE: &str = r#"#!/usr/bin/env python3
import json, os, struct, sys, time, zlib
sid = None
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": sid, **row}), flush=True)
def chunk(kind, data): return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
png = os.path.abspath(__file__) + ".png"
with open(png, "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 300, 200, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + b"\xc0\x39\x2b" * 300) * 200)) + chunk(b"IEND", b""))
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
def step(n, command, lasts, **more):
    call = {"id": f"t{n}", "name": "bash", "args": {"command": command}}
    out("tool_call", **call); time.sleep(lasts); out("tool_result", output="", **call, **more)
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=[])
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=[])
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "prompt":
        sid = "picture-session"
        out("turn_start", prompt=r["text"])
        step(1, "cat shot.png", 0.1, images=[png])
        time.sleep(2.5)
        for _ in range(10): out("tool_call", id="t2", name="bash", args={"command": "sleep 3"}); time.sleep(0.3)
        out("turn_end", ok=True); out("result", id=r["id"], ok=True)
    elif kind == "shutdown": break
"#;

#[test]
fn a_picture_shrinks_onto_its_line_when_the_agent_moves_on() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-picture");
    fs::write(&stub, PICTURE).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("picture", 5, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.send("look");
    let step = |looking: bool| {
        move |s: &Value| {
            let mut rows = s["rows"].as_array().into_iter().flatten();
            rows.any(|r| r["pictures"] == 1 && r["looking"] == looking)
        }
    };
    gui.wait("the large picture", step(true));
    sleep(Duration::from_millis(700));
    gui.shot("large");
    gui.wait("the small picture", step(false));
    sleep(Duration::from_millis(300));
    gui.shot("small");
}

#[test]
fn questions_answer_from_the_keyboard_and_a_crash_returns_the_prompt() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-stub");
    fs::write(&stub, STUB).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("stub", 1, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.send("ask me");
    gui.wait("the first question", |s| s["ask"]["id"] == "a");
    sleep(Duration::from_millis(900));
    gui.shot("question");
    gui.key("Down");
    gui.key("Return");
    gui.wait("the second question", |s| s["ask"]["id"] == "b");
    sleep(Duration::from_millis(900));
    gui.key("1");
    gui.key("Down");
    gui.key("Down");
    gui.key("space");
    gui.shot("several");
    gui.key("Return");
    gui.wait("the third question", |s| s["ask"]["id"] == "c");
    sleep(Duration::from_millis(900));
    gui.type_text("a name");
    gui.key("Return");
    gui.wait("the answers", |s| {
        s["running"] == false
            && row(
                s,
                "text",
                r#"{"a": ["No"], "b": ["One", "Three"], "c": ["a name"]}"#,
            )
    });
    gui.key("ctrl+n");
    gui.wait("an empty session", |s| s["session"].is_null());
    gui.send("die early");
    gui.wait("the prompt back in the composer", |s| {
        s["draft"] == "die early" && s["trouble"] == "the stub fell over" && s["running"] == false
    });
    gui.shot("crash");
}

const COMMANDS: &str = r#"#!/usr/bin/env python3
import json, sys
def out(kind, **row): print(json.dumps({"type": kind, "protocol": 2, "session_id": None, **row}), flush=True)
out("hello", model="stub", effort="high", provider_id="stub", unconfigured=False)
if "--session" in sys.argv: sys.exit(0)
commands = [{"name": name, "description": f"about {name}", "source": "plugin"} for name in ["alpha", "beta", "gamma", "delta", "ship", "zeta"]]
for line in sys.stdin:
    r = json.loads(line); done = lambda **k: out("result", id=r["id"], ok=True, **k)
    kind = r["type"]
    if kind == "list_sessions": done(sessions=[])
    elif kind == "list_models": done(catalog={"providers": []})
    elif kind == "list_commands": done(commands=commands)
    elif kind == "history": done(items=[])
    elif kind == "status": done(status={"model": "stub", "effort": "high", "queued_inputs": 0})
    elif kind == "shutdown": break
    elif "id" in r: done()
"#;

#[test]
fn the_slash_menu_opens_short_with_the_most_used_first() {
    let stub = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gray-commands");
    fs::write(&stub, COMMANDS).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let gui = Gui::start("commands", 6, &stub, r#"{"lasting_chats": false}"#, &[]);
    gui.wait("the commands", |s| {
        s["commands"].as_array().is_some_and(|c| c.len() == 6)
    });
    gui.key("slash");
    let short = ["/alpha", "/beta", "/delta", "/gamma"];
    let gray = ["/models", "/resume", "/new", "/accounts", "All commands"];
    let items = |s: &Value| s["picker"]["items"].clone();
    gui.wait("the short menu", |s| {
        items(s) == serde_json::json!([&short[..], &gray[..]].concat())
    });
    gui.shot("short");
    gui.key("Up");
    gui.key("Return");
    gui.wait("every command", |s| {
        items(s).as_array().is_some_and(|i| i.len() > 12) && s["draft"] == "/"
    });
    gui.type_text("zeta");
    gui.key("Return");
    gui.wait("the command to run", |s| s["draft"] == "");
    gui.key("slash");
    gui.wait("the used command on top", |s| items(s)[0] == "/zeta");
}

/// A gateway plugin that keeps the store the way the real one does for the
/// three words the list of wakes sends it.
const GATEWAY: &str = r#"#!/usr/bin/env python3
import json, os, sys
store = os.path.join(os.environ["GRAY_HOME"], "cron", "jobs.json")
cron, verb, which = sys.argv[1:]
jobs = json.load(open(store))
for job in jobs:
    if job["id"] == which and verb in ("pause", "resume"):
        job["state"] = "paused" if verb == "pause" else "active"
jobs = [j for j in jobs if verb != "remove" or j["id"] != which]
open(store + ".tmp", "w").write(json.dumps(jobs))
os.replace(store + ".tmp", store)
"#;

#[test]
fn the_line_of_wakes_opens_a_list_that_can_pause_them() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (stub, gateway) = (tmp.join("gray-wakes"), tmp.join("gray-wakes-gateway"));
    for (path, text) in [(&stub, TALKER), (&gateway, GATEWAY)] {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let gui = Gui::start("wakes", 9, &stub, r#"{"lasting_chats": false}"#, &[]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let job = |id: &str, name: &str, prompt: &str, schedule: Value, due: u64| {
        serde_json::json!({
            "id": id, "name": name, "prompt": prompt, "schedule": schedule, "enabled": true,
            "state": "active", "next_run_at": now + due, "last_status": "ok", "deliver": "origin",
            "origin": {"platform": "repl", "chat": "stub-session"},
        })
    };
    let jobs = serde_json::json!([
        job(
            "b",
            "Weekly tidy",
            "Close stale branches and say which ones.",
            serde_json::json!({"Interval": {"secs": 604_800}}),
            190_000
        ),
        job(
            "a",
            "Check the deploy",
            "Look at the last deploy and tell me if anything broke.",
            serde_json::json!({"Interval": {"secs": 86_400}}),
            66_600
        ),
    ]);
    let home = gui.root.join("gray");
    fs::create_dir_all(home.join("cron")).unwrap();
    fs::create_dir_all(home.join("plugins")).unwrap();
    fs::write(home.join("cron/jobs.json"), jobs.to_string()).unwrap();
    let lock = serde_json::json!({"plugins": {"gateway": {"argv": [gateway], "enabled": true}}});
    fs::write(home.join("plugins/lock.json"), lock.to_string()).unwrap();

    gui.send("hello");
    let said = |s: &Value| s["wake"].as_str().unwrap_or_default().to_string();
    gui.wait("both wakes", |s| {
        said(s).starts_with("2 wakes, next in 18h")
    });
    gui.wait("the soonest first", |s| {
        s["wakes"][0][0] == "Check the deploy"
    });
    let found = gui.xdo(&["search", "--onlyvisible", "--class", "gray-gui"]);
    let window = found.lines().next().expect("a window").to_string();
    let click = |x: &str, y: &str| {
        gui.xdo(&["mousemove", "--window", &window, x, y]);
        gui.xdo(&["click", "1"]);
        sleep(Duration::from_millis(500));
    };
    gui.shot("line");
    click(CHIP.0, CHIP.1);
    gui.shot("list");
    click(PAUSE.0, PAUSE.1);
    gui.wait("one wake left to run", |s| {
        said(s).starts_with("wake in 2d")
    });
    gui.shot("paused");
}

// Where the line of wakes and the first row's Pause are drawn in the test window.
const CHIP: (&str, &str) = ("937", "807");
const PAUSE: (&str, &str) = ("702", "658");
