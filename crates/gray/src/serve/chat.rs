use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use clap::Parser as _;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};

use super::{Hub, line, lock};
use crate::Cli;
use crate::config::Config;
use gray_sessions::session_store::{JsonlSessionStore, SessionId, default_root};

const MOST_ROWS: usize = 50_000;
const MOST_BYTES: usize = 32 * 1024 * 1024;
const AT_ONCE: usize = 256;
const QUERY: Duration = Duration::from_secs(60);

pub(super) struct Chat {
    pub id: String,
    cwd: PathBuf,
    program: PathBuf,
    env: Option<HashMap<String, String>>,
    state: Mutex<State>,
    news: watch::Sender<u64>,
}

struct State {
    session: Option<String>,
    feed: Option<mpsc::UnboundedSender<Value>>,
    ready: bool,
    leaving: bool,
    renewing: bool,
    said: String,
    waiting: Vec<(String, Value)>,
    log: VecDeque<Entry>,
    bytes: usize,
    last: u64,
    hello: Option<Value>,
    turn: Option<Turn>,
    asks: BTreeMap<u64, Value>,
    owners: HashMap<u64, Owner>,
    count: u64,
    readers: usize,
    quiet: Instant,
    lingering: bool,
}

#[derive(Clone, Copy)]
struct Turn {
    n: u64,
    at: u64,
}

struct Entry {
    n: u64,
    size: usize,
    owner: Option<(String, Value)>,
    row: Value,
}

enum Owner {
    Client(String, Value, Option<u64>),
    Rest,
}

impl State {
    fn push(&mut self, row: Value, size: usize, owner: Option<(String, Value)>) {
        self.last += 1;
        self.bytes += size;
        self.log.push_back(Entry {
            n: self.last,
            size,
            owner,
            row,
        });
        while self.log.len() > MOST_ROWS || self.bytes > MOST_BYTES {
            let Some(old) = self.log.pop_front() else {
                break;
            };
            self.bytes -= old.size;
        }
    }

    fn say(&mut self, row: Value) {
        self.push(row, 128, None);
    }

    fn first(&self) -> u64 {
        self.log.front().map_or(self.last + 1, |e| e.n)
    }

    fn flush(&mut self) {
        if !self.ready || self.leaving {
            return;
        }
        for (client, row) in std::mem::take(&mut self.waiting) {
            self.forward(client, row);
        }
    }

    fn forward(&mut self, client: String, mut row: Value) {
        self.count += 1;
        let theirs = row["id"].take();
        if let Some(asked) = row.get_mut("requests").and_then(Value::as_array_mut) {
            for id in asked {
                let known = self.owners.iter().find(
                    |(_, owner)| matches!(owner, Owner::Client(c, i, _) if *c == client && i == id),
                );
                if let Some((ours, _)) = known {
                    *id = json!(ours);
                }
            }
        }
        if row["type"] == "interrupt" && !row["steer"].is_null() && row.get("steer").is_some() {
            let wanted = row["steer"].clone();
            let known = self
                .owners
                .iter()
                .find(|(_, owner)| matches!(owner, Owner::Client(c, i, _) if *c == client && *i == wanted))
                .map(|(ours, _)| *ours);
            row["steer"] = match known {
                Some(ours) => json!(ours),
                None => Value::Null,
            };
        }
        row["id"] = json!(self.count);
        let ask = row["ask_id"].as_u64().filter(|_| row["type"] == "approve");
        self.owners
            .insert(self.count, Owner::Client(client, theirs, ask));
        if let Some(feed) = &self.feed {
            let _ = feed.send(row);
        }
    }

    fn end(&mut self) {
        self.leaving = true;
        if let Some(feed) = self.feed.take() {
            let _ = feed.send(json!({"type": "shutdown"}));
        }
    }

    fn learn(&mut self, row: &Value) {
        let from = match row["status"].is_object() {
            true => &row["status"],
            false => row,
        };
        let Some(hello) = &mut self.hello else { return };
        for key in [
            "model",
            "effort",
            "provider_id",
            "account",
            "base_url",
            "context_window",
            "composite",
            "fast",
            "limits_key",
        ] {
            if let Some(value) = from.get(key) {
                hello[key] = value.clone();
            }
        }
    }

    fn draft(&mut self, row: Value, size: usize) {
        if let Some(old) = self.log.back_mut()
            && old.row["type"] == "tool_progress"
            && old.row["id"] == row["id"]
        {
            self.bytes -= std::mem::take(&mut old.size);
            old.row = Value::Null;
        }
        self.push(row, size, None);
    }

