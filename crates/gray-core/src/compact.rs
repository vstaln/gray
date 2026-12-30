use crate::agent::Agent;
use crate::message::{ContentBlock, Message, Role};
use crate::own_messages::OWN_MESSAGE_MAX_TOKENS;

pub(crate) fn block_tokens(b: &ContentBlock) -> usize {
    match b {
        ContentBlock::Text { text } => text.len() / 4,
        ContentBlock::Image { data, .. } => image_block_tokens(data.len()),

        ContentBlock::Media { data, .. } => image_block_tokens(data.len()),
        ContentBlock::ToolResult { content, .. } => content.len() / 4,
        ContentBlock::StructuredInput {
            protocol,
            version,
            kind,
            payload,
        } => format!("{protocol}{version}{kind}{payload}").len() / 4,
        ContentBlock::ToolUse { name, args, .. } => format!("{name}{args}").len() / 4,
        ContentBlock::Thinking {
            text,
            encrypted_content,
            ..
        } => match encrypted_content {
            Some(blob) => (text.len() + blob.len()) / 4,
            None => text.len() / 4,
        },
    }
}

pub(crate) fn image_block_tokens(base64_len: usize) -> usize {
    (base64_len.saturating_mul(3) / 4 / 4).clamp(1_000, 4_096)
}

pub(crate) const SUMMARY_ENVELOPE_PREFIX: &str =
    "The conversation history before this point was compacted into the following summary:";

pub(crate) const COMPACTION_TRIGGER: &str = "Write a checkpoint of this conversation so far so the work can continue from it alone. No tool calls. Use these sections and skip any that would be empty:

## Goal
What the user wants. Keep every instruction, constraint and preference the user stated, in their words where the wording matters.

## Progress
Done (and how it was verified), in progress, blocked.

## Decisions
What was decided and why, including approaches tried and rejected.

## Files
Paths read and paths changed, with what changed.

## Context
Code paths, APIs, invariants, hazards and other technical details needed to continue without re-reading the repo.

## Details
Exact commands, error messages, values, identifiers and URLs still needed, copied verbatim.

## Next
The concrete next step.

If the conversation already holds an earlier summary, carry its still-relevant content forward into these sections instead of dropping it. Be concise: keep what is needed to continue and nothing else.";

pub(crate) const CONTINUE_TAIL: &str =
    "Continue the pending user request using the retained context and summary.";

pub(crate) fn trigger_message(instructions: Option<&str>) -> Message {
    trigger_message_with(instructions, None)
}

pub(crate) fn trigger_message_with(instructions: Option<&str>, records: Option<&str>) -> Message {
    let mut trigger = COMPACTION_TRIGGER.to_string();
    if let Some(index) = records.map(str::trim).filter(|s| !s.is_empty()) {
        trigger.push_str(&format!(
            "\n\n<records>\nThese ids name the turns (M#), tool calls (T#) and earlier checkpoints (L#) this checkpoint replaces; their user messages and final replies are kept word for word next to it. Cite the ids next to the facts they support. Exact values (paths, `code`, versions, numbers) are checked against the records, and what cannot be confirmed is tagged for re-checking.\n{index}\n</records>"
        ));
    }
    if let Some(instructions) = instructions.map(str::trim).filter(|s| !s.is_empty()) {
        trigger.push_str(&format!(
            "\n\n<user-instructions>\nThe user provided these instructions for this summary. Follow them with high priority:\n{instructions}\n</user-instructions>"
        ));
    }
    Message::user_injected(trigger)
}

pub(crate) fn shared_prefix_compaction_messages(
    agent: &Agent,
    history: &[Message],
    instructions: Option<&str>,
) -> Option<Vec<Message>> {
    if media_over_budget(history) {
        return None;
    }
    let fp = agent.prefix_guard.last()?;
    let mut messages = history.to_vec();
    let tail = Message::user_injected(CONTINUE_TAIL);
    if let Some(i) = (0..fp.message_count()).find(|&i| {
        messages.get(i).map(crate::prefix_guard::message_digest) != fp.message_digest_at(i)
    }) && fp.message_digest_at(i) == Some(crate::prefix_guard::message_digest(&tail))
    {
        messages.insert(i, tail);
    }
    if messages.len() < fp.message_count() {
        return None;
    }
    messages.push(trigger_message(instructions));
    let system = agent.system_text();
    fp.shared_prefix_ok(
        agent.provider.model_id(),
        (!system.is_empty()).then_some(system),
        &agent.request_tools(),
        &messages,
    )
    .then_some(messages)
}

