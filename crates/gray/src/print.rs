use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use gray_core::agent::{Agent, ToolContext};
use gray_core::event::AgentEvent;
use gray_core::input::{InputEnvelope, InputError};
use gray_core::message::Message;
use gray_core::redaction::{redact_for_disclosure, redact_message};
use gray_sessions::session_store::{JsonlSessionStore, SessionId, SessionMeta};

use crate::build_agent_plain;
use crate::config::Config;
use crate::text_width::fit_chars;

use gray_core::time::now_millis;

#[derive(Debug, Clone, Default)]
pub struct ActiveToolCall {
    pub name: String,
    pub args: Option<serde_json::Value>,

    pub label: Option<String>,

    pub preview: Option<String>,
}

struct ElapsedNote {
    limit_secs: Option<u64>,
    shown_mins: std::sync::atomic::AtomicU64,
}

#[async_trait::async_trait]
impl gray_core::agent::PluginHooks for ElapsedNote {
    async fn tool_after(
        &self,
        name: &str,
        output: &gray_core::agent::ToolOutput,
    ) -> Option<gray_core::agent::ToolOutput> {
        let mins = crate::turn_caps::process_start().elapsed().as_secs() / 60;
        if name != "bash"
            || self
                .shown_mins
                .swap(mins, std::sync::atomic::Ordering::Relaxed)
                == mins
        {
            return None;
        }
        let limit = self
            .limit_secs
            .map(|secs| format!(" of {}", secs.div_ceil(60)))
            .unwrap_or_default();
        let mut noted = output.clone();
        noted
            .content
            .push_str(&format!("\n[{mins}{limit} min elapsed]"));
        Some(noted)
    }
}

fn sgr(open: &str, text: impl std::fmt::Display) -> String {
    static ANSI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ANSI.get_or_init(|| {
        use std::io::IsTerminal as _;
        std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
    });
    if on {
        format!("{open}{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn meta<W: Write>(w: &mut W, text: String) -> std::io::Result<()> {
    use std::io::IsTerminal as _;
    if std::io::stdout().is_terminal() {
        writeln!(w, "\n{}", sgr("\x1b[2m", text))
    } else {
        eprintln!("{text}");
        Ok(())
    }
}

static THINKING_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn close_thinking<W: Write>(w: &mut W) -> std::io::Result<()> {
    use std::io::IsTerminal as _;
    if !THINKING_OPEN.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    if std::io::stdout().is_terminal() {
        write!(w, "\n\n")
    } else {
        eprintln!();
        Ok(())
    }
}

pub fn render_event_with_context<W: Write>(
    w: &mut W,
    event: &AgentEvent,
    cwd: Option<&Path>,
    in_flight: &mut HashMap<String, ActiveToolCall>,
    tool_labels: &HashMap<String, String>,
    tool_previews: &HashMap<String, String>,
) -> std::io::Result<()> {
    match event {
        AgentEvent::Start => Ok(()),
        AgentEvent::TextDelta { delta } => {
            close_thinking(w)?;
            write!(w, "{delta}")?;
            w.flush()
        }
        AgentEvent::ThinkingDelta { delta } => {
            use std::io::IsTerminal as _;
            THINKING_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
            if std::io::stdout().is_terminal() {
                write!(w, "{}", sgr("\x1b[2m\x1b[3m", delta))?;
                w.flush()
            } else {
                eprint!("{delta}");
                Ok(())
            }
        }
        AgentEvent::ToolCallStart { id, name } => {
            close_thinking(w)?;
            in_flight.insert(
                id.clone(),
                ActiveToolCall {
                    label: tool_labels.get(name).cloned(),
                    preview: tool_previews.get(name).cloned(),
                    name: name.clone(),
                    args: None,
                },
            );
            Ok(())
        }
        AgentEvent::ToolCallProgress { id, name, .. } => {
            let label = tool_labels.get(name).cloned();
            let preview = tool_previews.get(name).cloned();
            in_flight.entry(id.clone()).or_insert(ActiveToolCall {
                name: name.clone(),
                args: None,
                label,
                preview,
            });
            Ok(())
        }
        AgentEvent::ToolCallEnd { id, args } => {
            let entry = in_flight.entry(id.clone()).or_insert_with(|| {
                let label = args
                    .get("label")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string);
                ActiveToolCall {
                    name: "tool".to_string(),
                    args: None,
                    label,
                    preview: None,
                }
            });
            entry.args = Some(args.clone());
            if entry.name.is_empty() {
                entry.name = "tool".to_string();
            }
            let name = entry.name.as_str();
            let owned;
            let args = match entry.label.as_deref() {
                Some(label) => {
                    owned = crate::tool_fmt::with_tool_label(args, Some(label));
                    &owned
                }
                None => args,
            };

            let preview_path = entry
                .preview
                .as_deref()
                .or_else(|| tool_previews.get(name).map(String::as_str));
            writeln!(
                w,
                "\n{}",
                crate::tool_fmt::format_tool_call_lines_plain(name, args, cwd, preview_path)
            )?;
            w.flush()
        }
        AgentEvent::ToolResult {
            id,
            output,
            is_error,
            ..
        } => {
            let tool = in_flight.remove(id).unwrap_or_default();
            let name = if tool.name.is_empty() {
                "tool"
            } else {
                tool.name.as_str()
            };
            let owned;
            let args = match tool.label.as_deref() {
                Some(label) => match tool.args.as_ref() {
                    Some(a) => {
                        owned = crate::tool_fmt::with_tool_label(a, Some(label));
                        Some(&owned)
                    }
                    None => None,
                },
                None => tool.args.as_ref(),
            };
            let res = crate::tool_fmt::format_tool_result_plain_with_context(
                name, args, output, *is_error, cwd,
            );
            if !res.is_empty() {
                write!(w, "{res}")?;
            }
            w.flush()
        }
        AgentEvent::StepUsage { .. }
        | AgentEvent::PrefixChanged { .. }
        | AgentEvent::Compacting => Ok(()),

        AgentEvent::Notice { message } => {
            meta(w, format!("\u{26a0} {}", scrub_error_text(message)))?;
            w.flush()
        }

        AgentEvent::Compacted {
            tokens_before,
            tokens_after,
            messages_before,
            messages_after,
            reason,
            ..
        } => {
            meta(
                w,
                format!(
                    "\u{21bb} compacted {} \u{2192} {} tok ({} \u{2192} {} messages){}",
                    crate::repl::fmt_usage(*tokens_before),
                    crate::repl::fmt_usage(*tokens_after),
                    messages_before,
                    messages_after,
                    crate::compact::compact_reason_note(*reason),
                ),
            )?;
            w.flush()
        }

        AgentEvent::StreamError { message, details } => {
            let message = scrub_error_text(message);
            let details = scrub_error_text(details);
            if details.is_empty() {
                meta(w, format!("⚠ {message}"))?;
            } else {
                meta(w, format!("⚠ {message}\n  {details}"))?;
            }
            w.flush()
        }

        AgentEvent::MessageBoundary => {
            write!(w, "\n\n")?;
            w.flush()
        }
        AgentEvent::Steered { .. } => Ok(()),
        AgentEvent::TurnEnd { usage, .. } => {
            if usage.total() > 0 {
                meta(
                    w,
                    format!(
                        "{} {} tok",
                        crate::tui::glyph("\u{2b22}", "#"),
                        crate::repl::fmt_usage(usage.total())
                    ),
                )?;
            }
            if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                writeln!(w)?;
            }
            w.flush()
        }
    }
}

