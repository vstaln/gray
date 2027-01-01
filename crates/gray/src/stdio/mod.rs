pub(crate) mod events;
pub(crate) mod history;
pub mod protocol;
pub(crate) mod requests;
mod rewind;

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use protocol::{Event, Request};

use crate::config::Config;
use crate::repl::{self, SessionState, SessionTotals};
use gray_core::agent::Agent;
use gray_core::event::Usage;
use gray_core::message::Message;
use gray_sessions::session_store::{JsonlSessionStore, SessionId, SessionMeta, default_root};

pub(crate) use events::{
    emit, emit_ask, emit_panel, emit_picker, emit_say, emit_say_card, emit_say_in_turn,
    emit_say_lines, feed_output,
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
pub(crate) static SEQ: AtomicU64 = AtomicU64::new(0);
pub(crate) static OUT: Mutex<()> = Mutex::new(());

pub(crate) enum StdioTurnState {
    Idle,
    Running { turn_id: String, interrupted: bool },
}

pub(crate) static CURRENT_REQ: Mutex<Option<Value>> = Mutex::new(None);
pub(crate) static TURN_STATE_SLOT: Mutex<StdioTurnState> = Mutex::new(StdioTurnState::Idle);
pub(crate) static CURRENT_SESSION: Mutex<Option<String>> = Mutex::new(None);
pub(crate) static LAST_USAGE: Mutex<Option<Usage>> = Mutex::new(None);
static CACHED_AT: Mutex<Option<SystemTime>> = Mutex::new(None);
static LAST_SENT: Mutex<Option<(SystemTime, Option<String>, String)>> = Mutex::new(None);
static WARMED: Mutex<Option<gray_core::cache_warm::WarmRefreshed>> = Mutex::new(None);

type Tracked = (Option<String>, crate::cache::CacheTracker);
static TRACKED: Mutex<Option<Tracked>> = Mutex::new(None);

fn tracked<T>(with: impl FnOnce(&mut crate::cache::CacheTracker) -> T) -> T {
    let session = lock(&CURRENT_SESSION).clone();
    let mut held = lock(&TRACKED);
    if held.as_ref().is_none_or(|(of, _)| *of != session) {
        *held = None;
    }
    let (_, tracker) = held.get_or_insert_with(|| (session, Default::default()));
    with(tracker)
}

pub(crate) fn note_cached(usage: &Usage, model: &str) -> Option<crate::cache::CacheMiss> {
    let sid = lock(&CURRENT_SESSION).clone();
    *lock(&LAST_SENT) = Some((SystemTime::now(), sid, model.to_string()));
    if usage.is_context_only() {
        return None;
    }
    let now = std::time::Instant::now();
    *lock(&CACHED_AT) = usage.reports_cache().then(SystemTime::now);
    let warmed = lock(&WARMED).as_ref().and_then(|cell| *lock(cell));
    let rate = crate::setup::get_model_rate(model);
    tracked(|tracker| {
        if let Some(at) = warmed {
            tracker.note_warm(at);
        }
        tracker.note(usage, model, rate, now)
    })
}

pub(crate) fn note_prefix_change(cause: &str) {
    tracked(|tracker| tracker.note_prefix_change(cause.to_string()));
}

static COMPACTING: AtomicBool = AtomicBool::new(false);

fn begin_compaction() {
    COMPACTING.store(true, Ordering::Relaxed);
    emit(Event::Compacting, json!({}));
}

pub(crate) fn end_compaction() {
    if COMPACTING.swap(false, Ordering::Relaxed) {
        emit(Event::CompactSkipped, json!({}));
    }
}

pub(crate) fn compacting(messages: &[gray_core::Message]) -> (usize, usize) {
    if is_active() {
        begin_compaction();
    }
    let tokens = crate::compact::estimate_context_tokens(messages, None);
    (tokens, messages.len())
}

pub(crate) fn compacted(
    before: (usize, usize),
    messages: &[gray_core::Message],
    reason: &'static str,
) {
    let summary = gray_core::agent_compact::last_summary(messages);
    report_compaction(before, messages, summary, reason);
}

pub(crate) fn carried_over(before: (usize, usize), note: &str) {
    let note = crate::composer::transcript::prompt_part(note);
    report_compaction(before, &[], note.to_string(), "asked");
}

fn report_compaction(
    before: (usize, usize),
    messages: &[gray_core::Message],
    summary: String,
    reason: &'static str,
) {
    if !is_active() {
        return;
    }
    COMPACTING.store(false, Ordering::Relaxed);
    forget_cached();
    events::emit(
        protocol::Event::Compacted,
        json!({
            "tokens_before": before.0,
            "tokens_after": crate::compact::estimate_context_tokens(messages, None),
            "messages_before": before.1,
            "messages_after": messages.len(),
            "reason": reason,
            "summary": events::disclose(&summary, events::SUMMARY_CAP),
        }),
    );
}

pub(crate) fn forget_cached() {
    tracked(|tracker| tracker.reset());
}

pub(crate) fn set_warm_source(cell: gray_core::cache_warm::WarmRefreshed) {
    *lock(&WARMED) = Some(cell);
}

pub(crate) fn cache_left() -> Option<std::time::Duration> {
    let used = (*lock(&CACHED_AT))?;
    let warmed = lock(&WARMED).as_ref().and_then(|cell| *lock(cell));
    let idle = used.elapsed().unwrap_or_default();
    crate::cache::cache_ttl()
        .checked_sub(warmed.map_or(idle, |warmed| idle.min(warmed.elapsed())))
        .filter(|left| !left.is_zero())
}

pub(crate) fn cache_warmed() {
    *lock(&CACHED_AT) = Some(SystemTime::now());
    tracked(|tracker| tracker.note_warm(std::time::Instant::now()));
    emit(
        Event::Cache,
        json!({"cache_left_ms": cache_left().map(|left| left.as_millis() as u64)}),
    );
}

pub(crate) fn is_turn_active() -> bool {
    matches!(*lock(&TURN_STATE_SLOT), StdioTurnState::Running { .. })
}

pub(crate) fn current_turn_id() -> Option<String> {
    match &*lock(&TURN_STATE_SLOT) {
        StdioTurnState::Running { turn_id, .. } => Some(turn_id.clone()),
        StdioTurnState::Idle => None,
    }
}

pub(crate) fn mark_turn_interrupted() {
    if let StdioTurnState::Running { interrupted, .. } = &mut *lock(&TURN_STATE_SLOT) {
        *interrupted = true;
    }
}

fn begin_turn_state(turn_id: String) {
    *lock(&TURN_STATE_SLOT) = StdioTurnState::Running {
        turn_id,
        interrupted: false,
    };
}

fn end_turn_state() -> bool {
    match std::mem::replace(&mut *lock(&TURN_STATE_SLOT), StdioTurnState::Idle) {
        StdioTurnState::Running { interrupted, .. } => interrupted,
        StdioTurnState::Idle => false,
    }
}

pub(crate) static STEER_QUEUE: Mutex<VecDeque<(String, Vec<PathBuf>, Value)>> =
    Mutex::new(VecDeque::new());

pub(crate) static PENDING_SWITCHES: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub(crate) fn take_switches() -> Vec<Value> {
    std::mem::take(&mut *lock(&PENDING_SWITCHES))
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

fn plain_prompt(text: &str, images: &[PathBuf]) -> bool {
    if text.trim().is_empty() {
        return !images.is_empty();
    }
    matches!(repl::parse_command(text), repl::ReplCommand::Prompt(_))
}

pub(crate) fn take_steer() -> Option<(String, Vec<PathBuf>)> {
    let item = {
        let mut q = lock(&STEER_QUEUE);
        match q.front() {
            Some((text, images, _)) if plain_prompt(text, images) => q.pop_front(),
            _ => None,
        }
    };
    let (text, images, req) = item?;
    let text = text.trim().to_string();
    if text.is_empty() && images.is_empty() {
        return None;
    }
    emit_result(&req, true, json!({"steered": true}));
    Some((text, images))
}

fn unqueue(v: &Value, id: &Value) {
    let asked = v["requests"].as_array().cloned().unwrap_or_default();
    let mut removed = Vec::new();
    lock(&STEER_QUEUE).retain(|(_, _, req)| {
        let back = asked.contains(req);
        if back {
            removed.push(req.clone());
        }
        !back
    });
    emit_result(id, true, json!({"removed": &removed}));
    for req in &removed {
        emit_result(req, true, json!({"unqueued": true}));
    }
}

fn push_queued(text: String, images: Vec<PathBuf>, req: Value) {
    let eligible = plain_prompt(&text, &images);
    let mut q = lock(&STEER_QUEUE);
    q.push_back((text, images, req));
    let open = q
        .front()
        .is_some_and(|(text, images, _)| plain_prompt(text, images));
    if eligible
        && open
        && is_turn_active()
        && let Some((exec, ..)) = crate::host::background_source()
    {
        exec.background_foreground_commands();
    }
}

pub(crate) struct Session {
    pub agent: Option<Agent>,
    pub state: Option<SessionState>,
    pub totals: SessionTotals,
    pub pending_history: std::sync::Arc<Vec<Message>>,
    pub pending_context_used: Option<usize>,
    pub pending_command: Option<repl::ReplCommand>,
    pub unconfigured: bool,
    pub hide_thinking: bool,
    pub resumable: bool,
    pub quit: bool,
    expiry_tried: Option<SystemTime>,
}

impl Session {
    fn new(unconfigured: bool, hide_thinking: bool) -> Self {
        Self {
            agent: None,
            state: None,
            totals: SessionTotals::default(),
            pending_history: std::sync::Arc::new(Vec::new()),
            pending_context_used: None,
            pending_command: None,
            unconfigured,
            hide_thinking,
            resumable: false,
            quit: false,
            expiry_tried: None,
        }
    }

    fn sid(&self) -> Option<String> {
        self.state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string())
    }
}

pub(crate) fn set_session(id: &str) {
    *lock(&CURRENT_SESSION) = Some(id.to_string());
}

pub(crate) fn chat_has_begun() -> bool {
    ACTIVE.load(Ordering::Relaxed)
        && lock(&CURRENT_SESSION)
            .as_deref()
            .zip(default_root())
            .is_some_and(|(sid, root)| root.join(format!("{sid}.jsonl")).exists())
}

fn sync_session(sess: &Session) {
    *lock(&CURRENT_SESSION) = sess.sid();
}

fn parse_attachments(v: &Value) -> Vec<PathBuf> {
    v.get("attachments")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

fn command_line(v: &Value) -> String {
    let line = v.get("line").and_then(|l| l.as_str()).unwrap_or("").trim();
    if line.is_empty() {
        return String::new();
    }
    let mut base = if line.starts_with('/') {
        line.to_string()
    } else {
        format!("/{line}")
    };
    if let Some(pick) = v.get("pick").and_then(|p| p.as_str()) {
        let quoted = shlex::try_quote(pick)
            .map(|q| q.into_owned())
            .unwrap_or_else(|_| format!("'{}'", pick.replace('\'', "'\\''")));
        base.push_str(" --pick ");
        base.push_str(&quoted);
    }
    base
}

fn emit_result(id: &Value, ok: bool, extra: Value) {
    let mut row = json!({"id": id, "req": id, "turn_id": null, "ok": ok});
    if let (Some(dst), Some(src)) = (row.as_object_mut(), extra.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    emit(Event::Result, row);
}

async fn run_btw(text: String, id: Value) {
    let Some((_, _, hooks)) = crate::host::background_source() else {
        emit_result(
            &id,
            false,
            json!({"error": "The session is still starting. Try /btw again in a moment."}),
        );
        return;
    };
    let Some((name, argv, raw)) = repl::key_watcher::plugin_turn_local_args(&text, &hooks) else {
        emit_result(
            &id,
            false,
            json!({"error": "/btw is not available during this turn."}),
        );
        return;
    };
    match repl::run_plugin_command(&hooks, &name, argv, Some(raw)).await {
        Some(gray_core::agent::CommandOutcome::Say(text)) => {
            emit(
                Event::Say,
                json!({"req": id, "turn_id": null, "level": "info", "text": events::strip_ansi(&text)}),
            );
        }
        None => {}
        Some(_) => {
            emit_result(&id, false, json!({"error": "Unexpected /btw response."}));
            return;
        }
    }
    emit_result(&id, true, json!({}));
}

fn route_incoming(tx: &tokio::sync::mpsc::UnboundedSender<Value>, v: Value) {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    let id = v.get("id").cloned().unwrap_or(Value::Null);
    match Request::parse(&ty) {
        Some(Request::Interrupt) => requests::interrupt(&v, &id),
        Some(Request::Approve) => requests::approve(&v, &id),
        Some(Request::Unqueue) => unqueue(&v, &id),
        Some(Request::Steer) => {
            let text = v
                .get("text")
                .and_then(|t| t.as_str())
                .unwrap_or_default()
                .to_string();
            let images = parse_attachments(&v);
            if text.trim().is_empty() && images.is_empty() {
                emit_result(&id, false, json!({"error": "steer needs text"}));
                return;
            }
            push_queued(text, images, id.clone());
            emit_result(&id, true, json!({"queued": true}));
        }
        Some(Request::Jobs) => requests::jobs(&id),
        Some(Request::StopJob) => requests::stop_job(&v, &id),
        Some(Request::Accounts) => requests::accounts(v, id),
        Some(Request::Account) => requests::account(v, id),
        Some(Request::ChatAccount) => requests::chat_account(&v, &id),
        Some(Request::Spend) => requests::spend(id),
        Some(Request::Fallbacks) => requests::fallbacks(&v, &id),
        Some(Request::Background) => requests::background(&id),
        Some(Request::SetModel) if is_turn_active() => {
            lock(&PENDING_SWITCHES).push(v);
        }
        Some(Request::Rewind) if is_turn_active() => {
            emit_result(
                &id,
                false,
                json!({"error": "a turn is running; stop it first"}),
            );
        }
        Some(req @ (Request::Prompt | Request::Command)) if is_turn_active() => {
            let text = if req == Request::Prompt {
                v.get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_string()
            } else {
                command_line(&v)
            };
            if req == Request::Command && text.split_whitespace().next() == Some("/btw") {
                tokio::spawn(run_btw(text, id));
                return;
            }
            let images = if req == Request::Prompt {
                parse_attachments(&v)
            } else {
                Vec::new()
            };
            if text.trim().is_empty() && images.is_empty() {
                let error = match req {
                    Request::Prompt => "prompt needs text",
                    _ => "command needs line",
                };
                emit_result(&id, false, json!({"error": error}));
                return;
            }
            push_queued(text, images, id.clone());
            emit_result(&id, true, json!({"queued": true}));
        }
        _ => {
            let _ = tx.send(v);
        }
    }
}

async fn run_turn(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
    req: Value,
    text: String,
    images: Vec<PathBuf>,
) -> anyhow::Result<()> {
    let turn_id = format!(
        "turn-{:x}-{:x}",
        gray_core::time::now_millis(),
        SEQ.load(Ordering::Relaxed)
    );
    *lock(&CURRENT_REQ) = Some(req.clone());
    let turn_cancel = repl::TurnCancel::arm();
    begin_turn_state(turn_id.clone());

    let mut start = json!({"turn_id": turn_id, "prompt": text});
    if req.is_null() || crate::composer::transcript::is_command_prompt(&text) {
        let mut files = images.clone();
        for path in repl::attachments::extract_inline_image_paths(&text, cwd) {
            if !files.contains(&path) {
                files.push(path);
            }
        }
        let files = files.iter().map(|p| p.display().to_string()).collect();
        start["items"] = json!(history::asked(&text, files));
    }
    emit(Event::TurnStart, start);

    if config.model.is_none() && sess.agent.is_none() {
        emit_say(
            "error",
            "no provider configured — connect one with set_model (list_models shows what's available)",
        );
        emit(
            Event::TurnEnd,
            json!({"turn_id": turn_id, "ok": false, "error": "no_provider"}),
        );
        emit_result(&req, false, json!({"error": "no_provider"}));
        let _ = end_turn_state();
        *lock(&CURRENT_REQ) = None;
        return Ok(());
    }

    let mut images = images;
    let r = Box::pin(repl::prompt_turn::run_prompt_turn(
        text,
        &mut images,
        &mut sess.agent,
        config,
        cwd,
        tui,
        false,
        &mut sess.state,
        &mut sess.totals,
        &mut sess.pending_command,
        &mut sess.pending_history,
        &mut sess.unconfigured,
        &mut sess.resumable,
    ))
    .await;
    if sess.agent.is_some() {
        sess.pending_context_used = None;
    }

    end_compaction();
    let interrupted = end_turn_state();
    turn_cancel.release();
    if let Err(e) = &r {
        emit_say("error", &format!("{e:#}"));
    }
    let usage = *lock(&LAST_USAGE);
    emit(
        Event::TurnEnd,
        json!({
            "turn_id": turn_id,
            "ok": r.is_ok(),
            "interrupted": interrupted,
            "usage": usage,
        }),
    );
    let mut said = json!({"turn_id": turn_id});
    if let Err(e) = &r {
        said["error"] = json!(format!("{e:#}"));
    }
    emit_result(&req, r.is_ok(), said);
    *lock(&CURRENT_REQ) = None;
    sync_session(sess);
    r.map(|_| ())
}

async fn drain_queued(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
) {
    for _ in 0..16 {
        let next = lock(&STEER_QUEUE).pop_front();
        let Some((text, images, req)) = next else {
            break;
        };
        match repl::parse_command(&text) {
            repl::ReplCommand::Empty => {
                let _ = run_turn(sess, config, cwd, tui, req, text, images).await;
            }
            repl::ReplCommand::Prompt(text) => {
                let _ = run_turn(sess, config, cwd, tui, req, text, images).await;
            }
            _ => run_command(sess, config, cwd, tui, req, text).await,
        }
    }
}

async fn dispatch(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
    cmd: repl::ReplCommand,
) -> anyhow::Result<bool> {
    let flow = repl::dispatch::dispatch_command(
        cmd,
        &mut sess.agent,
        config,
        cwd,
        tui,
        &mut sess.state,
        &mut sess.totals,
        &mut sess.pending_command,
        &mut sess.pending_history,
        &mut sess.unconfigured,
        &mut sess.hide_thinking,
    )
    .await?;
    let quit = flow == repl::dispatch::Flow::Break;
    sess.quit |= quit;
    Ok(quit)
}

async fn drain_pending(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
) -> anyhow::Result<()> {
    for _ in 0..16 {
        let Some(cmd) = sess.pending_command.take() else {
            break;
        };
        match cmd {
            repl::ReplCommand::Prompt(text) => {
                let req = lock(&CURRENT_REQ).clone().unwrap_or(Value::Null);
                run_turn(sess, config, cwd, tui, req, text, Vec::new()).await?
            }
            other => {
                if dispatch(sess, config, cwd, tui, other).await? {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn awaits_jobs(sess: &Session, cwd: &std::path::Path) -> bool {
    let ctx = repl::jobs::session_ctx(cwd, sess.sid().as_deref());
    sess.agent
        .as_ref()
        .is_some_and(|agent| agent.executor_handle().has_pending_background(&ctx))
}

async fn idle_tick(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
) -> anyhow::Result<()> {
    for block in crate::host::take_host_say() {
        emit_say_lines(&block.into_lines());
    }
    if !cfg!(windows)
        && let Ok(home) = crate::setup::gray_home()
        && let Some(sid) = sess.sid()
        && crate::session_mailbox::session_inbox_pending(&home, &sid)
    {
        crate::host::request_wake();
    }
    crate::host::clear_wake();

    let sid = sess.sid();
    crate::host::set_live_session(sid.as_deref());
    crate::host::set_live_provider(sess.agent.as_ref().map(|a| a.provider_handle()));
    crate::host::set_background_source(sess.agent.as_ref().map(|a| {
        (
            a.executor_handle(),
            repl::jobs::session_ctx(cwd, sid.as_deref()),
            a.hooks().to_vec(),
        )
    }));

    let Some((cards, prompt, sends)) =
        repl::notice::idle_wake(sess.agent.as_ref(), sid.as_deref(), cwd)
    else {
        return Ok(());
    };
    let capped = crate::turn_caps::check_caps(
        config,
        sess.totals.turns,
        sess.totals.cost,
        crate::turn_caps::WallScope::Process,
    );
    for card in &cards {
        match card {
            repl::notice::WakeCard::Job(j) => {
                let text = format!(
                    "background job {} finished ({}) after {} · log {}",
                    j.id, j.outcome, j.elapsed, j.log
                );
                match capped {
                    None => emit_say_in_turn(&text),
                    Some(_) => emit_say("info", &text),
                }
            }
            repl::notice::WakeCard::Monitor(m) => {
                let text = format!("monitor · {}", m.name);
                match capped {
                    None => emit_say_in_turn(&text),
                    Some(_) => emit_say("info", &text),
                }
            }
            repl::notice::WakeCard::Cron(c) => {
                let text = format!(
                    "cron: {}",
                    repl::notice::format_delivery_plain(&c.name, &c.body, c.reminder, c.failed)
                );
                if capped.is_none() && c.name.starts_with("subagent/") {
                    emit_say_in_turn(&text);
                } else {
                    emit_say("info", &text);
                }
            }
            repl::notice::WakeCard::Spec(spec) => {
                emit_say("info", repl::notice::spec_card_plain(spec).trim_end())
            }
            repl::notice::WakeCard::Text(t) => emit_say("info", t),
        }
    }
    if let Some(msg) = capped {
        emit_say("warn", &msg);
        crate::session_send::hold_back(&sends);
        return Ok(());
    }
    let mut images = Vec::new();
    for m in &sends {
        emit_say_in_turn(&crate::session_send::display_for(m));
        images.extend(m.attachments.iter().cloned());
    }
    crate::session_send::mark_delivered(&sends);
    run_turn(sess, config, cwd, tui, Value::Null, prompt, images).await
}

async fn compact_before_expiry(sess: &mut Session, config: &Config, cwd: &std::path::Path) {
    let Some((sent, sent_in, sent_to)) = lock(&LAST_SENT).clone() else {
        return;
    };
    let warmed = lock(&WARMED)
        .as_ref()
        .and_then(|cell| *lock(cell))
        .and_then(|at| SystemTime::now().checked_sub(at.elapsed()))
        .filter(|_| crate::cache::cache_ttl() >= crate::cache::USUAL_LIFE);
    let fresh = [*lock(&CACHED_AT), warmed]
        .into_iter()
        .flatten()
        .fold(sent, SystemTime::max);
    let life = crate::cache::idle_life();
    let left = life.saturating_sub(fresh.elapsed().unwrap_or_default());
    if sess.expiry_tried == Some(sent) || left.is_zero() || left > life / 20 {
        return;
    }
    sess.expiry_tried = Some(sent);
    let sid = sess.sid();
    let standing = crate::compact::is_standing_chat(sid.as_deref());
    let action = crate::compact::expiry_action(standing);
    if action == crate::compact::ExpiryAction::Off {
        return;
    }
    let Some(agent) = sess.agent.as_mut() else {
        return;
    };
    if (sent_in, Some(sent_to)) != (sid.clone(), config.model.clone())
        || (!standing
            && agent.estimate_tokens() < crate::compact::effective_compact_ceiling(config) / 2)
    {
        return;
    }
    match action {
        crate::compact::ExpiryAction::Off => (),
        crate::compact::ExpiryAction::Handoff => {
            let before = compacting(agent.messages());
            if crate::compact::compact_to_handoff(agent, sid.as_deref()).is_some() {
                compacted(before, agent.messages(), "expiry");
                repl::session::persist_compaction_tail(agent, config, &mut sess.state, cwd, None)
                    .await;
            } else {
                end_compaction();
            }
        }
        crate::compact::ExpiryAction::Compact => {
            let Some(keep) = crate::compact::expiry_keep_for(agent) else {
                return;
            };
            let before = compacting(agent.messages());
            match crate::compact::compact_with_keep(agent, None, keep).await {
                Ok(Some(_)) => {
                    compacted(before, agent.messages(), "expiry");
                    repl::session::persist_compaction_tail(
                        agent,
                        config,
                        &mut sess.state,
                        cwd,
                        None,
                    )
                    .await;
                }
                Ok(None) => {
                    end_compaction();
                }
                Err(e) => {
                    end_compaction();
                    emit_say(
                        "warn",
                        &format!(
                            "compaction before cache expiry failed: {}",
                            repl::format::short_core_error(&e)
                        ),
                    );
                }
            }
        }
    }
}

async fn run_command(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &repl::TuiOpt,
    req: Value,
    line: String,
) {
    let ran = match repl::parse_command(&line) {
        repl::ReplCommand::Empty => Ok(()),
        repl::ReplCommand::Prompt(text) => {
            let _ = run_turn(sess, config, cwd, tui, req, text, Vec::new()).await;
            return;
        }
        other => {
            *lock(&CURRENT_REQ) = Some(req.clone());
            let ran = dispatch(sess, config, cwd, tui, other).await;
            *lock(&CURRENT_REQ) = None;
            match ran {
                Ok(_) => drain_pending(sess, config, cwd, tui).await,
                Err(e) => Err(e),
            }
        }
    };
    match ran {
        Ok(()) => emit_result(&req, true, json!({})),
        Err(e) => emit_result(&req, false, json!({"error": format!("{e:#}")})),
    }
    sync_session(sess);
}

pub async fn run_stdio_mode(
    config: &mut Config,
    resume_last: bool,
    session_id: Option<&str>,
    model_given: bool,
) -> anyhow::Result<()> {
    ACTIVE.store(true, Ordering::Relaxed);
    let _ = crossterm::terminal::disable_raw_mode();
    let cwd = std::env::current_dir()?;

    crate::setup::catalog::persist_settled_limits();
    crate::setup::set_user_context_window(config.context_window);
    crate::setup::set_user_reserve_tokens(config.context_reserve);
    crate::setup::set_user_keep_recent_tokens(config.context_keep);
    crate::setup::set_active_model_provider(config);

    if !config.bare {
        tokio::spawn(crate::setup::fetch_openrouter_catalog());
        tokio::spawn(crate::setup::fetch_provider_metadata());
        tokio::spawn(crate::setup::fetch_recommended_models());
        if !config.uses_plugin_credentials() && config.context_window.is_none() {
            let base = config.base_url.clone();
            let key = config.api_key.clone();
            tokio::task::spawn_blocking(move || {
                crate::setup::fetch_live_provider_models(&base, key.as_deref());
            });
        }
        if config.uses_plugin_credentials() && config.context_window.is_none() {
            crate::setup::context::warm_plugin_model_context(config).await;
        }
    }
    std::thread::spawn(crate::shell_drain::sweep_old_shell_logs);

    crate::ask::install_json(String::new());
    crate::ask::set_demux();

    if !config.bare {
        let _ = crate::plugin_status::ensure_boot(Some(crate::host::default_handler(cwd.clone())));
    }
    crate::host::set_repl_active(true);
    crate::host::pin_folder();

    let mut sess = Session::new(config.model.is_none(), config.reasoning_hidden());
    let tui: repl::TuiOpt = None;

    type Resumed = (
        SessionId,
        SessionMeta,
        Vec<gray_sessions::session_store::SessionEntry>,
        JsonlSessionStore,
    );
    let mut loaded: Option<Resumed> = None;
    if let Some(id) = session_id
        && let Some(root) = default_root()
    {
        let store = JsonlSessionStore::new(root);
        let sid = SessionId::new(id);
        match store.load(&sid).await {
            Ok((meta, entries)) => loaded = Some((sid, meta, entries, store)),
            Err(e) => emit_say("warn", &format!("could not resume session {id}: {e}")),
        }
    }
    if resume_last
        && loaded.is_none()
        && let Some(root) = default_root()
    {
        let store = JsonlSessionStore::new(root);
        let cwd_now = std::env::current_dir().ok();
        let mut best: Option<(
            SessionId,
            SessionMeta,
            Vec<gray_sessions::session_store::SessionEntry>,
        )> = None;
        if let Some(c) = cwd_now.as_deref()
            && let Some(rid) = store.recall_validated(c).await
            && let Ok((meta, entries)) = store.load(&rid).await
        {
            best = Some((rid, meta, entries));
        }
        if best.is_none() {
            let latest = match crate::resume::latest_session(&store, cwd_now.as_deref(), None).await
            {
                Some(l) => Some(l),
                None => crate::resume::latest_session(&store, None, None).await,
            };
            if let Some(l) = latest
                && let Ok((meta, entries)) = store.load(&l.id).await
            {
                best = Some((l.id.clone(), meta, entries));
            }
        }
        if let Some((sid, meta, entries)) = best {
            loaded = Some((sid, meta, entries, store));
        }
    }
    if let Some((sid, meta, entries, store)) = loaded {
        let open_guard = Some(store.acquire_open(&sid).await?);
        if !model_given
            && let Err(e) = repl::session::adopt_choice(config, store.root_dir(), sid.as_str())
        {
            emit_say(
                "warn",
                &format!("This chat's own model is not available, so it uses your default: {e}"),
            );
        }
        if config.model.is_none() && !meta.model.is_empty() {
            config.model = Some(meta.model.clone());
            let saved = crate::setup::catalog::saved_config_locked();
            crate::setup::context::apply_model_limits(config, &saved);
        }
        if let Some((old, new)) = repl::normalize_adopted_model(config) {
            emit_say(
                "warn",
                &format!(
                    "Effort changed from {} to {}, because this model does not offer {}.",
                    crate::setup::variants::effort_word(&old),
                    crate::setup::variants::effort_word(&new),
                    crate::setup::variants::effort_word(&old)
                ),
            );
        }
        sess.state = Some(SessionState {
            full_save_pending: false,
            session_id: sid.clone(),
            store,
            _open_guard: open_guard,
        });
        repl::session::export_session_env(sid.as_str());
        sess.totals = SessionTotals::from_entries(&entries, config.model.as_deref().unwrap_or(""))
            .with_pricing(config);
        let (used, measured) = history::context_used(&entries);
        sess.pending_context_used = measured.then_some(used);
        sess.pending_history = std::sync::Arc::new(
            entries
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<Message>>(),
        );
    }

    crate::setup::catalog::default_thinking_effort(config)?;
    crate::setup::warm_unknown_context(config);

    sync_session(&sess);
    emit(
        Event::Hello,
        json!({
            "gray_version": env!("CARGO_PKG_VERSION"),
            "cwd": cwd.display().to_string(),
            "model": config.model,
            "composite": requests::composite(config),
            "effort": config.thinking_effort,
            "fast": crate::setup::runs_fast(config),
            "provider_id": config.provider_id,
            "account": crate::auth::chat_account::current(),
            "base_url": config.base_url,
            "limits_key": crate::setup::context::limits_key(config),
            "unconfigured": sess.unconfigured,
            "context_window": config
                .model
                .as_deref()
                .map(crate::setup::resolve_model_context_length),
        }),
    );

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let ptx = tx.clone();
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let _runtime = runtime.enter();
        let stdin = std::io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(v) => route_incoming(&ptx, v),
                Err(e) => emit(
                    Event::Error,
                    json!({
                        "code": "bad_json",
                        "message": format!("malformed request line: {e}"),
                    }),
                ),
            }
        }
        crate::ask::close();
    });
    drop(tx);

    loop {
        if let Err(e) = idle_tick(&mut sess, config, &cwd, &tui).await {
            emit_say("error", &format!("{e:#}"));
        }
        for v in take_switches() {
            let id = v.get("id").cloned().unwrap_or(Value::Null);
            requests::set_model(&mut sess, config, &cwd, &v, &id).await;
        }
        drain_queued(&mut sess, config, &cwd, &tui).await;
        if let Err(e) = drain_pending(&mut sess, config, &cwd, &tui).await {
            emit_say("error", &format!("{e:#}"));
        }
        if sess.quit {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
            Ok(None) if awaits_jobs(&sess, &cwd) => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Ok(None) => break,
            Err(_) => {
                compact_before_expiry(&mut sess, config, &cwd).await;
                continue;
            }
            Ok(Some(v)) => {
                let id = v.get("id").cloned().unwrap_or(Value::Null);
                let ty = v
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                let r = match Request::parse(&ty) {
                    Some(Request::Prompt) => {
                        let text = v
                            .get("text")
                            .and_then(|t| t.as_str())
                            .unwrap_or_default()
                            .to_string();
                        if text.trim().is_empty() && parse_attachments(&v).is_empty() {
                            emit_result(&id, false, json!({"error": "prompt needs text"}));
                            Ok(())
                        } else {
                            let _ = run_turn(
                                &mut sess,
                                config,
                                &cwd,
                                &tui,
                                id.clone(),
                                text,
                                parse_attachments(&v),
                            )
                            .await;
                            Ok(())
                        }
                    }
                    Some(Request::Command) => {
                        let line = command_line(&v);
                        if line.is_empty() {
                            emit_result(&id, false, json!({"error": "command needs line"}));
                            Ok(())
                        } else {
                            run_command(&mut sess, config, &cwd, &tui, id.clone(), line).await;
                            Ok(())
                        }
                    }
                    Some(Request::Status) => {
                        requests::status(&mut sess, config, &cwd, &id);
                        Ok(())
                    }
                    Some(Request::ListCommands) => {
                        requests::list_commands(&sess, &cwd, &id);
                        Ok(())
                    }
                    Some(Request::Spend) => {
                        requests::spend(id.clone());
                        Ok(())
                    }
                    Some(Request::ListModels) => {
                        requests::list_models(config, &v, &id).await;
                        Ok(())
                    }
                    Some(Request::Connect) => {
                        requests::connected(&id, crate::setup::offers::connect(config, &v).await);
                        Ok(())
                    }
                    Some(Request::Disconnect) => {
                        let gone = v["provider"].as_str().unwrap_or_default();
                        let said = crate::setup::offers::disconnect(config, gone).await;
                        requests::connected(&id, said);
                        Ok(())
                    }
                    Some(Request::SetModel) => {
                        requests::set_model(&mut sess, config, &cwd, &v, &id).await;
                        Ok(())
                    }
                    Some(Request::ListSessions) => requests::list_sessions(&v, &id).await,
                    Some(Request::History) => requests::history(&sess, config, &v, &id).await,
                    Some(Request::Relocate) => {
                        requests::relocate(&v, &id).await;
                        Ok(())
                    }
                    Some(Request::Resume) => {
                        requests::resume(&mut sess, config, &cwd, &tui, &v, &id).await;
                        Ok(())
                    }
                    Some(Request::Rewind) => rewind::rewind(&mut sess, &v, &id).await,
                    Some(Request::Returned) => {
                        crate::presence::returned(v["away_secs"].as_u64().unwrap_or(0));
                        crate::presence::announce_return(sess.agent.as_ref());
                        emit_result(&id, true, json!({}));
                        Ok(())
                    }
                    Some(Request::Shutdown) => {
                        sess.quit = true;
                        emit_result(&id, true, json!({"bye": true}));
                        Ok(())
                    }
                    Some(
                        Request::Steer
                        | Request::Unqueue
                        | Request::Interrupt
                        | Request::Approve
                        | Request::Jobs
                        | Request::StopJob
                        | Request::Accounts
                        | Request::Account
                        | Request::ChatAccount
                        | Request::Fallbacks
                        | Request::Background,
                    ) => unreachable!("route_incoming answers `{ty}`"),
                    None if ty.is_empty() => {
                        emit_result(&id, false, json!({"error": "missing request type"}));
                        Ok(())
                    }
                    None => {
                        emit_result(
                            &id,
                            false,
                            json!({"error": format!("unknown request type '{ty}'")}),
                        );
                        Ok(())
                    }
                };
                if let Err(e) = r {
                    emit_result(&id, false, json!({"error": format!("{e:#}")}));
                }
            }
        }
    }

    crate::ask::shutdown();
    repl::shutdown_hooks(sess.agent.as_ref()).await;
    repl::shutdown_shell_tasks(sess.agent.as_ref(), &sess.state, &cwd).await;
    ACTIVE.store(false, Ordering::Relaxed);
    Ok(())
}
