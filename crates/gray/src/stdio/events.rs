use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde_json::{Value, json};

use gray_core::event::{AgentEvent, Usage};
use gray_core::redaction::redact_for_disclosure;

use super::protocol::Event;
use super::{CURRENT_REQ, CURRENT_SESSION, LAST_USAGE, OUT, SEQ, current_turn_id, lock};

const DETAIL_CAP: usize = 4_000;
const DRAFT_CAP: usize = 128_000;
const DRAFT_EVERY: std::time::Duration = std::time::Duration::from_millis(50);
const OUTPUT_CAP: usize = 8_000;
const LINE_CAP: usize = 300;
const OUTPUT_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

pub(super) const SUMMARY_CAP: usize = 64 * 1024;

pub(crate) fn emit(event: Event, mut row: Value) {
    debug_assert!(event.listed(), "{event:?} missing from Event::ALL");
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let obj = row.as_object_mut().expect("emit takes a JSON object");
    obj.insert("type".into(), json!(event.name()));
    obj.insert("protocol".into(), json!(2));
    obj.insert("seq".into(), json!(seq));
    obj.entry("session_id").or_insert_with(|| {
        lock(&CURRENT_SESSION)
            .clone()
            .map_or(Value::Null, Value::String)
    });
    obj.entry("req")
        .or_insert_with(|| lock(&CURRENT_REQ).clone().unwrap_or(Value::Null));
    obj.entry("turn_id")
        .or_insert_with(|| current_turn_id().map_or(Value::Null, Value::String));
    let _guard = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{row}");
    let _ = out.flush();
}

type Tails = HashMap<String, (crate::composer::LiveToolTail, bool)>;
static TAILS: std::sync::Mutex<Option<Tails>> = std::sync::Mutex::new(None);

fn watch_output(id: &str) {
    let mut held = lock(&TAILS);
    let tails = held.get_or_insert_with(|| {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(OUTPUT_EVERY);
                send_tails();
            }
        });
        Tails::new()
    });
    tails.entry(id.to_string()).or_default();
}

pub(crate) fn feed_output(id: &str, bytes: &[u8]) {
    if let Some((tail, fresh)) = lock(&TAILS).as_mut().and_then(|t| t.get_mut(id)) {
        tail.feed(bytes);
        *fresh = true;
    }
}

fn send_tails() {
    let mut held = lock(&TAILS);
    for (id, (tail, fresh)) in held.iter_mut().flatten() {
        if std::mem::take(fresh) {
            let cut = |line: String| line.chars().take(LINE_CAP).collect::<String>();
            let lines: Vec<String> = tail.rows().into_iter().map(cut).collect();
            emit(Event::ToolOutput, json!({"id": id, "lines": lines}));
        }
    }
}

pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn emit_say(level: &str, text: &str) {
    emit(
        Event::Say,
        json!({"level": level, "text": strip_ansi(text)}),
    );
}

pub(crate) fn emit_say_in_turn(text: &str) {
    emit(
        Event::Say,
        json!({"level": "info", "kind": "in_turn", "text": strip_ansi(text)}),
    );
}