    fn hear(&mut self, mut row: Value, size: usize, near: bool) {
        let kind = row["type"].as_str().unwrap_or_default().to_string();
        if kind == "tool_progress" {
            if near && self.ready {
                self.draft(row, size);
            }
            return;
        }
        if !self.ready {
            if kind == "say" {
                self.said = row["text"].as_str().unwrap_or_default().to_string();
            }
            if kind != "hello" {
                return;
            }
            if self.session.is_some() && row["session_id"].as_str() != self.session.as_deref() {
                let why = std::mem::take(&mut self.said);
                self.stop(&why);
                self.end();
                return;
            }
            self.ready = true;
            self.said.clear();
            self.hello = Some(row.clone());
            self.quiet = Instant::now();
            self.push(row, size, None);
            self.flush();
            return;
        }
        if let Some(id) = row["session_id"].as_str()
            && self.session.as_deref() != Some(id)
        {
            self.session = Some(id.to_string());
            if let Some(hello) = &mut self.hello {
                hello["session_id"] = json!(id);
            }
        }
        let ours = row["req"].as_u64();
        let mut owner = match ours.and_then(|id| self.owners.get(&id)) {
            Some(Owner::Client(client, id, _)) => Some((client.clone(), id.clone())),
            _ => None,
        };
        let mut answered = None;
        match kind.as_str() {
            "turn_start" => {
                self.turn = Some(Turn {
                    n: self.last + 1,
                    at: began(&row),
                });
            }
            "turn_end" => {
                if let Some(turn) = self.turn.take() {
                    row["took"] = json!(gray_core::time::now_millis().saturating_sub(turn.at));
                }
                self.asks.clear();
            }
            "ask" => {
                if let Some(id) = row["ask_id"].as_u64() {
                    self.asks.insert(id, row["questions"].clone());
                }
            }
            "result" => {
                let ok = row["ok"] == true;
                if ok {
                    self.learn(&row);
                }
                let known = ours.filter(|_| row["queued"] != true);
                match known.and_then(|id| self.owners.remove(&id)) {
                    Some(Owner::Rest) => {
                        let busy = row["jobs"].as_array().is_some_and(|j| !j.is_empty());
                        let owed = self.owners.values().any(|o| matches!(o, Owner::Client(..)));
                        match busy || owed || self.turn.is_some() {
                            true => {
                                self.quiet = Instant::now();
                                self.lingering = true;
                            }
                            false => self.end(),
                        }
                        return;
                    }
                    Some(Owner::Client(_, _, ask)) => answered = ask.filter(|_| ok),
                    None if owner.is_none() => return,
                    None => {}
                }
                let theirs = |id: &Value| match self.owners.get(&id.as_u64()?) {
                    Some(Owner::Client(_, id, _)) => Some(id.clone()),
                    _ => None,
                };
                if let Some(removed) = row["removed"].as_array() {
                    row["removed"] = removed.iter().filter_map(theirs).collect();
                }
            }
            _ => {}
        }
        if kind != "result" && row["prompt"].is_null() {
            owner = None;
        }
        self.quiet = Instant::now();
        self.push(row, size, owner);
        if let Some(ask) = answered {
            self.asks.remove(&ask);
            self.say(json!({"protocol": 2, "type": "answered", "ask_id": ask}));
        }
    }

    fn stop(&mut self, why: &str) {
        self.waiting.clear();
        self.turn = None;
        self.asks.clear();
        self.say(json!({"protocol": 2, "type": "stopped", "text": why}));
    }
}

fn began(row: &Value) -> u64 {
    row["turn_id"]
        .as_str()
        .and_then(|id| id.strip_prefix("turn-"))
        .and_then(|id| id.split('-').next())
        .and_then(|at| u64::from_str_radix(at, 16).ok())
        .unwrap_or_else(gray_core::time::now_millis)
}

fn shown(entry: &Entry, client: &str) -> Option<Value> {
    if entry.row.is_null() {
        return None;
    }
    let mut row = entry.row.clone();
    let mine = entry.owner.as_ref().filter(|(c, _)| c == client);
    let id = mine.map_or(Value::Null, |(_, id)| id.clone());
    if row["type"] == "result" {
        mine?;
        row["id"] = id.clone();
    } else if row["type"] == "turn_start" && mine.is_none() {
        row["elsewhere"] = json!(!row["req"].is_null());
    }
    if row["type"] == "turn_start" {
        row["ago"] = json!(gray_core::time::now_millis().saturating_sub(began(&row)));
    }
    if row.get("req").is_some() {
        row["req"] = id;
    }
    Some(json!({"n": entry.n, "row": row}))
}