pub use crate::print_meter::PrintLimits;

pub async fn run_print_mode_with_session(
    config: &Config,
    prompt: &str,
    session: Option<&str>,
    continue_last: bool,
    limits: PrintLimits,
) -> anyhow::Result<()> {
    run_metered(
        config,
        Some(prompt),
        Message::user(prompt),
        session,
        continue_last,
        limits,
        None,
    )
    .await
}

async fn run_metered(
    config: &Config,
    prompt: Option<&str>,
    user_message: Message,
    session: Option<&str>,
    continue_last: bool,
    limits: PrintLimits,
    mut output: Option<&mut JsonOutput>,
) -> anyhow::Result<()> {
    let meter = crate::print_meter::Meter::new(
        limits,
        config.model.as_deref(),
        config.max_cost_micros,
        config.max_wall_secs,
    )?;
    if let Some(out) = output.as_deref_mut() {
        out.meter = Some(meter.clone());
    }
    run_print_inner(
        config,
        prompt,
        user_message,
        session,
        continue_last,
        output,
        Some(&meter),
    )
    .await
}

pub async fn run_print_mode_json(
    config: &Config,
    prompt: &str,
    session: Option<&str>,
    continue_last: bool,
    limits: PrintLimits,
) -> anyhow::Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let inline = crate::repl::attachments::extract_inline_image_paths(prompt, &cwd);
    let msg = crate::repl::build_user_message_with_attachments(prompt, &inline);
    run_print_mode_json_message(config, msg, session, continue_last, limits).await
}

pub async fn run_print_mode_json_input(
    config: &Config,
    input: &InputEnvelope,
    session: Option<&str>,
    continue_last: bool,
    limits: PrintLimits,
) -> anyhow::Result<()> {
    run_print_mode_json_message(
        config,
        Message::structured_input(input.clone()),
        session,
        continue_last,
        limits,
    )
    .await
}

async fn run_print_mode_json_message(
    config: &Config,
    user_message: Message,
    session: Option<&str>,
    continue_last: bool,
    limits: PrintLimits,
) -> anyhow::Result<()> {
    let mut output = JsonOutput {
        turn_id: uuid::Uuid::new_v4().to_string(),
        session_id: None,
        text: String::new(),
        usage: gray_core::event::Usage::default(),
        meter: None,
        tools: HashMap::new(),
        thinking: String::new(),
        show_reasoning: config.show_reasoning.unwrap_or(true),
        stream_text: stream_text_enabled(),
        segment: TextSegment::default(),
        labels: HashMap::new(),
        previews: HashMap::new(),
    };
    let result = run_metered(
        config,
        None,
        user_message,
        session,
        continue_last,
        limits,
        Some(&mut output),
    )
    .await;

    for row in output.take_text(true) {
        output.write(row)?;
    }
    let mut row = match &result {
        Ok(()) => serde_json::json!({"type": "result", "text": output.text, "usage": output.usage}),
        Err(error) => {
            let failure = PrintFailure::of(error);
            let mut row = serde_json::json!({"type": "error", "code": failure.code,
                "retryable": failure.retryable, "message": failure.message()});
            if let Some(hint) = failure.hint {
                row["hint"] = hint.into();
            }

            if let Some(gray_sessions::session_store::SessionError::Locked { pid, .. }) =
                error.downcast_ref::<gray_sessions::session_store::SessionError>()
            {
                row["message"] = error.to_string().into();
                if let Some(pid) = pid {
                    row["lockHolderPid"] = (*pid).into();
                }
            }

            let detail = scrub_error_text(&format!("{error:#}"));
            if !detail.is_empty() && row["message"] != detail {
                row["detail"] = detail.into();
            }
            row
        }
    };
    if let Some(meter) = &output.meter {
        row["accounting"] = serde_json::to_value(meter.snapshot())?;
    }
    output.write(row)?;
    match result {
        Ok(()) => Ok(()),
        Err(error) => Err(PrintFailure::of(&error).into()),
    }
}

pub fn write_structured_input_error(error: &InputError) {
    let row = serde_json::json!({
        "protocol": 1,
        "type": "error",
        "code": "invalid_input",
        "retryable": false,
        "message": error.to_string(),
    });
    println!("{row}");
}

pub const EXIT_TURN_FAILED: i32 = 1;
pub const EXIT_INFRA: i32 = 3;

#[derive(Debug)]
pub struct SavedPrintFailure(String);

impl std::fmt::Display for SavedPrintFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SavedPrintFailure {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintFailure {
    pub code: &'static str,
    pub retryable: bool,
    pub exit: i32,
    pub hint: Option<&'static str>,
    pub detail: Option<String>,
}

impl PrintFailure {
    pub fn of(error: &anyhow::Error) -> Self {
        if matches!(
            error.downcast_ref::<gray_sessions::session_store::SessionError>(),
            Some(gray_sessions::session_store::SessionError::Locked { .. })
        ) {
            return Self {
                code: "session_locked",
                retryable: true,
                exit: EXIT_INFRA,
                hint: Self::hint_for("session_locked"),
                detail: None,
            };
        }
        let Some(core) = error.downcast_ref::<gray_core::error::CoreError>() else {
            return Self {
                code: "turn_failed",
                retryable: false,
                exit: EXIT_TURN_FAILED,
                hint: None,
                detail: Self::detail_of(error),
            };
        };
        let detail = Self::detail_of(error);
        if core.code() == "auth_failed"
            && let Some(prompt) = detail
                .as_deref()
                .and_then(gray_core::credential::login_prompt)
        {
            return Self {
                code: core.code(),
                retryable: false,
                exit: EXIT_TURN_FAILED,
                hint: None,
                detail: Some(prompt.to_string()),
            };
        }
        let retryable = core.retryable();
        Self {
            code: core.code(),
            retryable,
            exit: if retryable {
                EXIT_INFRA
            } else {
                EXIT_TURN_FAILED
            },
            hint: Self::hint_for(core.code()),
            detail,
        }
    }

    fn detail_of(error: &anyhow::Error) -> Option<String> {
        let text = scrub_error_text(&format!("{error:#}"));
        let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let trimmed = compact.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(fit_chars(trimmed, 700))
    }

