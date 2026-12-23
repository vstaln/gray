use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const TAIL: u64 = 256 * 1024;

fn held(path: &Path) -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn tail(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn working(path: &Path) -> bool {
    let text = tail(path).unwrap_or_default();
    for line in text.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        if message["injected"] == true {
            continue;
        }
        let mut parts = message["content"].as_array().into_iter().flatten();
        match message["role"].as_str() {
            Some("user") => return true,
            Some("assistant") => return parts.any(|p| p["type"] == "tool_use"),
            _ => {}
        }
    }
    false
}

pub fn scan(ids: &[String]) -> HashMap<String, bool> {
    let dir = crate::prefs::gray_home().join("sessions");
    ids.iter()
        .filter(|id| held(&dir.join(format!("{id}.open"))))
        .map(|id| (id.clone(), working(&dir.join(format!("{id}.jsonl")))))
        .collect()
}