impl Chat {
    pub fn new(
        program: PathBuf,
        cwd: PathBuf,
        session: Option<&str>,
        env: Option<HashMap<String, String>>,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            cwd,
            program,
            env,
            state: Mutex::new(State {
                session: session.map(str::to_string),
                feed: None,
                ready: false,
                leaving: false,
                renewing: false,
                said: String::new(),
                waiting: Vec::new(),
                log: VecDeque::new(),
                bytes: 0,
                last: 0,
                hello: None,
                turn: None,
                asks: BTreeMap::new(),
                owners: HashMap::new(),
                count: 0,
                readers: 0,
                quiet: Instant::now(),
                lingering: false,
            }),
            news: watch::channel(0).0,
        }
    }

    pub fn session(&self) -> Option<String> {
        lock(&self.state).session.clone()
    }

    pub fn working(&self) -> Option<(String, bool, bool)> {
        let state = lock(&self.state);
        let asking = !state.asks.is_empty();
        Some((state.session.clone()?, state.turn.is_some(), asking))
    }

    pub fn held(&self) -> Option<Value> {
        let state = lock(&self.state);
        if self.env.is_none() || state.leaving {
            return None;
        }
        Some(json!({"session": state.session.clone()?, "cwd": self.cwd}))
    }

    fn untouched(&self) -> bool {
        let state = lock(&self.state);
        state.last == 0 && state.feed.is_none()
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        if state.readers == 1 && state.feed.is_some() && !state.leaving {
            state.waiting.clear();
            state.end();
        }
    }

    fn renew(&self) {
        let mut state = lock(&self.state);
        let calm = state.ready && state.turn.is_none() && state.asks.is_empty();
        if calm && !state.leaving {
            state.renewing = true;
            state.end();
        }
    }

    pub fn join(self: Arc<Self>) -> Arc<Self> {
        let mut state = lock(&self.state);
        state.readers += 1;
        state.lingering = false;
        drop(state);
        self
    }

    pub fn leave(&self) {
        let mut state = lock(&self.state);
        state.readers -= 1;
        if state.readers > 0 || state.leaving || state.asks.is_empty() {
            return;
        }
        if let Some(feed) = &state.feed {
            let _ = feed.send(json!({"type": "interrupt"}));
        }
    }

    pub fn done(&self) -> bool {
        let state = lock(&self.state);
        state.readers == 0 && state.feed.is_none() && !state.leaving
    }

    pub fn rest(&self, idle: Duration) {
        let mut state = lock(&self.state);
        let calm = state.ready && state.turn.is_none() && state.asks.is_empty();
        let watched = self.env.is_some() && state.readers > 0;
        let grace = match state.readers == 0 && !state.lingering {
            true => Duration::ZERO,
            false => idle,
        };
        if !calm || watched || state.leaving || state.quiet.elapsed() < grace {
            return;
        }
        state.quiet = Instant::now();
        state.count += 1;
        let id = state.count;
        state.owners.insert(id, Owner::Rest);
        if let Some(feed) = &state.feed {
            let _ = feed.send(json!({"type": "jobs", "id": id}));
        }
    }

    fn told(&self) {
        let last = lock(&self.state).last;
        self.news.send_replace(last);
    }

    fn submit(self: &Arc<Self>, client: &str, row: Value) {
        if row["type"] == "shutdown" {
            return;
        }
        {
            let mut state = lock(&self.state);
            state.quiet = Instant::now();
            state.waiting.push((client.to_string(), row));
            state.flush();
        }
        self.start();
    }

    fn start(self: &Arc<Self>) {
        let mut state = lock(&self.state);
        if state.feed.is_some() || state.leaving {
            return;
        }
        let mut args = Vec::new();
        if let Some(session) = &state.session {
            args.extend(["--session", session]);
        }
        let child = match engine(&self.program, &self.cwd, &args, self.env.as_ref()) {
            Ok(child) => child,
            Err(e) => {
                state.stop(&format!("{e:#}"));
                drop(state);
                return self.told();
            }
        };
        let (feed, fed) = mpsc::unbounded_channel();
        state.feed = Some(feed);
        state.ready = false;
        state.said.clear();
        state.owners.clear();
        tokio::spawn(self.clone().run(child, fed));
    }

    async fn run(self: Arc<Self>, mut child: Child, mut fed: mpsc::UnboundedReceiver<Value>) {
        if let Some(mut stdin) = child.stdin.take() {
            tokio::spawn(async move {
                while let Some(row) = fed.recv().await {
                    if stdin.write_all(&line(&row)).await.is_err() || stdin.flush().await.is_err() {
                        break;
                    }
                }
            });
        }
        let last = child.stderr.take().map(|stderr| {
            tokio::spawn(async move {
                let mut last = String::new();
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(said)) = lines.next_line().await {
                    let said = said.trim_start_matches(['⬢', '✗', '└', ' ']).trim_end();
                    if !said.is_empty() {
                        last = said.to_string();
                    }
                }
                last
            })
        });
        if let Some(stdout) = child.stdout.take() {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(said)) = lines.next_line().await {
                let Ok(row) = serde_json::from_str::<Value>(&said) else {
                    continue;
                };
                if row["protocol"] != 2 {
                    continue;
                }
                lock(&self.state).hear(row, said.len(), self.env.is_some());
                self.told();
            }
        }
        let _ = child.wait().await;
        let why = match last {
            Some(last) => tokio::time::timeout(Duration::from_millis(200), last).await,
            None => Ok(Ok(String::new())),
        };
        let again = {
            let mut state = lock(&self.state);
            state.feed = None;
            state.ready = false;
            if !std::mem::take(&mut state.leaving) {
                state.stop(&why.ok().and_then(Result::ok).unwrap_or_default());
            }
            state.turn = None;
            state.asks.clear();
            std::mem::take(&mut state.renewing) || !state.waiting.is_empty()
        };
        self.told();
        if again {
            self.start();
        }
    }

    fn since(&self, cursor: u64, client: &str) -> Option<(Vec<u8>, u64)> {
        let state = lock(&self.state);
        if cursor + 1 < state.first() || cursor > state.last {
            return None;
        }
        let mut out = Vec::new();
        let mut at = cursor;
        let skip = (cursor + 1 - state.first()) as usize;
        for entry in state.log.iter().skip(skip).take(AT_ONCE) {
            at = entry.n;
            if let Some(row) = shown(entry, client) {
                out.extend(line(&row));
            }
        }
        Some((out, at))
    }

    async fn snapshot(&self) -> anyhow::Result<(Value, u64)> {
        let (session, hello, turn, last, kept, asks) = {
            let state = lock(&self.state);
            let kept = state.turn.is_some_and(|t| t.n >= state.first());
            let hello = state.hello.clone().filter(|_| state.ready);
            let asks: Vec<Value> = state
                .asks
                .iter()
                .filter(|_| !kept)
                .map(|(id, questions)| json!({"ask_id": id, "questions": questions}))
                .collect();
            (
                state.session.clone(),
                hello,
                state.turn,
                state.last,
                kept,
                asks,
            )
        };
        let now = gray_core::time::now_millis();
        let (cut, n) = match turn.filter(|_| kept) {
            Some(turn) => (turn.at, turn.n - 1),
            None => (now, last),
        };
        let saved = async {
            let root = default_root().context("there is no place for saved chats")?;
            let id = SessionId::new(session.as_deref().unwrap_or_default());
            let interrupts = gray_sessions::session_store::read_interrupts(&root, &id);
            let window = crate::stdio::history::chosen_window(&root, id.as_str());
            let entries = JsonlSessionStore::new(root).read_transcript(&id).await?;
            let mut items = crate::stdio::history::items(&entries, &interrupts);
            items.retain(|i| i["at"].as_u64().unwrap_or_default() < cut);
            let config =
                Config::resolve_with(&Cli::try_parse_from(["gray"])?, |k| std::env::var(k).ok())?;
            let mut row = crate::stdio::history::saved_limits(&config, &entries);
            row["context_window"] = json!(window);
            let (used, measured) = crate::stdio::history::context_used(&entries);
            row["context_used"] = json!(used);
            row["context_measured"] = json!(measured);
            row["items"] = json!(items);
            anyhow::Ok(row)
        };
        let hello = async {
            match hello {
                Some(hello) => hello,
                None => {
                    let asked = json!({"cwd": self.cwd, "requests": []});
                    let mut row = ask(&self.program, &asked, self.env.as_ref())
                        .await
                        .unwrap_or_default();
                    row["hello"].take()
                }
            }
        };
        let (saved, mut hello) = tokio::join!(saved, hello);
        let mut row = saved?;
        let window = &mut row["context_window"];
        match window.is_null() {
            true => *window = hello["context_window"].clone(),
            false if hello.is_object() => hello["context_window"] = window.clone(),
            false => {}
        }
        row["protocol"] = json!(2);
        row["type"] = json!("snapshot");
        row["session_id"] = json!(session);
        row["hello"] = hello;
        row["running"] = json!(turn.is_some() && !kept);
        row["asks"] = json!(asks);
        Ok((json!({"n": n, "row": row}), n))
    }
}

