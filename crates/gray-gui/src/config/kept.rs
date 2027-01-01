use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::config::prefs;

fn place(kind: &str, session: Option<&str>) -> Option<PathBuf> {
    let session = session.filter(|id| !id.is_empty() && !id.contains(['/', '\\', '.']))?;
    Some(crate::data_dir().join(kind).join(format!("{session}.json")))
}

pub fn load<T: DeserializeOwned + Default>(kind: &str, session: Option<&str>) -> T {
    place(kind, session)
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(kind: &str, session: Option<&str>, what: &impl Serialize) -> Result<(), String> {
    let Some(path) = place(kind, session) else {
        return Ok(());
    };
    let part = path.with_extension("part");
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.with_file_name(""))?;
        std::fs::write(&part, serde_json::to_vec(what)?)?;
        std::fs::rename(&part, &path)
    };
    write().map_err(|e| format!("{} could not be saved: {e}", path.display()))
}

pub fn note(kind: &str, session: Option<&str>, what: &impl Serialize) {
    if let Some(path) = place(kind, session) {
        prefs::settle(&path, save(kind, session, what));
    }
}
