use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender as Feed;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};

use crate::system::engine::EngineMsg;
use crate::system::remote::{self, Line, lock};

pub const RESTARTED: &str = "was restarted";
const FAREWELL: Duration = Duration::from_secs(5);
const PAUSES: [u64; 6] = [1, 2, 4, 8, 15, 30];

#[derive(Default)]
struct State {
    owed: VecDeque<(u64, Value)>,
    count: u64,
    feed: Option<Feed<String>>,
    process: Option<u32>,
    over: bool,
    hurry: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

pub struct Link {
    shared: Arc<Shared>,
}

impl Link {
    pub fn open(cwd: &Path, session: Option<&str>) -> Option<(Self, Receiver<EngineMsg>)> {
        let (machine, folder) = remote::split(cwd)?;
        Some(Self::join(machine, folder, cwd, session))
    }

    pub fn near(cwd: &Path, session: Option<&str>) -> (Self, Receiver<EngineMsg>) {
        Self::join(remote::HERE.into(), cwd.to_path_buf(), cwd, session)
    }

    fn join(
        machine: String,
        folder: PathBuf,
        cwd: &Path,
        session: Option<&str>,
    ) -> (Self, Receiver<EngineMsg>) {
        let (tx, rx) = unbounded();
        let shared = Arc::new(Shared::default());
        let mut keeper = Keeper {
            shared: shared.clone(),
            tx,
            machine,
            folder,
            cwd: cwd.to_path_buf(),
            session: session.map(str::to_string),
            client: remote::token(),
            chat: None,
            env_id: None,
            boot: None,
            after: None,
        };
        thread::spawn(move || keeper.keep());
        (Self { shared }, rx)
    }

    fn say(&self, row: Value) {
        if let Some(feed) = &lock(&self.shared.state).feed {
            let _ = feed.send(row.to_string());
        }
    }

    pub fn renew(&self) {
        self.say(json!({"renew": true}));
    }

    pub fn settled(&self) -> bool {
        let state = lock(&self.shared.state);
        state.feed.is_some() && state.owed.is_empty()
    }

    pub fn end(self) {
        self.say(json!({"end": true}));
        lock(&self.shared.state).over = true;
        thread::spawn(move || {
            let state = lock(&self.shared.state);
            let _ = self
                .shared
                .wake
                .wait_timeout_while(state, FAREWELL, |s| s.process.is_some());
        });
    }

    pub fn again(&self) {
        self.say(json!({"again": true}));
    }

    pub fn send(&self, mut row: Value) {
        if let Some(files) = row.get_mut("attachments").and_then(Value::as_array_mut) {
            for file in files {
                let path = file.as_str().and_then(|f| remote::split(Path::new(f)));
                if let Some((_, path)) = path {
                    *file = json!(path);
                }
            }
        }
        let mut state = lock(&self.shared.state);
        state.count += 1;
        let k = state.count;
        if let Some(feed) = &state.feed {
            let _ = feed.send(json!({"k": k, "row": row}).to_string());
        }
        state.owed.push_back((k, row));
    }

    pub fn hurry(&self) {
        lock(&self.shared.state).hurry = true;
        self.shared.wake.notify_all();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut state = lock(&self.shared.state);
        state.over = true;
        state.feed = None;
        if let Some(process) = state.process.take() {
            stop(process);
        }
        self.shared.wake.notify_all();
    }
}

fn stop(process: u32) {
    let _ = match cfg!(windows) {
        true => crate::command("taskkill")
            .args(["/F", "/PID", &process.to_string()])
            .spawn(),
        false => Command::new("kill").arg(process.to_string()).spawn(),
    }
    .map(|mut child| thread::spawn(move || child.wait()));
}

struct Keeper {
    shared: Arc<Shared>,
    tx: Sender<EngineMsg>,
    machine: String,
    folder: PathBuf,
    cwd: PathBuf,
    session: Option<String>,
    client: String,
    chat: Option<String>,
    env_id: Option<String>,
    boot: Option<String>,
    after: Option<u64>,
}

impl Keeper {
    fn keep(&mut self) {
        let mut failures = 0;
        loop {
            let why = match Line::open(&self.machine) {
                Ok(line) => {
                    let end = self.follow(&line, &mut failures);
                    lock(&self.shared.state).process = None;
                    self.shared.wake.notify_all();
                    match end {
                        Some(end) => return self.tell(EngineMsg::Died(end)),
                        None => format!("Lost the connection to {}.", self.machine),
                    }
                }
                Err(problem) if problem.lasting && self.boot.is_none() => {
                    return self.tell(EngineMsg::Died(problem.text));
                }
                Err(problem) => problem.text,
            };
            {
                let mut state = lock(&self.shared.state);
                state.feed = None;
                if state.over {
                    return;
                }
            }
            self.tell(EngineMsg::Link(Some(format!("{why} Reconnecting."))));
            let pause = Duration::from_secs(PAUSES[failures.min(PAUSES.len() - 1)]);
            failures += 1;
            let state = lock(&self.shared.state);
            let waiting = |s: &mut State| !s.over && !s.hurry;
            let Ok((mut state, _)) = self.shared.wake.wait_timeout_while(state, pause, waiting)
            else {
                return;
            };
            if std::mem::take(&mut state.hurry) {
                failures = 0;
            }
            if state.over {
                return;
            }
        }
    }

