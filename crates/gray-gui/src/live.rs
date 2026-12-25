use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::Value;

use crate::prefs::gray_home;

const TAIL: u64 = 256 * 1024;

pub type Stamp = (u64, Option<SystemTime>);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sight {
    pub stamp: Option<Stamp>,
    pub working: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    Waiting,
    Taken,
    Gone,
}

#[derive(Default)]
pub struct Wakes {
    changed: Option<SystemTime>,
    due: HashMap<String, Vec<i64>>,
}

impl Wakes {
    pub fn read(&mut self) {
        let path = gray_home().join("cron").join("jobs.json");
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if changed == self.changed {
            return;
        }
        self.changed = changed;
        self.due.clear();
        let jobs = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes).ok());
        for job in jobs.into_iter().flatten() {
            let on =
                job["enabled"] != false && matches!(job["state"].as_str(), None | Some("active"));
            let here = job["deliver"] == "origin" && job["origin"]["platform"] == "repl";
            let chat = job["origin"]["chat"].as_str().filter(|_| on && here);
            if let Some((chat, at)) = chat.zip(job["next_run_at"].as_i64()) {
                self.due.entry(chat.into()).or_default().push(at);
            }
        }
    }

    pub fn next(&self, id: &str) -> Option<String> {
        let due = self.due.get(id)?;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?;
        let when = match due.iter().min()? - now.as_secs() as i64 {
            ..=0 => "now".to_string(),
            left => format!("in {}", until(left)),
        };
        Some(match due.len() {
            1 => format!("wake {when}"),
            n => format!("{n} wakes, next {when}"),
        })
    }
}

fn until(secs: i64) -> String {
    let (days, hours) = (secs / 86_400, secs % 86_400 / 3600);
    match secs {
        ..60 => format!("{secs}s"),
        60..3600 => format!("{}m", (secs + 59) / 60),
        3600..86_400 => format!("{hours}h {}m", secs % 3600 / 60).replace("h 0m", "h"),
        _ => format!("{days}d {hours}h").replace("d 0h", "d"),
    }
}

fn sessions() -> PathBuf {
    gray_home().join("sessions")
}

fn locked(path: &Path) -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn holder(id: &str) -> Value {
    std::fs::read(sessions().join(format!("{id}.open")))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn title(id: &str) -> Option<String> {
    let title = std::fs::read_to_string(sessions().join(format!("{id}.title"))).ok()?;
    Some(title.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn name(id: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if !id.chars().all(plain) || !sessions().join(format!("{id}.jsonl")).exists() {
        return None;
    }
    title(id).or_else(|| Some("Another chat".into()))
}

pub fn folder(id: &str) -> Option<PathBuf> {
    let file = std::fs::File::open(sessions().join(format!("{id}.jsonl"))).ok()?;
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(file), &mut line).ok()?;
    let header: Value = serde_json::from_str(&line).ok()?;
    Some(header["cwd"].as_str()?.into())
}

pub fn held(id: &str) -> bool {
    locked(&sessions().join(format!("{id}.open")))
}

pub fn place(id: &str) -> &'static str {
    let pid = holder(id)["pid"].as_u64().unwrap_or_default();
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    match line.split(|b| *b == 0).any(|word| word == b"--stdio") {
        true => "another window",
        false => "a terminal",
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let about = std::fs::metadata(path).ok()?;
    Some((about.len(), about.modified().ok()))
}

fn tail(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn working(id: &str) -> bool {
    static KNOWN: Mutex<BTreeMap<String, (Stamp, u64, bool)>> = Mutex::new(BTreeMap::new());
    if sessions().join(format!("{id}.ended")).exists() {
        return false;
    }
    let since = holder(id)["started_ms"].as_u64().unwrap_or_default();
    let path = sessions().join(format!("{id}.jsonl"));
    let Some(now) = stamp(&path) else {
        return false;
    };
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((then, from, working)) = known().get(id)
        && (*then, *from) == (now, since)
    {
        return *working;
    }
    let working = midway(&tail(&path).unwrap_or_default(), since);
    known().insert(id.into(), (now, since, working));
    working
}

fn midway(text: &str, since: u64) -> bool {
    for line in text.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        if message["injected"] == true {
            continue;
        }
        let recent = || entry["timestamp"].as_u64().is_none_or(|at| at >= since);
        let mut parts = message["content"].as_array().into_iter().flatten();
        match message["role"].as_str() {
            Some("user") => return recent(),
            Some("assistant") => return parts.any(|p| p["type"] == "tool_use") && recent(),
            _ => {}
        }
    }
    false
}

pub fn sight(id: &str) -> Sight {
    Sight {
        stamp: stamp(&sessions().join(format!("{id}.jsonl"))),
        working: held(id).then(|| working(id)),
    }
}

pub fn scan() -> HashMap<String, bool> {
    std::fs::read_dir(sessions())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            Some(
                entry
                    .file_name()
                    .to_str()?
                    .strip_suffix(".open")?
                    .to_string(),
            )
        })
        .filter(|id| held(id))
        .map(|id| {
            let working = working(&id);
            (id, working)
        })
        .collect()
}

fn pending(session: &str, send: &str) -> Option<PathBuf> {
    let inbox = gray_home().join("cron").join("inbox").join(session);
    std::fs::read_dir(inbox)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            std::fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|entry| entry["id"] == send)
        })
}

pub fn fate(session: &str, send: &str) -> Fate {
    let receipt = gray_home()
        .join("cron")
        .join("send-receipts")
        .join(format!("{send}.json"));
    if pending(session, send).is_some() {
        Fate::Waiting
    } else if receipt.exists() {
        Fate::Taken
    } else {
        Fate::Gone
    }
}

pub fn withdraw(session: &str, send: &str) -> bool {
    pending(session, send).is_some_and(|path| std::fs::remove_file(path).is_ok())
}
