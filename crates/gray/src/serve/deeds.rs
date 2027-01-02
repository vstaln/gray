use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::Context as _;
use base64::Engine as _;
use serde_json::{Value, json};
use tokio::process::Command;

use super::Hub;
use crate::repl::dispatch::export_markdown;
use gray_sessions::session_store::{
    JsonlSessionStore, SessionId, SessionMeta, default_root, valid_session_id, write_dismissal,
    write_title,
};

const LARGEST: u64 = 200_000_000;
const PLUGIN: &str = "subagents";
const PATIENCE: Duration = Duration::from_secs(60);

fn text<'a>(asked: &'a Value, key: &str) -> &'a str {
    asked[key].as_str().unwrap_or_default()
}

pub(super) fn put(asked: &Value) -> anyhow::Result<Value> {
    let (key, name) = (text(asked, "key"), text(asked, "name"));
    let plain = |c: char| c.is_ascii_alphanumeric();
    anyhow::ensure!(
        (16..=64).contains(&key.len()) && key.chars().all(plain),
        "put needs a key"
    );
    let odd = |c: char| c.is_control() || c.is_whitespace() || "/\\".contains(c);
    anyhow::ensure!(
        !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && !name.contains(odd),
        "put needs a file name"
    );
    let bytes = base64::engine::general_purpose::STANDARD.decode(text(asked, "data"))?;
    let at = asked["at"].as_u64().unwrap_or_default();
    anyhow::ensure!(
        at.saturating_add(bytes.len() as u64) <= LARGEST,
        "{name} is too large"
    );
    let dir = gray_core::paths::attachments_dir()
        .context("no home folder")?
        .join(key);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let path = dir.join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(at == 0)
        .truncate(at == 0)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("{name} could not be saved"))?;
    anyhow::ensure!(
        file.metadata()?.len() >= at,
        "Part of {name} did not arrive"
    );
    file.seek(SeekFrom::Start(at))?;
    file.write_all(&bytes)
        .with_context(|| format!("{name} could not be saved"))?;
    Ok(json!({"path": path}))
}

fn chat(asked: &Value) -> anyhow::Result<(JsonlSessionStore, SessionId)> {
    let root = default_root().context("there is no place for saved chats")?;
    let id = text(asked, "session");
    anyhow::ensure!(valid_session_id(id), "This chat is gone");
    Ok((JsonlSessionStore::new(root), SessionId::new(id)))
}

pub(super) async fn rename(asked: &Value) -> anyhow::Result<Value> {
    let (store, id) = chat(asked)?;
    anyhow::ensure!(store.exists_on_disk(&id).await, "This chat is gone");
    let title = write_title(store.root_dir(), &id, text(asked, "title"))?;
    Ok(json!({"title": title}))
}

pub(super) async fn dismiss(asked: &Value) -> anyhow::Result<Value> {
    let (store, id) = chat(asked)?;
    anyhow::ensure!(store.exists_on_disk(&id).await, "This chat is gone");
    let at = asked["at"].as_u64().context("dismiss needs a time")?;
    write_dismissal(store.root_dir(), &id, at)?;
    Ok(json!({}))
}

pub(super) async fn export(asked: &Value) -> anyhow::Result<Value> {
    let (store, id) = chat(asked)?;
    let (_, entries) = store.load(&id).await?;
    let messages: Vec<_> = entries.into_iter().map(|e| e.message).collect();
    Ok(json!({"markdown": export_markdown(&messages)}))
}

