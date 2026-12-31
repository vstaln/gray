use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::events::tool_result_view;
use crate::composer::transcript::{
    SyntheticNotice, is_command_prompt, is_media_stub_text, media_stub_saved_path, prompt_part,
    split_synthetic_prompt,
};
use crate::config::Config;
use gray_core::{ContentBlock, Role};
use gray_sessions::session_store::{Interrupt, SessionEntry, is_synthetic_user_text};

pub(crate) fn tool_call_view(name: &str, args: &Value) -> (String, Value) {
    if gray_core::kit::is_kit_name(name)
        && let Some((target, inner)) = gray_core::kit::run_request(args)
    {
        return (target, inner);
    }
    (name.to_string(), args.clone())
}

const SAVE_LAG_MS: u64 = 2_000;

fn push_interrupt(stop: &Interrupt, last: u64, out: &mut Vec<Value>) {
    if last + stop.duration_ms + SAVE_LAG_MS < stop.at {
        return;
    }
    match out.last_mut() {
        Some(end) if end["kind"] == "turn_end" => end["interrupted"] = json!(true),
        Some(_) => out.push(json!({
            "kind": "turn_end",
            "duration_ms": stop.duration_ms,
            "interrupted": true,
            "at": stop.at,
        })),
        None => {}
    }
}

pub(crate) fn window_of(key: &str, model: &str) -> Option<usize> {
    if model.is_empty() {
        return crate::setup::catalog::saved_config_locked().window_for(key);
    }
    Some(
        crate::setup::catalog::saved_config_locked()
            .window_for(key)
            .unwrap_or_else(|| crate::setup::model_max_context(model)),
    )
}

#[cfg(unix)]
pub(crate) fn chosen_window(root: &std::path::Path, session: &str) -> Option<usize> {
    let kept = std::fs::read(root.join(format!("{session}.system.json"))).ok()?;
    let kept: Value = serde_json::from_slice(&kept).ok()?;
    let word = |key: &str| kept[key].as_str().unwrap_or_default();
    let model = Some(word("model")).filter(|model| !model.is_empty())?;
    let key = crate::setup::effort_memory_key(word("provider_id"), word("base_url"), model);
    window_of(&key, model)
}

pub(crate) fn saved_limits(config: &Config, entries: &[SessionEntry]) -> Value {
    let saved = crate::setup::saved_config_path()
        .map(|path| crate::setup::load_saved_config_at(&path))
        .unwrap_or_default();
    let ttl = crate::setup::gray_home()
        .ok()
        .and_then(|home| crate::providers::resolve_provider_connection(config, &home))
        .and_then(|p| p.provider.transport.request.cache_ttl_secs)
        .map_or_else(crate::cache::cache_ttl, std::time::Duration::from_secs)
        .as_millis() as u64;
    let left = entries
        .iter()
        .rev()
        .find_map(|e| Some((e.timestamp, e.usage?)))
        .filter(|(_, usage)| usage.reports_cache())
        .and_then(|(at, _)| (at + ttl).checked_sub(gray_core::time::now_millis()))
        .filter(|left| *left > 0);
    json!({
        "context_window": config
            .context_window
            .or_else(|| saved.window_for(&crate::setup::context::limits_key(config))),
        "cache_ttl_ms": ttl,
        "cache_left_ms": left,
    })
}

pub(crate) fn context_used(entries: &[SessionEntry]) -> (usize, bool) {
    let start = entries.iter().rposition(|e| e.compaction_boundary);
    let active = &entries[start.map_or(0, |at| at + 1)..];
    if let Some((idx, tokens)) = active
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, e)| e.context_tokens.filter(|&t| t > 0).map(|t| (i, t)))
    {
        let tail: usize = active[idx + 1..]
            .iter()
            .map(|e| crate::compact::estimate_tokens(&e.message))
            .sum();
        return (tokens.saturating_add(tail), true);
    }
    let estimated = active
        .iter()
        .map(|e| crate::compact::estimate_tokens(&e.message))
        .sum();
    (estimated, false)
}

fn unsaved_reply(before: &[SessionEntry], entries: &[SessionEntry], end: usize) -> Option<usize> {
    let reply = &entries.get(end)?.message;
    let said = reply.text_content();
    let known = |e: &SessionEntry| {
        e.message.role == Role::Assistant && e.message.text_content().trim() == said.trim()
    };
    (reply.role == Role::Assistant && !said.trim().is_empty() && !before.iter().any(known))
        .then_some(end)
}

