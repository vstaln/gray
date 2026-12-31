use gray_core::agent::Agent;
use gray_core::error::CoreError;
use gray_core::event::{CompactReason, Usage};
use gray_core::message::Message;

pub mod policy;

pub use policy::{
    ceiling_for, compact_reason_note, effective_compact_ceiling, estimate_context_tokens,
    estimate_tokens, init_auto_compact_from_env, is_auto_compact_enabled,
    is_context_overflow_error,
};

pub async fn auto_compact_if_needed(agent: &mut Agent) -> Result<bool, CoreError> {
    if !is_auto_compact_enabled() {
        return Ok(false);
    }
    let keep = crate::setup::user_keep_recent_tokens();
    Ok(compact_with_keep(agent, None, keep).await?.is_some())
}

const EXPIRY_MIN_TOKENS: usize = 40_000;
const HANDOFF_REQUEST_CHARS: usize = 1_600;
const HANDOFF_REPLY_CHARS: usize = 1_200;
const HANDOFF_SYNTHETIC_PREFIXES: &[&str] = &[
    "[Context update]",
    "[Background task notification]",
    "Your usage limit has reset.",
    "You can continue now. Pick up",
    "<system-reminder>",
    "Subagent finished",
    "[Harness note]",
    "The conversation history before this point was compacted",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpiryAction {
    Handoff,
    Compact,
    Off,
}

pub fn is_general_chat(session: Option<&str>) -> bool {
    let Some(session) = session else {
        return false;
    };
    std::fs::read(gray_core::paths::gray_home_or_temp().join("main-chat.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|said| said["session"].as_str() == Some(session))
}

pub fn expiry_action(general: bool) -> ExpiryAction {
    match std::env::var("GRAY_EXPIRY_COMPACT")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("handoff" | "on" | "1" | "true" | "yes") => ExpiryAction::Handoff,
        Some("compact" | "llm" | "summary") => ExpiryAction::Compact,
        Some("off" | "0" | "false" | "no") => ExpiryAction::Off,
        _ if general => ExpiryAction::Compact,
        _ => ExpiryAction::Off,
    }
}

fn expiry_keep(estimate: usize, user_keep: usize) -> Option<usize> {
    (estimate >= EXPIRY_MIN_TOKENS).then(|| user_keep.min(estimate / 4))
}

pub fn expiry_keep_for(agent: &Agent) -> Option<usize> {
    if !is_auto_compact_enabled() {
        return None;
    }
    let estimate = agent.estimate_tokens();
    let keep = expiry_keep(estimate, crate::setup::user_keep_recent_tokens());
    match keep {
        Some(k) => log::info!(target: "gray_agent", "expiry compaction: est={estimate} keep={k}"),
        None => log::info!(target: "gray_agent", "expiry compaction: skipped est={estimate}"),
    }
    keep
}

fn message_text(msg: &Message) -> String {
    let mut out = String::new();
    for block in &msg.content {
        if let gray_core::message::ContentBlock::Text { text } = block {
            if !out.is_empty() && !text.is_empty() {
                out.push('\n');
            }
            out.push_str(text);
        }
    }
    out
}

fn trim_chars(text: &str, max_chars: usize, from_end: bool) -> (String, bool) {
    let total = text.chars().count();
    if total <= max_chars {
        return (text.to_string(), false);
    }
    if from_end {
        (text.chars().skip(total - max_chars).collect(), true)
    } else {
        (text.chars().take(max_chars).collect(), true)
    }
}

fn quote_block(text: &str, lead: bool, trail: bool) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str("> ");
        if i == 0 && lead {
            out.push('…');
        }
        out.push_str(line);
    }
    if trail {
        out.push('…');
    }
    out
}

fn handoff_note(messages: &[Message], session_id: Option<&str>) -> Option<String> {
    let last_user = messages.iter().rev().find_map(|m| {
        if m.role != gray_core::message::Role::User || m.injected {
            return None;
        }
        let text = message_text(m);
        let trimmed = text.trim();
        if trimmed.is_empty()
            || HANDOFF_SYNTHETIC_PREFIXES
                .iter()
                .any(|p| trimmed.starts_with(p))
        {
            return None;
        }
        Some(trimmed.to_string())
    });

    let last_reply = messages.iter().enumerate().rev().find_map(|(idx, m)| {
        if m.role != gray_core::message::Role::Assistant {
            return None;
        }
        let text = message_text(m);
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| (idx, trimmed.to_string()))
    });

    let tool_start = last_reply.as_ref().map_or(0, |(idx, _)| idx + 1);
    let mut recent_tools = Vec::new();
    for m in &messages[tool_start..] {
        if m.role != gray_core::message::Role::Assistant {
            continue;
        }
        for block in &m.content {
            if let gray_core::message::ContentBlock::ToolUse { name, args, .. } = block {
                let detail = args["command"]
                    .as_str()
                    .or_else(|| args["path"].as_str())
                    .or_else(|| args["query"].as_str())
                    .map(|s| {
                        let first = s.lines().next().unwrap_or("").trim();
                        let (short, cut) = trim_chars(first, 100, false);
                        if cut { format!("{short}…") } else { short }
                    });
                match detail {
                    Some(d) if !d.is_empty() => recent_tools.push(format!("- {name}: {d}")),
                    _ => recent_tools.push(format!("- {name}")),
                }
            }
        }
    }

    if last_user.is_none() && last_reply.is_none() && recent_tools.is_empty() {
        return None;
    }

    let mut out = match session_id {
        Some(id) if !id.is_empty() => format!("Continue from chat {id} after idle cache expiry."),
        _ => "Continue from this chat after idle cache expiry.".to_string(),
    };
    if let Some(text) = last_user {
        let (head, cut) = trim_chars(&text, HANDOFF_REQUEST_CHARS, false);
        out.push_str("\n\nLast request:\n");
        out.push_str(&quote_block(&head, false, cut));
    }
    if let Some((_, text)) = last_reply {
        let (tail, cut) = trim_chars(&text, HANDOFF_REPLY_CHARS, true);
        out.push_str("\n\nWhere it left off (end of the last reply):\n");
        out.push_str(&quote_block(&tail, cut, false));
    }
    if !recent_tools.is_empty() {
        let total = recent_tools.len();
        let start = total.saturating_sub(8);
        out.push_str(&format!(
            "\n\nRecent tool calls since last reply ({total} total):\n"
        ));
        out.push_str(&quote_block(
            &recent_tools[start..].join("\n"),
            false,
            false,
        ));
    }
    let spills = collect_recent_spills(messages);
    if !spills.is_empty() {
        out.push_str("\n\nSpilled outputs still on disk (inspect with `gray spill head|tail|slice|grep <handle>`):\n");
        out.push_str(&quote_block(&spills.join("\n"), false, false));
    }
    if let Some(id) = session_id.filter(|s| !s.is_empty()) {
        let subagents = collect_session_subagents(id);
        if !subagents.is_empty() {
            out.push_str("\n\nActive or recent subagents for this chat (inspect with `kit subagent_check` / `kit subagent_message`):\n");
            out.push_str(&quote_block(&subagents.join("\n"), false, false));
        }
        out.push_str(&format!(
            "\n\nEarlier turns: `kit recall --id {id} --around 5`."
        ));
    }
    Some(out)
}

