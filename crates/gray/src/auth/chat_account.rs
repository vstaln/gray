use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

#[derive(Default)]
struct Chat {
    session: Option<String>,
    account: Value,
}

static CHAT: Mutex<Chat> = Mutex::new(Chat {
    session: None,
    account: Value::Null,
});

fn file(root: &Path, session: &str) -> PathBuf {
    root.join(format!("{session}.account"))
}

fn save(session: &str, account: &Value) {
    let Some(root) = gray_sessions::session_store::default_root() else {
        return;
    };
    let path = file(&root, session);
    let done = match account.is_null() {
        true => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        false => std::fs::write(&path, account.to_string()),
    };
    if let Err(e) = done {
        log::warn!(target: "gray_auth", "could not save the chat's account: {e}");
    }
}

fn chat() -> std::sync::MutexGuard<'static, Chat> {
    CHAT.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn saved(root: &Path, session: &str) -> Value {
    std::fs::read(file(root, session))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

pub fn current() -> Value {
    chat().account.clone()
}

pub fn chosen(plugin: &str) -> Option<String> {
    let chat = chat();
    let label = chat.account["label"].as_str()?;
    (chat.account["provider"] == plugin).then(|| label.to_string())
}

pub fn choose(provider: &str, label: Option<&str>) -> Value {
    let mut chat = chat();
    chat.account = label
        .map(|label| json!({"provider": provider, "label": label}))
        .unwrap_or_default();
    if let Some(session) = &chat.session {
        save(session, &chat.account);
    }
    chat.account.clone()
}

pub fn follow(session: &str) {
    let mut chat = chat();
    if chat.session.as_deref() == Some(session) {
        return;
    }
    let kept = gray_sessions::session_store::default_root()
        .map(|root| saved(&root, session))
        .unwrap_or_default();
    let begun = chat.session.replace(session.to_string()).is_none();
    if begun && kept.is_null() && !chat.account.is_null() {
        save(session, &chat.account);
    } else {
        chat.account = kept;
    }
}
