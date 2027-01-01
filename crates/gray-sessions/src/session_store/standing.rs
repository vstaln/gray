use super::{SessionId, valid_session_id};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Which chat the desktop app calls General, next to the sessions folder.
const MAIN_CHAT: &str = "main-chat.json";

/// What a plugin asks of a chat it keeps. A field left out stays as it is, and
/// an empty one goes back to Gray's own setting.
#[derive(Debug, Default, Clone)]
pub struct StandingChange {
    pub by: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub paused: Option<bool>,
}

fn standing_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.standing"))
}

fn read_json(path: &Path) -> Option<Map<String, Value>> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// What is set for a standing chat, or `None` for an ordinary one. A file that
/// cannot be read still marks the chat, so damage never makes it disposable.
pub fn read_standing(root: &Path, id: &str) -> Option<Map<String, Value>> {
    let path = standing_path(root, id);
    (valid_session_id(id) && path.is_file()).then(|| read_json(&path).unwrap_or_default())
}

fn is_general(root: &Path, id: &str) -> bool {
    root.parent()
        .and_then(|home| read_json(&home.join(MAIN_CHAT)))
        .is_some_and(|said| said.get("session").and_then(Value::as_str) == Some(id))
}

/// A chat that goes on for good: General, or one a plugin keeps.
pub fn is_standing(root: &Path, id: &str) -> bool {
    read_standing(root, id).is_some() || is_general(root, id)
}

pub fn keep_standing(
    root: &Path,
    id: &SessionId,
    change: StandingChange,
) -> std::io::Result<Map<String, Value>> {
    let name = id.as_str();
    if !valid_session_id(name) || !root.join(format!("{name}.jsonl")).is_file() {
        return Err(std::io::Error::other(format!("no session {name}")));
    }
    let mut set = read_standing(root, name).unwrap_or_default();
    for (key, value) in [
        ("by", change.by),
        ("provider", change.provider),
        ("model", change.model),
        ("effort", change.effort),
    ] {
        match value.as_deref().map(str::trim) {
            Some("") => drop(set.remove(key)),
            Some(value) => drop(set.insert(key.into(), value.into())),
            None => {}
        }
    }
    if let Some(paused) = change.paused {
        set.insert("paused".into(), paused.into());
    }
    crate::fs::replace_file(
        &standing_path(root, name),
        Value::Object(set.clone()).to_string(),
    )?;
    Ok(set)
}

/// Makes a standing chat an ordinary one again. Its history stays.
pub fn release_standing(root: &Path, id: &SessionId) -> std::io::Result<bool> {
    if !valid_session_id(id.as_str()) {
        return Ok(false);
    }
    match std::fs::remove_file(standing_path(root, id.as_str())) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