pub(crate) fn emit_say_lines(lines: &[ratatui::text::Line<'static>]) {
    let text = lines
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    emit_say("info", &text);
}

pub(crate) fn emit_say_card(spec: &gray_core::agent::CardSpec, text: &str) {
    emit(
        Event::Say,
        json!({"level": "info", "text": strip_ansi(text), "card": spec}),
    );
}

pub(crate) fn emit_picker(command: &str, argv: &[String], spec: &gray_core::agent::PickerSpec) {
    emit(
        Event::Picker,
        json!({"command": command, "argv": argv, "spec": spec}),
    );
}

pub(crate) fn emit_panel(command: &str, argv: &[String], spec: &gray_core::agent::PanelSpec) {
    emit(
        Event::Panel,
        json!({"command": command, "argv": argv, "spec": spec}),
    );
}

pub(crate) fn emit_ask(ask_id: u64, questions: &[crate::ask::AskQuestion]) {
    emit(
        Event::Ask,
        json!({
            "ask_id": ask_id,
            "questions": questions,
        }),
    );
}

fn whole_lines(text: &str, bytes: usize) -> &str {
    let past = text.as_bytes().get(bytes..).unwrap_or_default();
    let end = past.iter().position(|b| *b == b'\n');
    end.map_or(text, |at| &text[..bytes + at])
}

pub(super) fn disclose(text: &str, cap: usize) -> String {
    let whole = text.len();
    let text = whole_lines(text, cap * 4);
    let cut = text.len() < whole;
    let redaction = redact_for_disclosure(text);
    let text = if redaction.has_secret() {
        redaction.into_text()
    } else {
        text.to_string()
    };
    if cut || text.chars().count() > cap {
        let kept: String = text.chars().take(cap).collect();
        format!("{kept}…[truncated]")
    } else {
        text
    }
}

pub(crate) fn tool_result_view(
    name: &str,
    args: Option<&Value>,
    output: &str,
) -> (String, Option<String>) {
    let plain = crate::tool_fmt::plain_tool_output(name, args, output);
    (
        disclose(&strip_ansi(&plain), OUTPUT_CAP),
        crate::tool_fmt::failed_exit_label(name, output),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn on_agent_event(
    ev: &AgentEvent,
    pending_tools: &mut HashMap<String, crate::repl::session::PendingTool>,
    turn_usage: &mut Option<Usage>,
    model: &str,
    totals: &mut super::SessionTotals,
    turn_start: Instant,
    turn_duration_ms: &mut Option<u64>,
) {
    if !matches!(ev, AgentEvent::Compacted { .. }) {
        super::end_compaction();
    }
    let elapsed_ms = || turn_start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    match ev {
        AgentEvent::Start | AgentEvent::MessageBoundary => {}
        AgentEvent::TextDelta { delta } => {
            emit(Event::Text, json!({"delta": delta}));
        }
        AgentEvent::ThinkingDelta { delta } => {
            emit(Event::Thinking, json!({"delta": delta}));
        }
        AgentEvent::ToolCallStart { id, name } => {
            pending_tools.insert(
                id.clone(),
                crate::repl::session::PendingTool::new(name.clone()),
            );
            emit(Event::ToolStart, json!({"id": id, "name": name}));
        }
        AgentEvent::ToolCallProgress {
            id,
            name,
            args_so_far,
        } => {
            let pending = pending_tools
                .entry(id.clone())
                .or_insert_with(|| crate::repl::session::PendingTool::new(name.clone()));
            let soon = pending.shown.is_some_and(|at| at.elapsed() < DRAFT_EVERY);
            if args_so_far.len() > DETAIL_CAP && soon {
                return;
            }
            pending.shown = Some(Instant::now());
            if name == "bash" {
                watch_output(id);
            }
            emit(
                Event::ToolProgress,
                json!({
                    "id": id,
                    "name": name,
                    "args_so_far": disclose(args_so_far, DRAFT_CAP),
                }),
            );
        }
        AgentEvent::ToolCallEnd { id, args } => {
            watch_output(id);
            let entry = pending_tools
                .entry(id.clone())
                .or_insert_with(|| crate::repl::session::PendingTool::new(""));
            entry.args = Some(args.clone());
            let name = if entry.name.is_empty() {
                "tool".to_string()
            } else {
                entry.name.clone()
            };
            if name == "bash"
                && let Some(note) = args
                    .get("command")
                    .and_then(|c| c.as_str())
                    .and_then(crate::tool_fmt::danger_note)
            {
                emit_say("warn", &format!("\u{26a0} {note}"));
            }
            let (name, args) = super::history::tool_call_view(&name, args);
            emit(
                Event::ToolCall,
                json!({
                    "id": id,
                    "name": name,
                    "args": args,
                }),
            );
        }
        AgentEvent::ToolResult {
            id,
            output,
            is_error,
            images,
            elapsed_ms,
        } => {
            if let Some(tails) = lock(&TAILS).as_mut() {
                tails.remove(id);
            }
            let (name, args) = pending_tools
                .remove(id)
                .map(|p| {
                    let name = if p.name.is_empty() {
                        "tool".to_string()
                    } else {
                        p.name
                    };
                    (name, p.args)
                })
                .unwrap_or_else(|| ("tool".to_string(), None));
            let (name, args) = match &args {
                Some(args) => {
                    let (name, args) = super::history::tool_call_view(&name, args);
                    (name, Some(args))
                }
                None => (name, None),
            };
            let (output, exit) = tool_result_view(&name, args.as_ref(), output);
            emit(
                Event::ToolResult,
                json!({
                    "id": id,
                    "name": name,
                    "args": args,
                    "output": output,
                    "exit": exit,
                    "is_error": is_error,
                    "images": images,
                    "elapsed_ms": elapsed_ms,
                }),
            );
        }
        AgentEvent::StepUsage { usage } => {
            let miss = super::note_cached(usage, model).map(|miss| {
                json!({
                    "tokens": miss.missed_tokens,
                    "cost_usd": miss.missed_cost,
                    "label": miss.label(),
                    "notice": miss.notice(),
                })
            });
            emit(
                Event::Usage,
                json!({
                    "step": true,
                    "cache_miss": miss,
                    "usage": usage,
                    "context_window": crate::setup::resolve_model_context_length(model),
                    "cache_ttl_ms": crate::cache::cache_ttl().as_millis() as u64,
                }),
            );
        }
        AgentEvent::PrefixChanged { cause } => {
            super::note_prefix_change(cause);
            emit(
                Event::Notice,
                json!({"kind": "prefix_changed", "cause": cause}),
            );
        }
        AgentEvent::StreamError { message, details } => {
            emit(
                Event::Say,
                json!({
                    "level": "warn",
                    "kind": "provider_retry",
                    "text": disclose(&crate::repl::format::retry_attempt_text(message), DETAIL_CAP),
                    "details": disclose(&crate::repl::format::plain_provider_detail(details), DETAIL_CAP),
                }),
            );
        }
        AgentEvent::Notice { message } => {
            emit(
                Event::Say,
                json!({
                    "level": "warn",
                    "kind": "notice",
                    "text": disclose(message, DETAIL_CAP),
                }),
            );
        }
        AgentEvent::Steered { text, attachments } => {
            emit(
                Event::Steered,
                json!({
                    "text": disclose(text, DETAIL_CAP),
                    "items": super::history::asked(text, attachments.clone()),
                }),
            );
        }
        AgentEvent::Compacting => super::begin_compaction(),
        AgentEvent::Compacted {
            tokens_before,
            tokens_after,
            messages_before,
            messages_after,
            reason,
            summary,
        } => {
            super::COMPACTING.store(false, Ordering::Relaxed);
            super::forget_cached();
            emit(
                Event::Compacted,
                json!({
                    "tokens_before": tokens_before,
                    "tokens_after": tokens_after,
                    "messages_before": messages_before,
                    "messages_after": messages_after,
                    "reason": reason,
                    "summary": disclose(summary, SUMMARY_CAP),
                }),
            );
        }
        AgentEvent::TurnEnd { usage, stop_reason } => {
            *turn_usage = Some(*usage);
            let ms = elapsed_ms();
            *turn_duration_ms = Some(ms);
            if usage.total() > 0 {
                totals.add(usage, model, Some(ms));
            }
            *lock(&LAST_USAGE) = Some(*usage);
            emit(
                Event::TurnUsage,
                json!({
                    "usage": usage,
                    "stop_reason": stop_reason,
                }),
            );
        }
    }
}