    pub fn message(&self) -> &'static str {
        match self.code {
            "auth_failed" if self.hint.is_none() => "The provider needs you to sign in.",
            "auth_failed" => "The provider rejected the credentials.",
            "request_refused" => "The provider refused this request.",
            "rate_limited" => "The provider is rate limiting this account.",
            "bad_request" => "The provider rejected the request as malformed.",
            "context_overflow" => "The conversation outgrew the context window.",
            "server_error" => "The provider failed on its side.",
            "stream_broken" => "The provider dropped the response stream.",
            "connection_failed" => "Could not reach the provider.",
            "timeout" => "The provider did not answer in time.",
            "budget_exhausted" => "Execution budget reached.",
            "cancelled" => "Cancelled.",
            "serialization" => "Serialization failure.",
            "session_locked" => "The session is already open in another process.",
            "quota_exhausted" => "The provider's usage allowance is exhausted.",
            _ => {
                "Agent turn failed; actions may already have occurred. Do not automatically retry."
            }
        }
    }

    fn hint_for(code: &str) -> Option<&'static str> {
        Some(match code {
            "auth_failed" => {
                "Check the API key for this provider: `gray setup` (or `/models` in the REPL)."
            }
            "request_refused" => "Try again, or switch models with `/models`.",
            "rate_limited" => "Back off and retry, or switch provider/models with `/models`.",
            "bad_request" => {
                "Often a model id the endpoint does not serve; `/models` shows what is configured."
            }
            "context_overflow" => "Start `/new` or run `/compact`.",
            "connection_failed" => {
                "Check the base URL and network; `gray setup` re-points the provider."
            }
            "timeout" => "Retry, or raise the request timeout for slow providers.",
            "server_error" | "stream_broken" => "Retrying the turn usually succeeds.",
            "session_locked" => "Close the other instance, or open a different session.",
            "quota_exhausted" => {
                "Wait for the quota window to reset, or switch models with `/models`."
            }
            _ => return None,
        })
    }
}

impl std::fmt::Display for PrintFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())?;
        if let Some(detail) = &self.detail {
            write!(f, "\n  detail: {detail}")?;
        }
        if let Some(hint) = self.hint {
            write!(f, "\n  hint: {hint}")?;
        }
        write!(f, "\n  (exit code {})", self.exit)
    }
}

impl std::error::Error for PrintFailure {}

const DETAIL_CAP: usize = 240;
const OUTPUT_CAP: usize = 1200;
const THINKING_FLUSH: usize = 800;

const TEXT_EVERY: Duration = Duration::from_millis(200);

struct JsonOutput {
    turn_id: String,
    session_id: Option<String>,
    text: String,
    usage: gray_core::event::Usage,
    meter: Option<crate::print_meter::Meter>,

    tools: HashMap<String, String>,

    thinking: String,
    show_reasoning: bool,

    stream_text: bool,
    segment: TextSegment,

    labels: HashMap<String, String>,

    previews: HashMap<String, String>,
}

#[derive(Default)]
struct TextSegment {
    index: u64,

    raw: String,

    sent: usize,

    tail: String,
    last_emit: Option<Instant>,
}

fn scrub(text: &str) -> String {
    let redaction = redact_for_disclosure(text);
    if redaction.has_secret() {
        redaction.into_text()
    } else {
        text.to_string()
    }
}

fn stream_text_enabled() -> bool {
    gray_core::env_flag("GRAY_STREAM_TEXT")
}

fn steer_enabled() -> bool {
    gray_core::env_flag("GRAY_STDIN_STEER")
}

impl JsonOutput {
    fn display_name(&self, name: &str) -> String {
        crate::tool_fmt::tool_display_name(name, self.labels.get(name).map(String::as_str))
    }

    fn write(&self, mut row: serde_json::Value) -> std::io::Result<()> {
        row["protocol"] = 1.into();
        row["turn_id"] = self.turn_id.clone().into();
        row["session_id"] = self.session_id.clone().into();
        let mut out = std::io::stdout().lock();
        writeln!(out, "{row}")?;
        out.flush()
    }

    fn event(&mut self, event: &AgentEvent) -> std::io::Result<()> {
        for row in self.rows(event) {
            self.write(row)?;
        }
        Ok(())
    }

    fn rows(&mut self, event: &AgentEvent) -> Vec<serde_json::Value> {
        if let AgentEvent::ThinkingDelta { delta } = event {
            if self.show_reasoning {
                self.thinking.push_str(delta);
                if self.thinking.chars().count() >= THINKING_FLUSH {
                    return self.take_thinking();
                }
            }
            return Vec::new();
        }
        if let AgentEvent::TextDelta { delta } = event {
            if !self.stream_text {
                return Vec::new();
            }
            self.segment.raw.push_str(delta);
            let due = self
                .segment
                .last_emit
                .is_none_or(|at| at.elapsed() >= TEXT_EVERY);
            return if due {
                self.take_text(false)
            } else {
                Vec::new()
            };
        }

        let mut rows = match event {
            AgentEvent::ToolCallStart { .. }
            | AgentEvent::MessageBoundary
            | AgentEvent::StepUsage { .. }
            | AgentEvent::TurnEnd { .. } => self.take_text(true),
            _ => Vec::new(),
        };
        if matches!(event, AgentEvent::StepUsage { .. }) {
            return rows;
        }
        let mut row = serde_json::json!({"type": "progress"});
        let phase = match event {
            AgentEvent::Start => "generating",
            AgentEvent::ToolCallStart { id, name } => {
                self.tools.insert(id.clone(), name.clone());
                row["tool"] = name.as_str().into();
                row["label"] = self.display_name(name).into();
                row["call_id"] = disclose(id, DETAIL_CAP).into();
                "tool_started"
            }
            AgentEvent::ToolCallEnd { id, args } => {
                if let Some(name) = self.tools.get(id) {
                    row["tool"] = name.as_str().into();
                    row["label"] = self.display_name(name).into();
                    row["call_id"] = disclose(id, DETAIL_CAP).into();

                    let preview = self
                        .previews
                        .get(name)
                        .map(|x| x.trim())
                        .filter(|x| !x.is_empty())
                        .and_then(|path| crate::tool_fmt::preview_at(args, path));

                    if let Some(detail) = tool_detail(name, args, preview.as_deref()) {
                        row["detail"] = detail.into();
                    }
                }
                "tool_ran"
            }
            AgentEvent::ToolResult {
                id,
                output,
                is_error,
                ..
            } => {
                if let Some(name) = self.tools.remove(id) {
                    row["label"] = self.display_name(&name).into();
                    row["tool"] = name.into();
                }
                if !id.is_empty() {
                    row["call_id"] = disclose(id, DETAIL_CAP).into();
                }
                if *is_error {
                    row["error"] = true.into();
                }
                let output = disclose_output(output, OUTPUT_CAP);
                if !output.is_empty() {
                    row["output"] = output.into();
                }
                "tool_finished"
            }
            AgentEvent::StreamError { message, .. } => {
                row["detail"] = disclose(message, DETAIL_CAP).into();
                "provider_retry"
            }
            AgentEvent::Notice { message } => {
                row["detail"] = disclose(message, DETAIL_CAP).into();
                "notice"
            }
            AgentEvent::Steered { text, .. } => {
                row["detail"] = disclose(text, DETAIL_CAP).into();
                "steered"
            }
            AgentEvent::Compacted { .. } => "compacted",
            AgentEvent::TurnEnd { usage, .. } => {
                self.usage.accumulate(usage);
                rows.append(&mut self.take_thinking());
                "persisting"
            }
            _ => return rows,
        };
        row["phase"] = phase.into();
        rows.push(row);
        rows
    }

