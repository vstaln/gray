use crate::agent::Agent;
use crate::message::{ContentBlock, Message, Role};

pub(crate) fn insert_synthetic(agent: &mut Agent, at: usize, id: &str, reason: &str) {
    let at = at.min(agent.messages.len());
    agent.messages.insert(
        at,
        Message {
            role: Role::User,
            injected: false,
            content: vec![ContentBlock::ToolResult {
                id: id.to_string(),
                content: format!("[{reason}]"),
                is_error: true,
                elapsed_ms: None,
            }],
        },
    );
}

pub(crate) fn answer_pending_tools(
    agent: &mut Agent,
    tool_uses: &[(String, String, serde_json::Value)],
    from_idx: usize,
    reason: &str,
) {
    answer_pending_range(agent, tool_uses, from_idx, usize::MAX, reason);
}

pub(crate) fn answer_pending_range(
    agent: &mut Agent,
    tool_uses: &[(String, String, serde_json::Value)],
    from_idx: usize,
    to_idx: usize,
    reason: &str,
) {
    for (id, _, _) in tool_uses
        .iter()
        .skip(from_idx)
        .take(to_idx.saturating_sub(from_idx))
    {
        insert_synthetic(agent, agent.messages.len(), id, reason);
    }
}

#[derive(Default)]
pub(crate) struct PendingToolCall {
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) arguments: String,
    pub(crate) thought_signature: Option<String>,

    pub(crate) started: bool,
}

impl PendingToolCall {
    pub(crate) fn parsed_args(&self) -> (serde_json::Value, bool) {
        if self.arguments.is_empty() {
            return (serde_json::Value::Null, true);
        }
        let mut parsed = serde_json::from_str(&self.arguments)
            .or_else(|_| serde_json::from_str(&escape_raw_controls(&self.arguments)));
        if parsed.is_err() {
            let trimmed = self.arguments.trim();
            if trimmed.starts_with('{') && !trimmed.ends_with('}') {
                let closed = format!("{trimmed}}}");
                if let Ok(v) = serde_json::from_str(&closed)
                    .or_else(|_| serde_json::from_str(&escape_raw_controls(&closed)))
                {
                    log::warn!(target: "gray_agent", "repaired malformed tool-call arguments");
                    parsed = Ok(v);
                }
            }
        }
        match parsed {
            Ok(serde_json::Value::String(inner)) => {
                match serde_json::from_str::<serde_json::Value>(&inner) {
                    Ok(v) if v.is_object() => (v, true),
                    _ => (serde_json::Value::String(inner), true),
                }
            }
            Ok(v) => (v, true),
            Err(_) => (serde_json::Value::Object(Default::default()), false),
        }
    }
}

pub(crate) fn malformed_arguments_message(
    tools: &[crate::message::ToolDef],
    name: &str,
    cut_off: bool,
) -> String {
    let required: Vec<String> = tools
        .iter()
        .find(|t| t.name == name)
        .and_then(|t| t.parameters.get("required"))
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let required = if required.is_empty() {
        "none".to_string()
    } else {
        required.join(", ")
    };
    if cut_off {
        format!(
            "Tool '{name}' was not executed: the response hit the output token limit, so its arguments were cut off and are not valid JSON. Required arguments: {required}. Re-issue the tool call with complete arguments."
        )
    } else {
        format!(
            "Tool '{name}' was not executed: its arguments were not valid JSON or were cut off. Required arguments: {required}. Re-issue the tool call with complete JSON arguments."
        )
    }
}

fn escape_raw_controls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let (mut in_str, mut escaped) = (false, false);
    for c in s.chars() {
        if in_str && !escaped && (c as u32) < 0x20 {
            match c {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => out.push_str(&format!("\\u{:04x}", c as u32)),
            }
            continue;
        }
        out.push(c);
        if escaped {
            escaped = false;
        } else if in_str && c == '\\' {
            escaped = true;
        } else if c == '"' {
            in_str = !in_str;
        }
    }
    out
}