fn engine(
    program: &Path,
    cwd: &Path,
    args: &[&str],
    env: Option<&HashMap<String, String>>,
) -> anyhow::Result<Child> {
    if !cwd.is_dir() {
        anyhow::bail!("{} no longer exists", cwd.display());
    }
    let mut command = Command::new(program);
    if let Some(env) = env {
        command.env_clear().envs(env);
    }
    command
        .arg("--stdio")
        .args(args)
        .current_dir(cwd)
        .env_remove("GRAY_SESSION_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Gray did not start")
}

pub(super) async fn query(program: &Path, asked: &Value) -> anyhow::Result<Value> {
    ask(program, asked, None).await
}

async fn ask(
    program: &Path,
    asked: &Value,
    env: Option<&HashMap<String, String>>,
) -> anyhow::Result<Value> {
    let cwd = Path::new(asked["cwd"].as_str().unwrap_or_default());
    let bare: &[&str] = match asked["plugins"] == true {
        true => &[],
        false => &["--bare"],
    };
    let requests = asked["requests"].as_array().cloned().unwrap_or_default();
    let mut child = engine(program, cwd, bare, env)?;
    let mut stdin = child.stdin.take().context("no input")?;
    let stdout = child.stdout.take().context("no output")?;
    for (id, mut request) in requests.iter().cloned().enumerate() {
        request["id"] = json!(id);
        stdin.write_all(&line(&request)).await?;
    }
    stdin.flush().await?;
    let gather = async {
        let mut lines = BufReader::new(stdout).lines();
        let (mut hello, mut answers) = (Value::Null, Vec::new());
        while hello.is_null() || answers.len() < requests.len() {
            let Some(said) = lines.next_line().await? else {
                anyhow::bail!("Gray stopped before it answered");
            };
            let row: Value = serde_json::from_str(&said).unwrap_or_default();
            match row["type"].as_str() {
                Some("hello") => hello = row,
                Some("result") => answers.push(row),
                _ => {}
            }
        }
        anyhow::Ok(json!({"hello": hello, "answers": answers}))
    };
    let said = tokio::time::timeout(QUERY, gather).await;
    let _ = child.kill().await;
    said.context("Gray took too long to answer")?
}

