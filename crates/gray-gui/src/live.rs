use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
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

fn tail(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn working(id: &str) -> bool {
    if sessions().join(format!("{id}.ended")).exists() {
        return false;
    }
    let since = holder(id)["started_ms"].as_u64().unwrap_or_default();
    let text = tail(&sessions().join(format!("{id}.jsonl"))).unwrap_or_default();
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
    let about = std::fs::metadata(sessions().join(format!("{id}.jsonl"))).ok();
    Sight {
        stamp: about.map(|m| (m.len(), m.modified().ok())),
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