pub(crate) const RETAINED_MESSAGE_TOKEN_BUDGET: usize = 20_000;

pub(crate) const MAX_RETAINED_AGENT_MESSAGE_TOKENS: i64 = 10_000;

const TRUNCATION_MARKER: &str = "[…truncated…]";

pub(crate) const ARC_STUB_MIN_BYTES: usize = 8_192;

fn shown_path(path: &std::path::Path) -> String {
    crate::paths::user_home()
        .and_then(|home| crate::paths::tilde(path, &home))
        .unwrap_or_else(|| path.display().to_string())
}

const ENDING_LINES: usize = 3;

const ENDING_BYTES: usize = 300;

fn ending_lines(body: &str) -> Option<String> {
    let mut lines: Vec<&str> = Vec::new();
    for line in body.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        lines.push(line);
        if lines.len() == ENDING_LINES {
            break;
        }
    }
    lines.reverse();
    if lines.is_empty() {
        return None;
    }
    let joined = lines.join("\n");
    if joined.len() <= ENDING_BYTES {
        return Some(joined);
    }
    let start = joined.ceil_char_boundary(joined.len() - ENDING_BYTES);
    Some(joined[start..].to_string())
}

pub(crate) fn tool_result_stub(id: &str, content: &str, session_id: Option<&str>) -> String {
    let bytes = content.len();
    let lines = content.lines().count();
    let shown = crate::spill::strip_footer(content);
    let shown = shown
        .rfind("\nRead more: ")
        .map_or(shown, |at| &shown[..at]);
    let ending = ending_lines(shown);
    let mut stub = match crate::spill::dir() {
        Some(dir) => {
            let handle = match crate::spill::footer_handle(content) {
                Some(handle) => handle.to_string(),
                None => {
                    let handle = crate::spill::handle_for(content);
                    if crate::spill::path(&handle).is_err() {
                        crate::spill::store(content);
                    }
                    handle
                }
            };
            let session = match session_id {
                Some(sid) => crate::paths::gray_home()
                    .map(|home| home.join("sessions").join(format!("{sid}.jsonl")))
                    .map(|path| shown_path(&path))
                    .unwrap_or_else(|| format!("~/.gray/sessions/{sid}.jsonl")),
                None => "the session transcript".to_string(),
            };
            format!(
                "[tool output elided from context ({bytes} bytes, {lines} lines). Do not repeat the call; read it back with: gray spill head {handle} · gray spill tail {handle} · gray spill slice {handle} <line> · gray spill grep {handle} <pattern>. Full text: {}/{handle}.txt. If that file has been evicted, the result is in {session} under id {id}.",
                shown_path(&dir)
            )
        }
        None => {
            let file = match session_id {
                Some(sid) => format!("~/.gray/sessions/{sid}.jsonl"),
                None => "this session's file under ~/.gray/sessions/".to_string(),
            };
            format!(
                "[tool output elided from context ({bytes} bytes). The full output survives in the session transcript; recover it with: grep '{id}' {file}."
            )
        }
    };
    if let Some(ending) = ending {
        stub.push_str(" It ended with:\n");
        stub.push_str(&ending);
    }
    stub.push(']');
    stub
}

fn has_stubbable_result(group: &[Message]) -> bool {
    group
        .iter()
        .flat_map(|m| &m.content)
        .any(|b| matches!(b, ContentBlock::ToolResult { content, .. } if content.len() >= ARC_STUB_MIN_BYTES))
}

fn stub_large_tool_results(group: &mut [Message], session_id: Option<&str>) {
    for m in group.iter_mut() {
        for b in m.content.iter_mut() {
            if let ContentBlock::ToolResult { id, content, .. } = b
                && content.len() >= ARC_STUB_MIN_BYTES
            {
                let stub = tool_result_stub(id, content, session_id);
                *content = stub;
            }
        }
    }
}

const RECENT_IMAGE_GROUPS: usize = 2;

const IMAGE_STUB_MIN_BYTES: usize = 8 * 1024;