pub(crate) fn items(entries: &[SessionEntry], interrupts: &[Interrupt]) -> Vec<Value> {
    let mut stops = interrupts.iter().peekable();
    let mut last = 0;
    let mut out: Vec<Value> = Vec::new();
    let mut tools: HashMap<String, usize> = HashMap::new();
    let mut results: Vec<(usize, &str)> = Vec::new();
    let mut answered: HashSet<usize> = HashSet::new();
    let mut prior_images: HashMap<String, String> = HashMap::new();
    let mut replay_end = None;
    let mut unsaved = None;
    let mut boundary = 0;
    let mut since = 0;
    for (index, entry) in entries.iter().enumerate() {
        if entry.compaction_boundary {
            boundary = entry.timestamp;
            replay_end = entry
                .replayed_count
                .map(|count| index.saturating_add(count));
            let kept: Vec<&SessionEntry> = entries[index + 1..]
                .iter()
                .take_while(|e| !e.compaction_boundary)
                .collect();
            let summary = kept
                .iter()
                .find_map(|e| gray_core::agent_compact::summary_in(&e.message));
            let weigh = |e: &SessionEntry| crate::compact::estimate_tokens(&e.message);
            let after: usize = match entry.replayed_count {
                Some(count) => kept.iter().take(count).map(|e| weigh(e)).sum(),
                None => kept
                    .iter()
                    .filter(|e| {
                        e.timestamp <= boundary
                            || gray_core::agent_compact::summary_in(&e.message).is_some()
                    })
                    .map(|e| weigh(e))
                    .sum(),
            };
            let summary = summary.or_else(|| {
                let first = kept.iter().find(|e| e.message.role == Role::User);
                let text = first.filter(|_| after == 0)?.message.text_content();
                is_command_prompt(&text).then(|| prompt_part(&text).to_string())
            });
            out.push(json!({
                "kind": "compacted",
                "tokens_before": entries[since..index].iter().map(weigh).sum::<usize>(),
                "tokens_after": after,
                "summary": summary.map(|s| super::events::disclose(&s, super::events::SUMMARY_CAP)),
                "at": entry.timestamp,
            }));
            let end = replay_end.unwrap_or_else(|| {
                index + kept.iter().take_while(|e| e.timestamp <= boundary).count()
            });
            unsaved = (end > index)
                .then(|| unsaved_reply(&entries[since..index], entries, end))
                .flatten();
            since = index + 1;
            continue;
        }
        if replay_end.map_or(entry.timestamp <= boundary, |end| index <= end)
            && unsaved != Some(index)
        {
            continue;
        }
        let at = entry.timestamp;
        while let Some(stop) = stops.next_if(|stop| stop.at < at) {
            push_interrupt(stop, last, &mut out);
        }
        last = at;
        let mut cancelled = false;
        let msg = &entry.message;
        let mut viewed: Option<usize> = None;
        for block in &msg.content {
            let picture = match block {
                ContentBlock::Image { media_type, data } if viewed.is_some() => {
                    gray_core::paths::materialize_media(media_type, data)
                }
                ContentBlock::Text { text } if viewed.is_some() && is_media_stub_text(text) => {
                    media_stub_saved_path(text)
                }
                _ => None,
            };
            if let Some((i, path)) = viewed.zip(picture) {
                match out[i]["images"].as_array_mut() {
                    Some(images) => images.push(json!(path)),
                    None => out[i]["images"] = json!([path]),
                }
                continue;
            }
            match block {
                ContentBlock::ToolUse { id, name, args, .. } if !tools.contains_key(id) => {
                    let (name, args) = tool_call_view(name, args);
                    tools.insert(id.clone(), out.len());
                    out.push(
                        json!({"kind": "tool", "id": id, "name": name, "args": args, "at": at}),
                    );
                }
                ContentBlock::ToolResult {
                    id,
                    content,
                    is_error,
                    elapsed_ms,
                } => {
                    cancelled = content.starts_with("cancelled by user");
                    viewed = None;
                    let Some(at) = tools.get(id).copied() else {
                        continue;
                    };
                    if !answered.insert(at) {
                        continue;
                    }
                    viewed = Some(at);
                    results.push((at, content));
                    let item = &mut out[at];
                    item["output"] = Value::Null;
                    item["exit"] = Value::Null;
                    item["is_error"] = json!(is_error);
                    item["elapsed_ms"] = json!(elapsed_ms);
                }
                ContentBlock::Thinking { text, .. }
                    if msg.role == Role::Assistant && !text.trim().is_empty() =>
                {
                    out.push(json!({"kind": "thinking", "text": text, "at": at}));
                }
                ContentBlock::Text { text }
                    if msg.role == Role::Assistant
                        && !text.trim().is_empty()
                        && text.trim() != "(empty)" =>
                {
                    out.push(json!({"kind": "text", "text": text, "at": at}));
                }
                _ => {}
            }
        }
        if msg.role == Role::User {
            push_user(msg, at, &mut prior_images, &mut out);
        }
        if let Some(ms) = entry.duration_ms {
            let mut end =
                json!({"kind": "turn_end", "duration_ms": ms, "usage": entry.usage, "at": at});
            if cancelled {
                end["interrupted"] = json!(true);
            }
            out.push(end);
        }
    }
    for stop in stops {
        push_interrupt(stop, last, &mut out);
    }
    let shown = crate::util::spread(&results, |(at, content)| {
        let item = &out[*at];
        let name = item["name"].as_str().unwrap_or("tool");
        tool_result_view(name, Some(&item["args"]), content)
    });
    for ((at, _), (output, exit)) in results.iter().zip(shown) {
        out[*at]["output"] = json!(output);
        out[*at]["exit"] = json!(exit);
    }
    out
}