fn extract_spill_handles(text: &str) -> Vec<String> {
    let mut handles = Vec::new();
    let marker = "gray spill head ";
    let mut rest = text;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let cand: String = after.chars().take(gray_core::spill::HANDLE_LEN).collect();
        if cand.len() == gray_core::spill::HANDLE_LEN
            && cand
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && !handles.contains(&cand)
        {
            handles.push(cand);
        }
        rest = after;
    }
    handles
}

fn collect_recent_spills(messages: &[gray_core::Message]) -> Vec<String> {
    let mut tool_desc: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for m in messages {
        if m.role != gray_core::message::Role::Assistant {
            continue;
        }
        for block in &m.content {
            if let gray_core::message::ContentBlock::ToolUse { id, name, args, .. } = block {
                let detail = args["command"]
                    .as_str()
                    .or_else(|| args["path"].as_str())
                    .or_else(|| args["query"].as_str())
                    .map(|s| {
                        let first = s.lines().next().unwrap_or("").trim();
                        let (short, cut) = trim_chars(first, 60, false);
                        if cut { format!("{short}…") } else { short }
                    });
                let label = match detail {
                    Some(d) if !d.is_empty() => format!("{name}: {d}"),
                    _ => name.clone(),
                };
                tool_desc.insert(id.clone(), label);
            }
        }
    }
    let mut seen = Vec::new();
    let mut rows = Vec::new();
    for m in messages.iter().rev() {
        for block in &m.content {
            if let gray_core::message::ContentBlock::ToolResult { id, content, .. } = block {
                for handle in extract_spill_handles(content) {
                    if seen.contains(&handle) || gray_core::spill::path(&handle).is_err() {
                        continue;
                    }
                    seen.push(handle.clone());
                    let label = tool_desc
                        .get(id)
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default();
                    rows.push(format!("- {handle}{label}"));
                    if rows.len() >= 6 {
                        rows.reverse();
                        return rows;
                    }
                }
            }
        }
    }
    rows.reverse();
    rows
}

fn collect_session_subagents(session_id: &str) -> Vec<String> {
    let Some(dir) = gray_core::paths::gray_home().map(|h| h.join("subagents").join("runs")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut live: Vec<(std::time::SystemTime, String)> = Vec::new();
    let mut recent: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        if v["session_id"].as_str() != Some(session_id) {
            continue;
        }
        let name = v["name"].as_str().unwrap_or("");
        let status = v["status"].as_str().unwrap_or("unknown");
        if name.is_empty() {
            continue;
        }
        let model = v["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(|m| format!(", {m}"))
            .unwrap_or_default();
        let row = format!("- {name} [{status}{model}]");
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if matches!(status, "running" | "waiting" | "queued" | "stopping") {
            live.push((mtime, row));
        } else {
            recent.push((mtime, row));
        }
    }
    live.sort_by_key(|(t, _)| *t);
    recent.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    recent.truncate(4);
    recent.reverse();
    live.into_iter().chain(recent).map(|(_, row)| row).collect()
}

pub fn compact_to_handoff(agent: &mut Agent, session_id: Option<&str>) -> Option<String> {
    if !is_auto_compact_enabled() || agent.messages().is_empty() {
        return None;
    }
    let note = gray_core::redaction::redact_secrets(&handoff_note(agent.messages(), session_id)?)
        .into_text();
    agent.set_messages(vec![gray_core::agent_compact::summary_message(&note)]);
    Some(note)
}

pub async fn compact_with_keep(
    agent: &mut Agent,
    custom_instructions: Option<&str>,
    keep_tokens: usize,
) -> Result<Option<String>, CoreError> {
    let replaced = agent.messages().len();
    if replaced == 0 {
        return Ok(None);
    }
    let Some(summary) = agent
        .compact_v2(custom_instructions, Some(keep_tokens))
        .await?
    else {
        return Ok(None);
    };

    Ok(Some(summary))
}