fn media_bytes(b: &ContentBlock) -> Option<usize> {
    match b {
        ContentBlock::Image { data, .. } | ContentBlock::Media { data, .. } => Some(data.len()),
        _ => None,
    }
}

fn drop_media_block(b: &mut ContentBlock) {
    if let ContentBlock::Image { media_type, data }
    | ContentBlock::Media {
        media_type, data, ..
    } = b
    {
        let bytes = data.len();
        let stub = match crate::paths::materialize_media(media_type, data) {
            Some(path) => format!(
                "[{media_type} elided from context ({bytes} bytes) to stay under the provider's per-request media limit. Saved to {}; read it to re-view]",
                path.display()
            ),
            None => format!(
                "[{media_type} elided from context ({bytes} bytes) to stay under the provider's per-request media limit. View the source file again if you still need it]"
            ),
        };
        *b = ContentBlock::text(stub);
    }
}

fn stub_large_media(group: &mut [Message]) {
    stub_media(group, IMAGE_STUB_MIN_BYTES);
}

pub(crate) fn stub_media(group: &mut [Message], min_bytes: usize) {
    for m in group.iter_mut() {
        for b in m.content.iter_mut() {
            let (media_type, data) = match b {
                ContentBlock::Image { media_type, data }
                | ContentBlock::Media {
                    media_type, data, ..
                } if data.len() >= min_bytes => (media_type.clone(), data.clone()),
                _ => continue,
            };
            let bytes = data.len();
            *b = match crate::paths::materialize_media(&media_type, &data) {
                Some(path) => ContentBlock::text(format!(
                    "[{media_type} elided from context ({bytes} bytes). Saved to {}; read it to re-view]",
                    path.display()
                )),
                None => ContentBlock::text(format!(
                    "[{media_type} elided from context ({bytes} bytes). The original survives in the session transcript and source file]"
                )),
            };
        }
    }
}

pub(crate) fn stub_all_media(messages: &mut [Message]) -> usize {
    let mut stubbed = 0;
    for b in messages.iter_mut().flat_map(|m| m.content.iter_mut()) {
        if media_bytes(b).is_some() {
            drop_media_block(b);
            stubbed += 1;
        }
    }
    stubbed
}

pub(crate) const MEDIA_PAYLOAD_MAX_BYTES: usize = 20_000_000;
pub(crate) const MEDIA_PAYLOAD_KEEP_BYTES: usize = 10_000_000;
pub(crate) const MEDIA_PAYLOAD_MAX_COUNT: usize = 80;
pub(crate) const MEDIA_PAYLOAD_KEEP_COUNT: usize = 40;

pub(crate) fn media_over_budget(messages: &[Message]) -> bool {
    let (count, bytes) = messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(media_bytes)
        .fold((0, 0), |(count, bytes), n| (count + 1, bytes + n));
    count > MEDIA_PAYLOAD_MAX_COUNT || bytes > MEDIA_PAYLOAD_MAX_BYTES
}

pub(crate) fn elide_media_over_payload_budget(messages: &mut [Message]) -> usize {
    if !media_over_budget(messages) {
        return 0;
    }
    let (mut kept, mut kept_bytes, mut elided) = (0, 0, 0);
    let mut full = false;
    for b in messages
        .iter_mut()
        .rev()
        .flat_map(|m| m.content.iter_mut().rev())
    {
        let Some(n) = media_bytes(b) else { continue };
        full =
            full || kept == MEDIA_PAYLOAD_KEEP_COUNT || kept_bytes + n > MEDIA_PAYLOAD_KEEP_BYTES;
        if full {
            drop_media_block(b);
            elided += 1;
        } else {
            kept += 1;
            kept_bytes += n;
        }
    }
    elided
}