pub(super) fn user_text(msg: &gray_core::Message) -> Option<String> {
    let mut out = Vec::new();
    let mut prior_images = HashMap::new();
    push_user(msg, 0, &mut prior_images, &mut out);
    let user = out.iter().find(|item| item["kind"] == "user")?;
    user["text"].as_str().map(str::to_string)
}

fn resolve_marker_image(label: &str, prior_images: &HashMap<String, String>) -> Option<String> {
    if let Some(path) = prior_images.get(label) {
        return Some(path.clone());
    }
    if label.is_empty()
        || label == "."
        || label == ".."
        || label.contains('/')
        || label.contains('\\')
    {
        return None;
    }
    let candidate = gray_core::paths::attachments_dir()?.join(label);
    candidate.is_file().then(|| candidate.display().to_string())
}

fn push_user(
    msg: &gray_core::Message,
    at: u64,
    prior_images: &mut HashMap<String, String>,
    out: &mut Vec<Value>,
) {
    let from_tool = msg
        .content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolResult { .. }));
    let mut text = String::new();
    let mut attachments: Vec<String> = Vec::new();
    for block in &msg.content {
        match block {
            ContentBlock::Text { text: t } if is_media_stub_text(t) => {
                if !from_tool && let Some(path) = media_stub_saved_path(t) {
                    attachments.push(path.display().to_string());
                }
            }
            ContentBlock::Text { text: t } => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(t);
            }
            ContentBlock::Image { media_type, data }
            | ContentBlock::Media {
                media_type, data, ..
            } if !from_tool => {
                if let Some(path) = gray_core::paths::materialize_media(media_type, data) {
                    attachments.push(path.display().to_string());
                }
            }
            _ => {}
        }
    }
    if !from_tool {
        let labels: Vec<String> = crate::repl::attachments::attachment_markers(&text)
            .into_iter()
            .filter(|(range, _)| text[range.clone()].starts_with("[image: "))
            .map(|(_, label)| label)
            .collect();
        for (label, path) in labels.iter().zip(attachments.iter()) {
            prior_images.insert(label.clone(), path.clone());
        }
        if attachments.len() < labels.len() {
            for label in &labels[attachments.len()..] {
                if let Some(path) = resolve_marker_image(label, prior_images) {
                    attachments.push(path);
                }
            }
        }
    }
    push_prompt(&text, attachments, msg.injected, at, out);
}

pub(crate) fn asked(text: &str, attachments: Vec<String>) -> Vec<Value> {
    let mut items = Vec::new();
    let at = gray_core::time::now_millis() as u64;
    push_prompt(text, attachments, false, at, &mut items);
    items.retain(|i| i["kind"] != "notice");
    items
}

fn push_prompt(
    text: &str,
    mut attachments: Vec<String>,
    injected: bool,
    at: u64,
    out: &mut Vec<Value>,
) {
    let (visible, notices) = split_synthetic_prompt(text);
    let reports = notices
        .iter()
        .filter(|n| matches!(n, SyntheticNotice::Subagent(_)))
        .count();
    let mut pictures = match visible.trim().is_empty() && reports > 0 {
        true => std::mem::take(&mut attachments),
        false => Vec::new(),
    };
    let relayed = crate::session_send::split_relayed(&visible);
    if !relayed.is_empty() {
        for (from, text) in relayed {
            let kind = match from == crate::session_send::FROM_WINDOW {
                true => "user",
                false => "relay",
            };
            out.push(json!({
                "kind": kind,
                "from": from,
                "text": text,
                "attachments": std::mem::take(&mut attachments),
                "at": at,
            }));
        }
    } else if !injected
        && !is_synthetic_user_text(&visible)
        && !(visible.trim().is_empty() && attachments.is_empty())
    {
        out.push(
            json!({"kind": "user", "text": visible.trim(), "attachments": attachments, "at": at}),
        );
    }
    for notice in notices {
        match notice {
            SyntheticNotice::Dim(line) => {
                out.push(json!({"kind": "notice", "text": line, "at": at}));
            }
            SyntheticNotice::Job(job) => out.push(json!({
                "kind": "report",
                "event": true,
                "name": format!("Background: {}, {}", job.id, job.elapsed),
                "text": format!("{}\n{}", job.outcome, job.log),
                "summary": job.outcome,
                "failed": !matches!(job.outcome.as_str(), "exit 0" | "done"),
                "at": at,
            })),
            SyntheticNotice::Monitor(card) => out.push(json!({
                "kind": "report",
                "event": true,
                "name": card.name,
                "text": match &card.ended {
                    Some(ended) => format!("{}\n{ended}", card.body).trim().to_string(),
                    None => card.body.clone(),
                },
                "summary": card.summary(),
                "failed": card.failed(),
                "at": at,
            })),
            SyntheticNotice::Subagent(card) => out.push(json!({
                "kind": "report",
                "name": card.name.strip_prefix("subagent/").unwrap_or(&card.name),
                "text": card.body,
                "failed": card.failed,
                "elapsed_ms": card.elapsed_ms,
                "attachments": std::mem::take(&mut pictures),
                "at": at,
            })),
        }
    }
}