    fn take_text(&mut self, done: bool) -> Vec<serde_json::Value> {
        let segment = &mut self.segment;
        if segment.raw.is_empty() {
            return Vec::new();
        }
        let stable = if done {
            segment.raw.len()
        } else {
            segment.raw.rfind('\n').map_or(segment.sent, |i| i + 1)
        };
        let delta = scrub(&segment.raw[segment.sent..stable]);
        let tail = if done {
            String::new()
        } else {
            let open = &segment.raw[stable..];

            let shown = open.rfind(char::is_whitespace).map_or("", |i| &open[..i]);
            scrub(shown)
        };
        if !done && delta.is_empty() && tail == segment.tail {
            return Vec::new();
        }
        let row = serde_json::json!({
            "type": "progress", "phase": "text", "segment": segment.index,
            "delta": delta, "tail": tail, "done": done,
        });
        if done {
            *segment = TextSegment {
                index: segment.index + 1,
                ..TextSegment::default()
            };
        } else {
            segment.sent = stable;
            segment.tail = tail;
            segment.last_emit = Some(Instant::now());
        }
        vec![row]
    }

    fn take_thinking(&mut self) -> Vec<serde_json::Value> {
        let text = std::mem::take(&mut self.thinking);
        if text.trim().is_empty() {
            return Vec::new();
        }
        vec![serde_json::json!({
            "type": "progress", "phase": "thinking", "detail": disclose(&text, DETAIL_CAP)
        })]
    }
}

fn disclose(text: &str, cap: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped = fit_chars(&flat, cap);
    let redaction = redact_for_disclosure(&capped);
    if redaction.has_secret() {
        redaction.into_text()
    } else {
        capped
    }
}

fn disclose_output(text: &str, cap: usize) -> String {
    let look_ahead = cap.saturating_add(256);
    let mut chars = text.chars();
    let prefix = chars.by_ref().take(look_ahead).collect::<String>();
    let source_truncated = chars.next().is_some();
    let redaction = redact_for_disclosure(&prefix);

    let base = if redaction.has_secret() {
        redaction.into_text()
    } else {
        prefix
    };
    if !source_truncated && base.chars().count() <= cap {
        return base;
    }
    let mut capped = fit_chars(&base, cap);
    if !capped.ends_with('…') {
        capped.push('…');
    }
    capped
}

fn tool_detail(name: &str, args: &serde_json::Value, preview: Option<&str>) -> Option<String> {
    let arg = |k: &str| args.get(k).and_then(serde_json::Value::as_str);

    if let Some(text) = preview {
        return Some(disclose(text, DETAIL_CAP));
    }
    match name {
        "bash" | "shell" => arg("command").map(|c| disclose(c, DETAIL_CAP)),
        _ => None,
    }
}

struct RunningGuard(Option<std::path::PathBuf>);

#[cfg(unix)]
fn remove_dead_running_rows(dir: &std::path::Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(pid) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<libc::pid_t>().ok())
            .filter(|pid| *pid > 0)
        else {
            continue;
        };
        let gone = unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(not(unix))]
fn remove_dead_running_rows(_dir: &std::path::Path) {}

#[cfg(unix)]
fn parent_id() -> u32 {
    std::os::unix::process::parent_id()
}

#[cfg(not(unix))]
fn parent_id() -> u32 {
    0
}

impl RunningGuard {
    fn register(session_id: &str, task: &str, model: &str, compact_ceiling: usize) -> Self {
        let Ok(home) = crate::setup::gray_home() else {
            return Self(None);
        };
        let dir = home.join("running");
        if std::fs::create_dir_all(&dir).is_err() {
            return Self(None);
        }
        remove_dead_running_rows(&dir);
        let pid = std::process::id();
        let path = dir.join(format!("{pid}.json"));
        let task: String = task.split_whitespace().collect::<Vec<_>>().join(" ");
        let task: String = task.chars().take(160).collect();
        let row = serde_json::json!({
            "pid": pid,
            "ppid": parent_id(),
            "session": session_id,
            "owner": std::env::var("GRAY_SESSION_ID").unwrap_or_default(),
            "name": std::env::var("GRAY_AGENT_NAME").unwrap_or_default(),
            "origin": std::env::var("GRAY_SESSION_ORIGIN").unwrap_or_default(),
            "model": model,
            "compact_ceiling": compact_ceiling,
            "cwd": std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "task": task,
            "started": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0),
        });
        if std::fs::write(&path, row.to_string()).is_err() {
            return Self(None);
        }
        Self(Some(path))
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

const STEER_LINE_CAP: usize = 2 * 1024 * 1024;

#[derive(Debug, PartialEq)]
enum BoundedLine {
    Eof,
    Line,
    TooLong,
}

fn read_bounded_line<R: std::io::BufRead>(
    r: &mut R,
    buf: &mut Vec<u8>,
    cap: usize,
) -> std::io::Result<BoundedLine> {
    use std::io::{BufRead, Read};
    buf.clear();
    if r.by_ref().take(cap as u64 + 1).read_until(b'\n', buf)? == 0 {
        return Ok(BoundedLine::Eof);
    }
    if buf.len() <= cap || buf.ends_with(b"\n") {
        return Ok(BoundedLine::Line);
    }
    buf.clear();
    loop {
        let chunk = match r.fill_buf() {
            Ok(chunk) => chunk,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            break;
        }
        match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => {
                r.consume(i + 1);
                break;
            }
            None => {
                let len = chunk.len();
                r.consume(len);
            }
        }
    }
    Ok(BoundedLine::TooLong)
}

const MAX_QUOTA_RESUMES: u8 = 2;

const QUOTA_MARGIN: Duration = Duration::from_secs(30);

const QUOTA_PROBE_FIRST: Duration = Duration::from_secs(30);

const QUOTA_PROBE_EVERY: Duration = Duration::from_secs(15 * 60);

const MAX_QUOTA_PROBES: u16 = 1000;

const ACCOUNT_CHECK_EVERY: Duration = Duration::from_secs(15);

const EARLY_RESUME_GAP: Duration = Duration::from_secs(10 * 60);

async fn account_freed(provider: &str, last: Option<std::time::Instant>) {
    let mut were_out = false;
    loop {
        tokio::time::sleep(ACCOUNT_CHECK_EVERY).await;
        let id = provider.to_string();
        let free = tokio::task::spawn_blocking(move || crate::setup::accounts::any_free(&id)).await;
        match free {
            Ok(Some(true))
                if were_out || last.is_none_or(|at| at.elapsed() >= EARLY_RESUME_GAP) =>
            {
                return;
            }
            Ok(Some(true)) => {}
            Ok(Some(false)) => were_out = true,
            _ => std::future::pending().await,
        }
    }
}