pub(crate) fn build_retained_with_session(
    messages: &[Message],
    budget: usize,
    session_id: Option<&str>,
) -> Vec<Message> {
    let mut kept_reversed: Vec<Vec<Message>> = Vec::new();
    let mut remaining = budget;
    for group in atomic_groups(messages).into_iter().rev() {
        if remaining == 0 {
            continue;
        }

        let mut stubbed_group: Vec<Message>;
        let group: &[Message] = if group_is_retained(group) {
            group
        } else if group.iter().any(is_tool_use_only) && has_stubbable_result(group) {
            stubbed_group = group.to_vec();
            stub_large_tool_results(&mut stubbed_group, session_id);
            &stubbed_group
        } else {
            let cap = remaining.min(MAX_RETAINED_AGENT_MESSAGE_TOKENS as usize);
            if let Some(truncated) = truncate_group_to_budget(group, cap, session_id) {
                remaining = remaining.saturating_sub(group_tokens(&truncated).max(1));
                kept_reversed.push(truncated);
            }
            continue;
        };
        let cost = group_tokens(group).max(1);
        let own = cost <= OWN_MESSAGE_MAX_TOKENS
            && matches!(group, [m] if crate::own_messages::is_own(m));
        if cost <= remaining || own {
            remaining = remaining.saturating_sub(cost);
            kept_reversed.push(group.to_vec());
        } else if let Some(truncated) = truncate_group_to_budget(group, remaining, session_id) {
            kept_reversed.push(truncated);
            remaining = 0;
        }
    }

    for group in kept_reversed.iter_mut().skip(RECENT_IMAGE_GROUPS) {
        stub_large_media(group);
    }
    kept_reversed.into_iter().rev().flatten().collect()
}

pub fn price_cliff_ceiling(cliff: usize, reserve: usize) -> Option<usize> {
    cliff
        .checked_sub((cliff / 10).max(reserve))
        .filter(|ceiling| *ceiling > 0)
}

pub(crate) const PRICE_CLIFF_KEEP_DIVISOR: usize = 4;

pub(crate) fn atomic_groups(messages: &[Message]) -> Vec<&[Message]> {
    let mut groups = Vec::new();
    let mut i = 0;
    while i < messages.len() {
        if messages[i].role == Role::Assistant && tool_use_ids(&messages[i]).next().is_some() {
            let mut j = i + 1;
            while j < messages.len()
                && messages[j].role == Role::User
                && tool_ids_intersect(&messages[i], &messages[j])
            {
                j += 1;
            }
            if j > i + 1 {
                groups.push(&messages[i..j]);
                i = j;
                continue;
            }
        }
        groups.push(&messages[i..i + 1]);
        i += 1;
    }
    groups
}

fn tool_use_ids(m: &Message) -> impl Iterator<Item = &str> {
    m.content.iter().filter_map(|b| match b {
        ContentBlock::ToolUse { id, .. } => Some(id.as_str()),
        _ => None,
    })
}

fn tool_ids_intersect(assistant: &Message, user: &Message) -> bool {
    tool_use_ids(assistant).any(|id| {
        user.content.iter().any(|b| match b {
            ContentBlock::ToolResult { id: result_id, .. } => result_id == id,
            _ => false,
        })
    })
}

fn has_text(m: &Message) -> bool {
    m.content.iter().any(|b| match b {
        ContentBlock::Text { text } => !text.is_empty(),
        _ => false,
    })
}

fn is_tool_use_only(m: &Message) -> bool {
    m.role == Role::Assistant && tool_use_ids(m).next().is_some() && !has_text(m)
}

fn group_tokens(group: &[Message]) -> usize {
    crate::agent_compact::est_tokens(group)
}

fn group_is_retained(group: &[Message]) -> bool {
    if group.iter().any(is_tool_use_only) {
        return false;
    }
    if group
        .iter()
        .any(|m| matches!(m.role, Role::User | Role::System))
    {
        return true;
    }
    i64::try_from(group_tokens(group)).unwrap_or(i64::MAX) <= MAX_RETAINED_AGENT_MESSAGE_TOKENS
}

fn truncate_group_to_budget(
    group: &[Message],
    budget: usize,
    session_id: Option<&str>,
) -> Option<Vec<Message>> {
    if let Some(fitted) = fit_group_to_budget(group, budget) {
        return Some(fitted);
    }
    if has_stubbable_result(group) {
        let mut stubbed = group.to_vec();
        stub_large_tool_results(&mut stubbed, session_id);
        return fit_group_to_budget(&stubbed, budget);
    }
    None
}