    fn tell(&self, msg: EngineMsg) {
        let _ = self.tx.send_blocking(msg);
    }

    fn follow(&mut self, line: &Line, failures: &mut usize) -> Option<String> {
        let env_id = line.greeting["env_id"].as_str().map(str::to_string);
        if self.env_id.is_some() && env_id.is_some() && self.env_id != env_id {
            return Some(format!(
                "The computer at {} changed identity, so this chat stopped there.",
                self.machine
            ));
        }
        if self.env_id.is_none() {
            self.env_id = env_id;
        }
        let boot = line.greeting["boot"].as_str().map(str::to_string);
        if self.boot.is_some() && self.boot != boot {
            return Some(format!(
                "Gray on {} {RESTARTED}, so this chat stopped there.",
                self.machine
            ));
        }
        self.boot = boot;
        {
            let mut state = lock(&self.shared.state);
            if state.over {
                return None;
            }
            state.process = Some(line.process());
        }
        let feed = line.feed();
        let mut asked = json!({
            "op": "attach", "client": self.client, "chat": self.chat,
            "session": self.session, "cwd": self.folder, "after": self.after,
        });
        if self.machine == remote::HERE {
            let env = std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, json!(v.into_string().ok()?))));
            asked["env"] = Value::Object(env.collect());
        }
        feed.send(asked.to_string()).ok()?;
        let attached = line.hear()?;
        if attached["type"] != "attached" {
            let why = attached["error"]
                .as_str()
                .unwrap_or("The chat did not open");
            return Some(why.to_string());
        }
        self.chat = attached["chat"].as_str().map(str::to_string);
        let seen = attached["seen"].as_u64().unwrap_or_default();
        {
            let mut state = lock(&self.shared.state);
            state.owed.retain(|(k, _)| *k > seen);
            for (k, row) in &state.owed {
                let _ = feed.send(json!({"k": k, "row": row}).to_string());
            }
            state.feed = Some(feed);
        }
        *failures = 0;
        self.tell(EngineMsg::Link(None));
        while let Some(mut said) = line.hear() {
            if let Some(k) = said["ack"].as_u64() {
                lock(&self.shared.state).owed.retain(|(o, _)| *o > k);
                continue;
            }
            let Some(n) = said["n"].as_u64() else {
                continue;
            };
            let mut row = said["row"].take();
            if row["type"] == "stopped" {
                let why = row["text"].as_str().unwrap_or_default();
                return Some(why.to_string());
            }
            if row["type"] != "snapshot" && self.after.is_some_and(|at| n <= at) {
                continue;
            }
            self.after = Some(n);
            if let Some(id) = row["session_id"].as_str() {
                self.session = Some(id.to_string());
            }
            self.place(&mut row);
            self.tell(EngineMsg::Row(row));
        }
        None
    }

    fn place(&self, row: &mut Value) {
        if self.machine == remote::HERE {
            return;
        }
        let mut pictures = Vec::new();
        let lists = match row.get_mut("items") {
            Some(Value::Array(items)) => items.iter_mut().collect(),
            _ => vec![row],
        };
        for item in lists {
            let files = item.get_mut("attachments").and_then(Value::as_array_mut);
            for file in files.into_iter().flatten() {
                if let Some(path) = file.as_str().filter(|f| !remote::far(Path::new(f))) {
                    let path = remote::join(&self.machine, path);
                    *file = json!(path);
                    pictures.push(path);
                }
            }
        }
        pictures.retain(|path| remote::picture(path).is_none());
        if pictures.is_empty() {
            return;
        }
        let (cwd, tx) = (self.cwd.clone(), self.tx.clone());
        thread::spawn(move || {
            for path in pictures {
                let _ = remote::fetch_picture(&cwd, &path);
            }
            let _ = tx.send_blocking(EngineMsg::Row(json!({"type": "pictures"})));
        });
    }
}