const MAX_EMPTY_REPLIES: u8 = 2;

const EMPTY_REPLY_NUDGE: &str =
    "Your last reply was empty. Continue the task, or answer in text if it is finished.";

const CONTINUE_AFTER_QUOTA: &str = "You can continue now. Pick up the task where you left off.";

fn quota_resume_wait(error: &anyhow::Error) -> Option<Duration> {
    let core = error.downcast_ref::<gray_core::error::CoreError>()?;
    match core.class() {
        gray_core::error::CoreError::Quota {
            resets_in: Some(wait),
            ..
        } => Some(*wait),
        _ => None,
    }
}

fn is_free_limit(error: &anyhow::Error) -> bool {
    let core = error.downcast_ref::<gray_core::error::CoreError>();
    matches!(
        core.map(|e| e.class()),
        Some(gray_core::error::CoreError::Quota { message, .. })
            if crate::usage_cache::is_free_limit(message)
    )
}

fn ends_with_text(messages: &[Message]) -> bool {
    messages.last().is_some_and(|m| {
        m.role == gray_core::message::Role::Assistant && !m.text_content().trim().is_empty()
    })
}

fn is_empty_reply(error: &anyhow::Error) -> bool {
    error.chain().any(|e| {
        matches!(
            e.downcast_ref::<gray_core::error::CoreError>(),
            Some(gray_core::error::CoreError::Provider(why))
                if why.starts_with(gray_core::error::EMPTY_REPLY)
        )
    })
}

fn is_cancelled(error: &anyhow::Error) -> bool {
    error.chain().any(|e| {
        e.downcast_ref::<gray_core::error::CoreError>()
            .is_some_and(|e| matches!(e.class(), gray_core::error::CoreError::Cancelled))
    })
}

fn observe_quota(provider: &str, error: &anyhow::Error) {
    let Some(core) = error.downcast_ref::<gray_core::error::CoreError>() else {
        return;
    };
    if let gray_core::error::CoreError::Quota { message, resets_in } = core.class() {
        crate::usage_cache::note_quota(provider, message, *resets_in);
    }
}

fn quota_span(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, secs % 3600 / 60)
    } else {
        format!("{}m", secs.div_ceil(60))
    }
}

fn quota_row(
    phase: &str,
    when: &str,
    resume_at: u64,
    session: &str,
    turn: Option<&str>,
) -> serde_json::Value {
    let mut row = serde_json::json!({
        "protocol": 1,
        "type": "progress",
        "phase": phase,
        "session_id": session,
        "resume_at": resume_at,
        "detail": when,
    });
    if let Some(turn) = turn {
        row["turn_id"] = turn.into();
    }
    row
}