fn fit_group_to_budget(group: &[Message], budget: usize) -> Option<Vec<Message>> {
    let fixed: usize = group
        .iter()
        .flat_map(|m| m.content.iter())
        .map(|b| match b {
            ContentBlock::Text { .. } | ContentBlock::Image { .. } | ContentBlock::Media { .. } => {
                0
            }
            ContentBlock::Thinking {
                encrypted_content, ..
            } => encrypted_content.as_deref().map_or(0, |e| e.len() / 4),
            _ => block_tokens(b),
        })
        .sum();
    if fixed > budget {
        return None;
    }
    let mut out = group.to_vec();
    let mut remaining = budget - fixed;
    let mut retained_billable = false;
    for msg in out.iter_mut().rev() {
        for block in msg.content.iter_mut().rev() {
            match block {
                ContentBlock::Image { data, .. } | ContentBlock::Media { data, .. } => {
                    let price = image_block_tokens(data.len());
                    if price <= remaining {
                        remaining -= price;
                        retained_billable = true;
                    } else {
                        data.clear();
                    }
                }
                ContentBlock::Text { text } | ContentBlock::Thinking { text, .. } => {
                    if text.is_empty() {
                        continue;
                    }
                    if remaining == 0 {
                        text.clear();
                    } else if text.len() / 4 <= remaining {
                        remaining -= text.len() / 4;
                        retained_billable = true;
                    } else {
                        *text = truncate_text_to_budget(text, remaining);
                        remaining = 0;
                        retained_billable = true;
                    }
                }
                _ => {}
            }
        }
        msg.content.retain(|b| match b {
            ContentBlock::Text { text } => !text.is_empty(),
            ContentBlock::Thinking {
                text,
                encrypted_content,
                item_id,
                ..
            } => !text.is_empty() || encrypted_content.is_some() || item_id.is_some(),
            ContentBlock::Image { data, .. } | ContentBlock::Media { data, .. } => !data.is_empty(),
            _ => true,
        });
    }
    let has_tools = out.iter().flat_map(|m| &m.content).any(|b| {
        matches!(
            b,
            ContentBlock::ToolUse { .. } | ContentBlock::ToolResult { .. }
        )
    });
    (retained_billable || has_tools).then_some(out)
}

pub(crate) fn truncate_text_to_budget(text: &str, max_tokens: usize) -> String {
    if text.len() / 4 <= max_tokens {
        return text.to_string();
    }
    let usable = max_tokens
        .saturating_mul(4)
        .saturating_sub(TRUNCATION_MARKER.len());
    let (head, tail) = split_head_tail(text, usable);
    format!("{head}{TRUNCATION_MARKER}{tail}")
}

fn clip(text: &mut String, most: usize) -> usize {
    if text.len() <= most + most / 4 {
        return 0;
    }
    let (head, tail) = split_head_tail(text, most);
    let cut = text.len() - head.len() - tail.len();
    *text = format!("{head}\n[… {cut} bytes omitted …]\n{tail}");
    1
}

fn clip_args(value: &mut serde_json::Value, most: usize) -> usize {
    match value {
        serde_json::Value::String(text) => clip(text, most),
        serde_json::Value::Array(items) => items.iter_mut().map(|v| clip_args(v, most)).sum(),
        serde_json::Value::Object(map) => map.values_mut().map(|v| clip_args(v, most)).sum(),
        _ => 0,
    }
}

pub(crate) fn clip_long_text(messages: &mut [Message], most: usize) -> usize {
    messages
        .iter_mut()
        .flat_map(|m| &mut m.content)
        .map(|block| match block {
            ContentBlock::Text { text } => clip(text, most),
            ContentBlock::ToolResult { content, .. } => clip(content, most),
            ContentBlock::ToolUse { args, .. } => clip_args(args, most),
            _ => 0,
        })
        .sum()
}

pub(crate) fn split_head_tail(s: &str, usable: usize) -> (&str, &str) {
    let right = usable - usable / 2;
    let head_end = s.floor_char_boundary((usable / 2).min(s.len()));
    let tail_start = s.ceil_char_boundary(s.len().saturating_sub(right));
    let tail_start = tail_start.max(head_end);
    (&s[..head_end], &s[tail_start..])
}

pub(crate) fn anchor_message(messages: &[Message]) -> Option<Message> {
    let first = messages.first()?;
    if first.role != Role::User
        || crate::own_messages::is_carrier(first)
        || crate::records::is_summary(first)
    {
        return None;
    }

    let mut anchor = first.clone();
    stub_large_media(std::slice::from_mut(&mut anchor));
    Some(anchor)
}