pub(super) async fn stream(
    hub: &Hub,
    chat: &Arc<Chat>,
    known: bool,
    asked: &Value,
    lines: &mut Lines<BufReader<OwnedReadHalf>>,
    write: &mut OwnedWriteHalf,
) -> anyhow::Result<()> {
    let client = asked["client"].as_str().context("attach needs client")?;
    let mut news = chat.news.subscribe();
    let seen = json!({"type": "attached", "chat": chat.id, "seen": hub.seen(client)});
    write.write_all(&line(&seen)).await?;
    let mut cursor = asked["after"].as_u64().filter(|_| known);
    if chat.session().is_none() {
        chat.start();
        cursor = cursor.or(Some(0));
    } else if chat.env.is_some() && chat.untouched() {
        chat.start();
        news.wait_for(|&n| n > 0).await?;
        if !lock(&chat.state).ready {
            cursor = Some(0);
        }
    }
    loop {
        let found = cursor.and_then(|at| chat.since(at, client));
        let Some((bytes, at)) = found else {
            let (row, n) = match chat.snapshot().await {
                Ok(found) => found,
                Err(e) => {
                    let row = json!({"protocol": 2, "type": "stopped", "text": format!("{e:#}")});
                    write.write_all(&line(&json!({"n": 0, "row": row}))).await?;
                    return Ok(());
                }
            };
            write.write_all(&line(&row)).await?;
            cursor = Some(n);
            continue;
        };
        write.write_all(&bytes).await?;
        let more = Some(at) != cursor;
        cursor = Some(at);
        if more {
            continue;
        }
        tokio::select! {
            _ = news.changed() => {}
            said = lines.next_line() => {
                let Some(said) = said? else { return Ok(()) };
                let Ok(mut asked) = serde_json::from_str::<Value>(&said) else { continue };
                if asked["again"] == true {
                    cursor = None;
                    continue;
                }
                if asked["end"] == true {
                    chat.close();
                    write.write_all(&line(&json!({"ended": true}))).await?;
                    return Ok(());
                }
                if asked["renew"] == true {
                    chat.renew();
                    continue;
                }
                let Some(k) = asked["k"].as_u64() else { continue };
                if hub.fresh(client, k) {
                    chat.submit(client, asked["row"].take());
                }
                write.write_all(&line(&json!({"ack": k}))).await?;
            }
        }
    }
}