async fn run_print_inner(
    config: &Config,
    prompt: Option<&str>,
    user_message: Message,
    session: Option<&str>,
    continue_last: bool,
    mut json: Option<&mut JsonOutput>,
    meter: Option<&crate::print_meter::Meter>,
) -> anyhow::Result<()> {
    let mut config_owned = config.clone();
    let _ = crate::repl::normalize_adopted_model(&mut config_owned);
    let config = &config_owned;
    crate::setup::set_user_context_window(config.context_window);
    crate::setup::set_user_reserve_tokens(config.context_reserve);
    crate::setup::set_user_keep_recent_tokens(config.context_keep);

    let custom_base = crate::setup::normalize_custom_base_url(&config.base_url)
        != crate::setup::normalize_custom_base_url(crate::config::DEFAULT_BASE_URL);
    if custom_base
        && config.context_window.is_none()
        && !config.uses_plugin_credentials()
        && !config.bare
        && {
            crate::setup::context::ensure_disk_loaded();
            config
                .model
                .as_deref()
                .is_some_and(|m| crate::setup::get_cached_model_context(m).is_none())
        }
    {
        let base = config.base_url.clone();
        let key = config.api_key.clone();
        tokio::task::spawn_blocking(move || {
            crate::setup::fetch_live_provider_models(&base, key.as_deref());
        });
    }

    if config.uses_plugin_credentials() && config.context_window.is_none() {
        crate::setup::context::warm_plugin_model_context(config).await;
    }

    let json_turn = json.as_deref().map(|output| output.turn_id.clone());
    let steering = json.is_some() && steer_enabled();
    match json.as_deref() {
        Some(output) if crate::ask::json_enabled() || steering => {
            crate::ask::install_json(output.turn_id.clone())
        }
        _ => crate::ask::install(None, false),
    }
    let steer_rx = if steering {
        crate::ask::set_demux();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        tokio::task::spawn_blocking(move || {
            let stdin = std::io::stdin();
            let mut buf = Vec::new();
            loop {
                match read_bounded_line(&mut stdin.lock(), &mut buf, STEER_LINE_CAP) {
                    Ok(BoundedLine::Eof) | Err(_) => break,
                    Ok(BoundedLine::TooLong) => continue,
                    Ok(BoundedLine::Line) => {}
                }
                let Ok(line) = std::str::from_utf8(&buf) else {
                    continue;
                };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                    continue;
                };
                if v.get("type").and_then(|t| t.as_str()) == Some("steer") {
                    if let Some(text) = v
                        .get("text")
                        .and_then(|t| t.as_str())
                        .filter(|t| !t.trim().is_empty())
                    {
                        let _ = tx.send(text.to_string());
                    }
                } else if let Some(ask_id) = v.get("ask_id").and_then(|a| a.as_u64()) {
                    let _ = crate::ask::deliver_json_answer(ask_id, line);
                }
            }
        });
        Some(std::sync::Arc::new(std::sync::Mutex::new(rx)))
    } else {
        None
    };
    let cwd = std::env::current_dir()?;
    if !config.bare {
        let _ = crate::plugin_status::ensure_boot(Some(crate::host::default_handler(cwd.clone())));
    }
    let store = JsonlSessionStore::default();
    let prompt_text = crate::failed_turn::prompt_text(prompt, &user_message);
    let prompt_hash = crate::failed_turn::prompt_hash(&prompt_text);

    let (resume_target, needs_maintain): (Option<SessionId>, bool) = match session {
        Some(raw)
            if json.is_some()
                && gray_sessions::session_store::valid_session_id(raw)
                && store.exists_on_disk(&SessionId::new(raw)).await =>
        {
            (Some(SessionId::new(raw)), true)
        }
        Some(raw) => (
            Some(crate::resume::resolve_session_strict(&store, raw, false).await?),
            false,
        ),
        None if continue_last => (crate::resume::latest_session_here(&store).await, false),
        None => (
            crate::failed_turn::resume_session(&store, &cwd, &prompt_hash).await,
            false,
        ),
    };

    let mut _open_guard = None;
    if let Some(sid) = resume_target.as_ref() {
        _open_guard = Some(store.acquire_open(sid).await?);
        if needs_maintain {
            store.maintain(sid).await?;
        }
    }
    log::debug!(target: "gray_timing", "spawn session_resolved elapsed_ms={}", crate::turn_caps::process_start().elapsed().as_millis());
    let history: Vec<Message> = match &resume_target {
        Some(sid) => {
            let (_, entries) = store
                .load(sid)
                .await
                .map_err(|e| anyhow::anyhow!("could not resume session {}: {e}", sid.as_str()))?;
            entries.into_iter().map(|e| e.message).collect()
        }
        None => Vec::new(),
    };
    log::debug!(target: "gray_timing", "spawn history_loaded elapsed_ms={}", crate::turn_caps::process_start().elapsed().as_millis());

    let session_id = match resume_target.clone() {
        Some(id) => id,
        None => store.fresh_id().await,
    };
    if let Some(output) = json.as_deref_mut() {
        output.session_id = Some(session_id.as_str().to_owned());
    }
    let cancel = tokio_util::sync::CancellationToken::new();
    let ctx = ToolContext {
        cwd: cwd.clone(),
        cancel: cancel.clone(),
        session_id: Some(session_id.as_str().to_owned()),
    };
    if std::env::var_os("GRAY_SESSION_ID").is_none() {
        unsafe { std::env::set_var("GRAY_SESSION_ID", session_id.as_str()) };
    }
    let task_text = user_message
        .content
        .iter()
        .find_map(|b| match b {
            gray_core::message::ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or("");
    let _running = (!config.bare).then(|| {
        RunningGuard::register(
            session_id.as_str(),
            task_text,
            config.model.as_deref().unwrap_or(""),
            crate::compact::effective_compact_ceiling(config),
        )
    });

    if let Some(cap) =
        crate::turn_caps::check_caps(config, 0, 0.0, crate::turn_caps::WallScope::Process)
    {
        anyhow::bail!("{cap}");
    }
    let mut agent = build_agent_plain(config, &cwd, Some(session_id.as_str())).await?;
    let mut system = agent.system_prompt().to_string();
    for (known, line) in [
        (
            "No one will answer questions",
            "No one will answer questions: work until the task is fully done, verify, then reply."
                .to_string(),
        ),
        (
            "Working directory: ",
            format!("Working directory: {}", cwd.display()),
        ),
    ] {
        if !system.contains(known) {
            if !system.is_empty() {
                system.push_str("\n\n");
            }
            system.push_str(&line);
        }
    }
    agent.set_system_prompt(system);
    let mut hooks = agent.hooks().to_vec();
    hooks.push(std::sync::Arc::new(ElapsedNote {
        limit_secs: config.max_wall_secs,
        shown_mins: std::sync::atomic::AtomicU64::new(0),
    }));
    agent = agent.with_hooks(hooks);
    agent.set_idle_cache_warm(false);
    log::debug!(target: "gray_timing", "spawn agent_built elapsed_ms={}", crate::turn_caps::process_start().elapsed().as_millis());

    if !config.bare
        && let Some(out) = json.as_deref_mut()
    {
        let mut row = serde_json::json!({
            "type": "progress",
            "phase": "compact_ceiling",
            "compact_ceiling": crate::compact::effective_compact_ceiling(config),
        });
        if let Some(cliff) = agent.price_cliff() {
            row["price_cliff"] = cliff.into();
        }
        out.write(row)?;
    }
    let (tool_labels, tool_previews) = crate::repl::session::tool_display_maps(agent.tool_defs());
    if let Some(output) = json.as_deref_mut() {
        output.labels = tool_labels.clone();
        output.previews = tool_previews.clone();
    }
    if resume_target.is_none() {
        store
            .create(
                SessionMeta::new(
                    session_id.clone(),
                    now_millis(),
                    cwd.clone(),
                    config.model.as_deref().unwrap_or("unset"),
                )
                .with_origin(gray_sessions::session_store::print_session_origin()),
            )
            .await?;

        match store.acquire_open(&session_id).await {
            Ok(guard) => _open_guard = Some(guard),
            Err(e) => log::warn!("session open-lock failed: {e}"),
        }
    }
    agent.set_retry_quota(!config.bare);
    if let Some(meter) = meter {
        agent = agent.map_provider(|provider| meter.wrap(provider));
    }
    if !history.is_empty() {
        agent = agent.with_messages(history);
        agent.repair_orphaned_tool_calls();
    }
    let initial_count = agent.messages().len();
    for w in crate::take_profile_warnings() {
        eprintln!("warning: {w}");
    }
    crate::host::set_headless_session(Some(session_id.as_str()));
    crate::host::set_live_provider(Some(agent.provider_handle()));
    if !config.bare {
        for h in agent.hooks() {
            let h = h.clone();
            tokio::spawn(async move {
                h.session_start(false).await;
            });
        }
    }

    let history_revision = agent.history_revision();

    let checkpointed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(initial_count));
    let checkpoint_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saved_revision = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(history_revision));
    agent.set_checkpoint(Some(session_checkpoint(
        store.clone(),
        session_id.clone(),
        checkpointed.clone(),
        checkpoint_failed.clone(),
        saved_revision.clone(),
    )));
    if let Some(rx) = &steer_rx {
        let rx = rx.clone();
        agent.set_steer(std::sync::Arc::new(move || {
            rx.lock()
                .ok()
                .and_then(|mut r| r.try_recv().ok())
                .map(|text| gray_core::agent::Steer {
                    text: text.clone(),
                    attachments: Vec::new(),
                    message: gray_core::message::Message::user(text),
                })
        }));
    }

    let mut user_msg = if let Some(prompt) = prompt {
        let inline = crate::repl::attachments::extract_inline_image_paths(prompt, &cwd);
        crate::repl::build_user_message_with_attachments(prompt, &inline)
    } else {
        user_message
    };
    if resume_target.is_some()
        && let Ok(home) = crate::setup::gray_home()
    {
        let mut delivered: Vec<String> =
            crate::session_mailbox::drain_session_inbox(&home, session_id.as_str())
                .into_iter()
                .map(|d| d.prompt)
                .collect();
        for m in crate::session_send::claim_all(&home, session_id.as_str()) {
            delivered.push(crate::session_send::prompt_for(&m));
        }
        if !delivered.is_empty() {
            let mut content = gray_core::message::Message::user(delivered.join("\n\n")).content;
            content.extend(user_msg.content);
            user_msg.content = content;
        }
    }
    log::debug!(target: "gray_timing", "spawn_to_ready_ms={}", crate::turn_caps::process_start().elapsed().as_millis());

    let trajectory = config.trajectory.as_ref().map(|path| {
        std::sync::Mutex::new(crate::trajectory::Trajectory::new(
            path.clone(),
            session_id.as_str(),
            config.model.as_deref(),
            config.thinking_effort.clone(),
            agent.system_prompt(),
            agent.tool_defs(),
        ))
    });
    let record_user = |message: &Message| {
        if let Some(mut t) = trajectory.as_ref().and_then(|t| t.lock().ok()) {
            t.user(message);
        }
    };
    record_user(&user_msg);

    let sigint_cancel = cancel.clone();
    let sigint_task = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            sigint_cancel.cancel();
        }
    });

    let wall_expired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wall_task = config.max_wall_secs.map(|max| {
        let wall_cancel = cancel.clone();
        let expired = wall_expired.clone();
        let deadline = crate::turn_caps::process_start() + Duration::from_secs(max);
        tokio::spawn(async move {
            let now = Instant::now();
            if deadline > now {
                tokio::time::sleep(deadline - now).await;
            }
            expired.store(true, std::sync::atomic::Ordering::Relaxed);
            wall_cancel.cancel();
        })
    });

    let stdout = std::io::stdout();
    let mut in_flight: HashMap<String, ActiveToolCall> = HashMap::new();
    let mut render_err: Option<std::io::Error> = None;
    let mut turn_usage: Option<gray_core::event::Usage> = None;
    let turn_start = std::time::Instant::now();
    let render_cancel = cancel.clone();
    let mut on_event = |ev: &AgentEvent| {
        if let AgentEvent::TurnEnd { usage, .. } = ev {
            match turn_usage.as_mut() {
                Some(u) => u.accumulate(usage),
                None => turn_usage = Some(*usage),
            }
        }
        if let Some(mut t) = trajectory.as_ref().and_then(|t| t.lock().ok()) {
            t.event(ev);
        }
        if render_err.is_some() {
            return;
        }
        let rendered = match json.as_deref_mut() {
            Some(output) => output.event(ev),
            None => render_event_with_context(
                &mut stdout.lock(),
                ev,
                Some(&cwd),
                &mut in_flight,
                &tool_labels,
                &tool_previews,
            ),
        };
        if let Err(e) = rendered {
            render_cancel.cancel();
            render_err = Some(e);
        }
    };
    let map_err = |e: gray_core::error::CoreError| {
        let msg = crate::repl::format_core_error(&e, &config.base_url);
        anyhow::Error::new(e).context(scrub_error_text(&msg))
    };
    let mut run_result = agent
        .run_streaming(user_msg, ctx.clone(), &mut on_event)
        .await
        .map_err(map_err);

    let exec = agent.executor_handle();
    let mut quota_resumes: u8 = 0;
    let mut quota_probes: u16 = 0;
    let mut freed_at = None;
    let mut empty_replies: u8 = 0;
    loop {
        if cancel.is_cancelled() {
            break;
        }
        if let Some(max) = config.max_wall_secs
            && crate::turn_caps::process_start().elapsed().as_secs() >= max
        {
            wall_expired.store(true, std::sync::atomic::Ordering::Relaxed);
            break;
        }
        let empty = match &run_result {
            Ok(events) => !events.is_empty() && !ends_with_text(agent.messages()),
            Err(error) => is_empty_reply(error),
        };
        if empty && empty_replies < MAX_EMPTY_REPLIES {
            empty_replies += 1;
            let nudge = Message::user_injected(EMPTY_REPLY_NUDGE);
            record_user(&nudge);
            run_result = agent
                .run_streaming(nudge, ctx.clone(), &mut on_event)
                .await
                .map_err(map_err);
            continue;
        }
        if empty && run_result.is_ok() {
            let why = gray_core::error::EMPTY_REPLY.to_string();
            run_result = Err(map_err(gray_core::error::CoreError::Provider(why)));
            break;
        }
        if let Err(error) = &run_result {
            observe_quota(&config.provider_id, error);
            if config.bare {
                break;
            }
            let Some(reset_in) = quota_resume_wait(error) else {
                break;
            };
            let full = reset_in + QUOTA_MARGIN;
            let one_model = is_free_limit(error);
            let cap = if one_model {
                full
            } else if quota_probes == 0 {
                QUOTA_PROBE_FIRST
            } else {
                QUOTA_PROBE_EVERY
            };
            let wait = if full > cap {
                if quota_probes >= MAX_QUOTA_PROBES {
                    break;
                }
                quota_probes += 1;
                cap
            } else {
                if quota_resumes >= MAX_QUOTA_RESUMES {
                    break;
                }
                quota_resumes += 1;
                full
            };
            let resume_at = std::time::SystemTime::now() + wait;
            let at: chrono::DateTime<chrono::Local> = resume_at.into();
            let when = format!(
                "resuming at {} (in {})",
                at.format("%H:%M"),
                quota_span(wait.as_secs())
            );
            let epoch = resume_at
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            if json_turn.is_some() {
                let row = quota_row(
                    "quota_wait",
                    &when,
                    epoch,
                    session_id.as_str(),
                    json_turn.as_deref(),
                );
                println!("{row}");
            } else {
                eprintln!("Usage limit reached \u{b7} {when}");
            }
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = account_freed(&config.provider_id, freed_at), if !one_model => {
                    freed_at = Some(std::time::Instant::now());
                }
                _ = cancel.cancelled() => break,
            }
            if json_turn.is_some() {
                let row = quota_row(
                    "quota_resume",
                    "usage limit reset",
                    epoch,
                    session_id.as_str(),
                    json_turn.as_deref(),
                );
                println!("{row}");
            } else {
                eprintln!("Usage limit reset \u{b7} continuing the session");
            }
            let go_on = Message::user(CONTINUE_AFTER_QUOTA);
            record_user(&go_on);
            run_result = agent
                .run_streaming(go_on, ctx.clone(), &mut on_event)
                .await
                .map_err(map_err);
            continue;
        }
        if let Some(rx) = &steer_rx
            && let Some(text) = rx.lock().ok().and_then(|mut r| r.try_recv().ok())
        {
            on_event(&AgentEvent::Steered {
                text: text.clone(),
                attachments: Vec::new(),
            });
            run_result = agent
                .run_streaming(
                    gray_core::message::Message::user(text),
                    ctx.clone(),
                    &mut on_event,
                )
                .await
                .map_err(map_err);
            continue;
        }
        let notices = agent.drain_background_notifications(&ctx);
        if notices.is_empty() {
            if !exec.has_pending_background(&ctx) {
                break;
            }
            tokio::select! {
                _ = exec.wait_for_notification(&ctx, std::time::Duration::from_secs(1)) => {}
                _ = cancel.cancelled() => break,
            }
            continue;
        }
        let text = notices
            .iter()
            .map(|n| format!("{}\n{n}", crate::composer::transcript::BG_NOTICE_MARKER))
            .collect::<Vec<_>>()
            .join("\n\n");
        let notice = Message::user_injected(text);
        record_user(&notice);
        run_result = agent
            .run_streaming(notice, ctx.clone(), &mut on_event)
            .await
            .map_err(map_err);
    }
    sigint_task.abort();
    if let Some(t) = wall_task {
        t.abort();
    }
    if wall_expired.load(std::sync::atomic::Ordering::Relaxed)
        && let Some(max) = config.max_wall_secs
    {
        run_result = Err(map_err(gray_core::error::CoreError::BudgetExhausted(
            format!("max wall time {max}s reached — stopping (raise with --max-wall-secs SECS)"),
        )));
    }
    agent.set_checkpoint(None);
    let turn_duration_ms = turn_start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    if run_result.is_ok()
        && let Some(output) = json.as_deref_mut()
        && let Some(message) = agent
            .messages()
            .last()
            .filter(|m| m.role == gray_core::message::Role::Assistant)
    {
        output.text = redact_message(message).text_content();
    }

    let checkpoint_failed = checkpoint_failed.load(std::sync::atomic::Ordering::Relaxed);
    let saved_revision = saved_revision.load(std::sync::atomic::Ordering::Relaxed);
    let rewritten = agent.history_revision() != saved_revision || checkpoint_failed;
    let persist_from = if checkpoint_failed {
        0
    } else if saved_revision != history_revision {
        checkpointed.load(std::sync::atomic::Ordering::Relaxed)
    } else {
        initial_count.max(checkpointed.load(std::sync::atomic::Ordering::Relaxed))
    };
    crate::spend::record(
        session_id.as_str(),
        &config.provider_id,
        agent.provider_handle().model_id(),
        turn_usage,
    );
    let persist_result = append_new_messages(
        &store,
        &session_id,
        persist_from,
        &agent,
        rewritten,
        turn_usage,
        Some(turn_duration_ms),
    )
    .await;

    let render_broken = render_err
        .as_ref()
        .is_some_and(|e| e.kind() == ErrorKind::BrokenPipe);

    if render_broken || json.is_some() {
        let _ = crate::host::take_host_say();
    } else {
        let msgs = crate::host::take_host_say();
        if !msgs.is_empty() {
            let mut out = stdout.lock();
            'say: for msg in msgs {
                for line in msg.into_lines() {
                    if writeln!(out, "{line}").is_err() {
                        break 'say;
                    }
                }
            }
            let _ = out.flush();
        }
    }

    let result = if render_broken {
        match (&run_result, &persist_result) {
            (_, Err(p)) => Err(anyhow::anyhow!("{p:#}")),
            (Ok(_), Ok(_)) => Ok(()),
            (Err(r), Ok(_)) if is_cancelled(r) => Ok(()),
            (Err(_), Ok(_)) => run_result.map(|_| ()),
        }
    } else if let Some(e) = render_err {
        match (run_result, persist_result) {
            (Err(r), Err(p)) => Err(anyhow::anyhow!(
                "{r:#}; stdout write failed: {e}; also failed to persist session: {p:#}"
            )),
            (Err(r), _) => Err(anyhow::anyhow!("{r:#}; stdout write failed: {e}")),
            (_, Err(p)) => Err(anyhow::anyhow!(
                "stdout write failed: {e}; also failed to persist session: {p:#}"
            )),
            _ => Err(anyhow::anyhow!("stdout write failed: {e}")),
        }
    } else {
        crate::ask::shutdown();
        match (run_result, persist_result) {
            (Err(r), Err(p)) => Err(anyhow::anyhow!(
                "{r:#}; also failed to persist session: {p:#}"
            )),
            (Err(r), Ok(())) if json.is_none() && !agent.messages().is_empty() => {
                let mode = if config.bare { " --bare" } else { "" };
                let message = format!("{r}\nTo resume: gray{mode} --resume={session_id}");
                Err(r.context(SavedPrintFailure(message)))
            }
            (Err(r), _) => Err(r),
            (_, Err(p)) => Err(p),
            (Ok(_), Ok(_)) => Ok(()),
        }
    };
    match &result {
        Ok(()) => crate::failed_turn::clear_checkpoint(&session_id, &cwd, &prompt_hash),
        Err(_) => crate::failed_turn::record_failure(&session_id, &cwd, &prompt_hash),
    }
    result
}

