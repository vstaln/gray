use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::session_mailbox;

pub const KIND: &str = "send";

pub const STATE_STEERED: &str = "steered";
pub const STATE_DELIVERED: &str = "delivered";

const RETRY_MS: u64 = 60_000;

#[derive(Debug, Clone, PartialEq)]
pub struct SendMsg {
    pub session: String,
    pub id: String,
    pub from: String,
    pub text: String,
    pub attachments: Vec<PathBuf>,
    pub sender: Option<String>,
    pub reply_to: Option<String>,
    pub answer: Option<String>,
}

pub(crate) const SEND_FROM_PREFIX: &str = "↳ from ";

pub(crate) const FROM_WINDOW: &str = "Gray window";

pub(crate) fn header_label(from: &str) -> &str {
    from.split(" · ").next().unwrap_or(from).trim()
}

pub(crate) fn split_relayed(prompt: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in prompt.trim().lines() {
        match (line.strip_prefix(SEND_FROM_PREFIX), out.last_mut()) {
            (Some(from), _) => out.push((header_label(from).to_string(), String::new())),
            (None, Some((_, text))) => {
                text.push_str(line);
                text.push('\n');
            }
            (None, None) => return Vec::new(),
        }
    }
    for (_, text) in &mut out {
        *text = text.trim().to_string();
    }
    out
}

pub fn prompt_for(m: &SendMsg) -> String {
    let header = if let Some(orig) = &m.reply_to {
        let state = m.answer.as_deref().unwrap_or("reply");
        format!("{SEND_FROM_PREFIX}{} · answer to {orig} ({state})", m.from)
    } else if m.sender.as_deref().is_some_and(|s| !s.is_empty()) && m.from != FROM_WINDOW {
        format!(
            "{SEND_FROM_PREFIX}{} · id {} · reply: gray send --reply-to {} --status working|done|declined \"text\"",
            m.from, m.id, m.id
        )
    } else {
        format!("{SEND_FROM_PREFIX}{}", m.from)
    };
    format!("{header}\n{}", m.text)
}

pub fn display_for(m: &SendMsg) -> String {
    format!("{SEND_FROM_PREFIX}{}\n{}", m.from, m.text)
}