pub(super) async fn fork(hub: &Hub, asked: &Value) -> anyhow::Result<Value> {
    let (store, id) = chat(asked)?;
    let working = |c: &std::sync::Arc<super::chat::Chat>| {
        c.working()
            .is_some_and(|(session, busy, _)| busy && session == id.as_str())
    };
    anyhow::ensure!(
        !super::lock(&hub.chats).iter().any(working),
        "Wait until this chat has finished."
    );
    let (meta, entries) = store.load(&id).await?;
    anyhow::ensure!(!entries.is_empty(), "This chat has no messages yet.");
    let fresh = store.fresh_id().await;
    let now = gray_core::time::now_millis();
    let copy = SessionMeta::new(fresh.clone(), now, meta.cwd, meta.model);
    store.create(copy.with_origin(meta.origin)).await?;
    for entry in &entries {
        store.append(&fresh, &entry.message).await?;
    }
    let beside = |id: &SessionId| {
        store
            .root_dir()
            .join(format!("{}.system.json", id.as_str()))
    };
    let saved = std::fs::read(beside(&id)).ok();
    if let Some(mut saved) = saved.and_then(|raw| serde_json::from_slice::<Value>(&raw).ok()) {
        if let Some(row) = saved.as_object_mut() {
            row.remove("system");
        }
        std::fs::write(beside(&fresh), saved.to_string())?;
    }
    Ok(json!({"session": fresh.as_str()}))
}

pub(super) async fn subagents(hub: &Hub, asked: &Value) -> anyhow::Result<Value> {
    let home = gray_core::paths::gray_home().context("no home folder")?;
    let runs = std::fs::metadata(home.join(PLUGIN).join("runs"));
    let Ok(changed) = runs.and_then(|m| m.modified()) else {
        return Ok(json!({"entries": []}));
    };
    let since = changed.duration_since(std::time::UNIX_EPOCH);
    let stamp = json!(since.unwrap_or_default().as_micros().to_string());
    if asked["stamp"] == stamp && asked["busy"] != true {
        return Ok(json!({"stamp": stamp}));
    }
    let in_essentials = || {
        let plugins = crate::plugin_cli::list_managed(&home).unwrap_or_default();
        plugins
            .iter()
            .any(|p| p.name == "essentials" && p.entry.enabled)
            && crate::plugin_cli::parts_of(&home, "essentials")
                .iter()
                .any(|part| part.name == PLUGIN && part.enabled)
    };
    if !crate::plugin_cli::installed_names(&home).contains(PLUGIN) && !in_essentials() {
        return Ok(json!({"stamp": stamp, "entries": []}));
    }
    let said = plugin(&hub.program, &home, None, &["entries", "--all"]).await?;
    let said: Value = serde_json::from_str(&said)?;
    Ok(json!({"stamp": stamp, "entries": said["entries"]}))
}

pub(super) async fn subagent(hub: &Hub, asked: &Value) -> anyhow::Result<Value> {
    let home = gray_core::paths::gray_home().context("no home folder")?;
    let owner = text(asked, "owner");
    let run = text(asked, "run");
    anyhow::ensure!(
        !run.is_empty() && !run.starts_with('-'),
        "subagent needs a run"
    );
    let files: Vec<&str> = asked["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let words = match asked["stop"] == true {
        true => vec!["stop", run],
        false => {
            let attach = files.iter().flat_map(|file| ["--attach", *file]);
            let words = ["steer"].into_iter().chain(attach);
            words.chain(["--", run, text(asked, "text")]).collect()
        }
    };
    plugin(&hub.program, &home, Some(owner), &words).await?;
    Ok(json!({}))
}

async fn plugin(
    program: &Path,
    dir: &Path,
    session: Option<&str>,
    words: &[&str],
) -> anyhow::Result<String> {
    let mut command = Command::new(program);
    match session {
        Some(id) => command.env("GRAY_SESSION_ID", id),
        None => command.env_remove("GRAY_SESSION_ID"),
    };
    command
        .arg(PLUGIN)
        .args(words)
        .current_dir(dir)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(PATIENCE, command.output())
        .await
        .context("The subagents plugin did not answer")??;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let last = said.lines().rev().find(|l| !l.trim().is_empty());
        let last = last.unwrap_or("The subagents plugin failed").trim();
        anyhow::bail!(
            "{}",
            last.trim_start_matches("Error: ").trim_end_matches('.')
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