pub(crate) fn scrub_error_text(s: &str) -> String {
    redact_for_disclosure(s).into_text()
}

fn session_checkpoint(
    store: JsonlSessionStore,
    sid: SessionId,
    done: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    saved: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> gray_core::agent::CheckpointHook {
    let store = std::sync::Arc::new(store);
    std::sync::Arc::new(
        move |msgs: &[Message], rev: u64, context: Option<usize>, replayed: usize| {
            use std::sync::atomic::Ordering::Relaxed;
            let rewritten = rev != saved.load(Relaxed);
            let from = if rewritten { 0 } else { done.load(Relaxed) };
            let fresh = if !failed.load(Relaxed) && from <= msgs.len() {
                msgs[from..].to_vec()
            } else {
                Vec::new()
            };
            let (store, sid, done, failed) =
                (store.clone(), sid.clone(), done.clone(), failed.clone());
            let saved = saved.clone();
            Box::pin(async move {
                if rewritten {
                    if failed.load(Relaxed) {
                        return;
                    }
                    let whole: Vec<Message> = fresh.iter().map(redact_message).collect();
                    match store.append_replacement(&sid, &whole, replayed).await {
                        Ok(()) => {
                            done.store(whole.len(), Relaxed);
                            saved.store(rev, Relaxed);
                        }
                        Err(_) => failed.store(true, Relaxed),
                    }
                    return;
                }
                for (i, m) in fresh.iter().enumerate() {
                    let context = context.filter(|_| i + 1 == fresh.len());
                    let saved = store
                        .append_with_usage_duration_and_context(
                            &sid,
                            &redact_message(m),
                            None,
                            None,
                            context,
                        )
                        .await;
                    if saved.is_err() {
                        failed.store(true, Relaxed);
                        return;
                    }
                    done.fetch_add(1, Relaxed);
                }
            })
        },
    )
}

pub async fn append_new_messages(
    store: &JsonlSessionStore,
    sid: &SessionId,
    prior_count: usize,
    agent: &Agent,
    history_rewritten: bool,
    usage: Option<gray_core::event::Usage>,
    duration_ms: Option<u64>,
) -> anyhow::Result<()> {
    let messages = agent.messages();
    let context_tokens = agent.measured_context_tokens();
    if history_rewritten || messages.len() < prior_count {
        let redacted: Vec<Message> = messages.iter().map(redact_message).collect();
        return store
            .append_replacement(sid, &redacted, agent.replayed_len())
            .await
            .map_err(|e| anyhow::anyhow!("failed to persist compacted session: {e}"));
    }
    let new = &messages[prior_count.min(messages.len())..];
    for (i, msg) in new.iter().enumerate() {
        let is_last = i + 1 == new.len();

        let redacted = redact_message(msg);
        store
            .append_with_usage_duration_and_context(
                sid,
                &redacted,
                usage.filter(|_| is_last),
                duration_ms.filter(|_| is_last),
                context_tokens.filter(|_| is_last),
            )
            .await
            .map_err(|e| anyhow::anyhow!("failed to append message to session: {e}"))?;
    }
    Ok(())
}
