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

pub fn expiry_action() -> ExpiryAction {
    match std::env::var("GRAY_EXPIRY_COMPACT")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("off" | "0" | "false" | "no") => ExpiryAction::Off,
        Some("compact" | "llm" | "summary") => ExpiryAction::Compact,
        _ => ExpiryAction::Handoff,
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
    if let Some(id) = session_id.filter(|s| !s.is_empty()) {
        out.push_str(&format!(
            "\n\nEarlier turns: `kit recall --session {id} --limit 10`."
        ));
    }
    Some(out)
}

pub fn compact_to_handoff(agent: &mut Agent, session_id: Option<&str>) -> Option<String> {
    if !is_auto_compact_enabled() || agent.messages().is_empty() {
        return None;
    }
    let note = handoff_note(agent.messages(), session_id)?;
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
