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

mod failure;
mod json;
mod quota;
mod running;

use failure::DETAIL_CAP;
pub use failure::{PrintFailure, SavedPrintFailure};
use json::{JsonOutput, TextSegment, steer_enabled, stream_text_enabled};
use quota::{
    CONTINUE_AFTER_QUOTA, EMPTY_REPLY_NUDGE, MAX_EMPTY_REPLIES, MAX_QUOTA_PROBES,
    MAX_QUOTA_RESUMES, QUOTA_MARGIN, QUOTA_PROBE_EVERY, QUOTA_PROBE_FIRST, account_freed,
    ends_with_text, is_cancelled, is_empty_reply, is_free_limit, observe_quota, quota_resume_wait,
    quota_row, quota_span,
};
use running::RunningGuard;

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