pub(crate) fn display_prompt(text: &str) -> String {
    text.lines()
        .map(|line| match line.strip_prefix(SEND_FROM_PREFIX) {
            Some(rest) => format!("{SEND_FROM_PREFIX}{}", header_label(rest)),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn is_send_entry(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .is_some_and(|v| v.get("kind").and_then(|k| k.as_str()) == Some(KIND))
}

pub fn is_held(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("not_before_ms")?.as_u64())
        .is_some_and(|t| t > gray_core::time::now_millis())
}

fn parse_send(text: &str, session: &str) -> Option<SendMsg> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("kind")?.as_str()? != KIND {
        return None;
    }
    let field = |k: &str| v.get(k)?.as_str().map(str::to_string);
    let opt = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let attachments = v
        .get("attachments")?
        .as_array()?
        .iter()
        .map(|a| a.as_str().map(PathBuf::from))
        .collect::<Option<Vec<_>>>()?;
    Some(SendMsg {
        session: session.to_string(),
        id: field("id")?,
        from: field("from")?,
        text: field("text")?,
        attachments,
        sender: opt("sender"),
        reply_to: opt("reply_to"),
        answer: opt("answer"),
    })
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn receipt_dir(home: &Path) -> PathBuf {
    home.join("cron").join("send-receipts")
}

fn entry_json(m: &SendMsg, not_before_ms: Option<u64>) -> String {
    let mut v = serde_json::json!({
        "kind": KIND,
        "id": m.id,
        "from": m.from,
        "text": m.text,
        "attachments": m.attachments.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        "created_ms": gray_core::time::now_millis(),
    });
    for (k, val) in [
        ("sender", m.sender.as_deref()),
        ("reply_to", m.reply_to.as_deref()),
        ("answer", m.answer.as_deref()),
    ] {
        if let Some(s) = val {
            v[k] = serde_json::json!(s);
        }
    }
    if let Some(t) = not_before_ms {
        v["not_before_ms"] = serde_json::json!(t);
    }
    v.to_string()
}

fn receipt_status(v: &serde_json::Value) -> String {
    if let Some(s) = v.get("status").and_then(|s| s.as_str()) {
        return s.to_string();
    }
    match v.get("state").and_then(|s| s.as_str()).unwrap_or("") {
        STATE_STEERED | STATE_DELIVERED => "read".to_string(),
        other => other.to_string(),
    }
}

fn receipt_lock(home: &Path, id: &str) -> anyhow::Result<std::fs::File> {
    let dir = receipt_dir(home);
    if !dir.is_dir() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{id}.lock")))?;
    file.lock()?;
    Ok(file)
}

fn read_receipt(home: &Path, id: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(receipt_dir(home).join(format!("{id}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_receipt_at(
    home: &Path,
    session: &str,
    id: &str,
    state: &str,
    sender: Option<&str>,
) -> anyhow::Result<()> {
    if !safe_id(id) {
        anyhow::bail!("unsafe send id {id:?}");
    }
    let _lock = receipt_lock(home, id)?;
    let prior = read_receipt(home, id);
    if prior.as_ref().is_some_and(|v| {
        matches!(
            receipt_status(v).as_str(),
            "working" | "replied" | "done" | "declined"
        )
    }) {
        return Ok(());
    }
    let sender = sender
        .map(str::to_string)
        .or_else(|| prior.and_then(|v| v.get("sender")?.as_str().map(str::to_string)));
    let mut body = serde_json::json!({
        "id": id,
        "session": session,
        "state": state,
        "status": "read",
        "updated_ms": gray_core::time::now_millis(),
    });
    if let Some(s) = sender {
        body["sender"] = serde_json::json!(s);
    }
    crate::util::write_private(&receipt_dir(home), &format!("{id}.json"), &body.to_string())
        .context("write send receipt")
}

pub fn write_receipt(home: &Path, m: &SendMsg, state: &str) -> anyhow::Result<()> {
    write_receipt_at(home, &m.session, &m.id, state, m.sender.as_deref())
}

fn remove_receipt(home: &Path, id: &str) {
    if safe_id(id) {
        let _ = std::fs::remove_file(receipt_dir(home).join(format!("{id}.json")));
    }
}

fn pending_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}

pub fn claim_all(home: &Path, session: &str) -> Vec<SendMsg> {
    let Some(dir) = session_mailbox::session_inbox(home, session) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in pending_files(&dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !is_send_entry(&text) || is_held(&text) {
            continue;
        }
        let Some(msg) = parse_send(&text, session) else {
            log::warn!("send inbox: dropped malformed {}", path.display());
            let _ = std::fs::remove_file(&path);
            continue;
        };
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        if let Err(e) = write_receipt(home, &msg, STATE_DELIVERED) {
            log::warn!("send receipt for {}: {e:#}", msg.id);
        }
        out.push(msg);
    }
    out
}

pub fn peek_sends(home: &Path, session: &str) -> Vec<SendMsg> {
    let Some(dir) = session_mailbox::session_inbox(home, session) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in pending_files(&dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !is_send_entry(&text) || is_held(&text) {
            continue;
        }
        if let Some(msg) = parse_send(&text, session) {
            out.push(msg);
        }
    }
    out
}

pub fn claim_steerable(home: &Path, session: &str) -> Option<SendMsg> {
    let dir = session_mailbox::session_inbox(home, session)?;
    for path in pending_files(&dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !is_send_entry(&text) || is_held(&text) {
            continue;
        }
        let Some(msg) = parse_send(&text, session) else {
            log::warn!("send inbox: dropped malformed {}", path.display());
            let _ = std::fs::remove_file(&path);
            continue;
        };
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        if let Err(e) = write_receipt(home, &msg, STATE_STEERED) {
            log::warn!("send receipt for {}: {e:#}", msg.id);
        }
        return Some(msg);
    }
    None
}

pub fn mark_delivered(msgs: &[SendMsg]) {
    let Ok(home) = crate::setup::gray_home() else {
        return;
    };
    for m in msgs {
        if let Err(e) = write_receipt(&home, m, STATE_DELIVERED) {
            log::warn!("send receipt for {}: {e:#}", m.id);
        }
    }
}

pub fn hold_back(msgs: &[SendMsg]) {
    let Ok(home) = crate::setup::gray_home() else {
        log::error!("send hold-back: no gray home; {} send(s) lost", msgs.len());
        return;
    };
    for m in msgs {
        if let Err(e) = hold_back_one(&home, m) {
            log::error!("send {} could not be put back: {e:#}", m.id);
        }
    }
}

fn hold_back_one(home: &Path, m: &SendMsg) -> anyhow::Result<()> {
    let dir = session_mailbox::session_inbox(home, &m.session)
        .ok_or_else(|| anyhow::anyhow!("unsafe session id {:?}", m.session))?;
    let status = read_receipt(home, &m.id)
        .as_ref()
        .map(receipt_status)
        .unwrap_or_default();
    if matches!(status.as_str(), "replied" | "done" | "declined") {
        return Ok(());
    }
    let body = entry_json(m, Some(gray_core::time::now_millis() + RETRY_MS));
    session_mailbox::write_entry(&dir, &body)?;
    if status != "working" {
        remove_receipt(home, &m.id);
    }
    Ok(())
}
