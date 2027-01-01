use std::path::PathBuf;
use std::sync::Mutex;

use gray_plugin::{HOST_ASK, HOST_RUN, HOST_SAY, HostHandler};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

static TUI: Mutex<std::sync::Weak<std::sync::Mutex<crate::composer::Tui>>> =
    Mutex::new(std::sync::Weak::new());

pub(crate) fn register_tui(tui: &crate::composer::SharedTui) {
    *TUI.lock().expect("background registration") = std::sync::Arc::downgrade(tui);
}

pub(crate) fn registered_tui() -> Option<crate::composer::SharedTui> {
    TUI.lock().ok()?.upgrade()
}

fn background(params: serde_json::Value) -> anyhow::Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        path: Option<PathBuf>,
    }
    anyhow::ensure!(
        params.get("path").is_some(),
        "missing background path (null clears)"
    );
    let request: Request = serde_json::from_value(params)?;
    let tui = TUI
        .lock()
        .map_err(|_| anyhow::anyhow!("TUI unavailable"))?
        .upgrade()
        .ok_or_else(|| anyhow::anyhow!("background requires an interactive Gray session"))?;
    let mut tui = tui.lock().map_err(|_| anyhow::anyhow!("TUI unavailable"))?;
    tui.set_background(request.path.as_deref())
}

const MAX_SAY_QUEUE: usize = 32;
const MAX_CRASH_REPEATS: u32 = 5;

#[derive(Debug, Clone)]
pub(crate) struct CrashNotice {
    pub plugin: String,
    pub status: String,
    pub restarted: bool,
    pub error: Option<String>,
    pub repeats: u32,
}

impl CrashNotice {
    fn same_kind(&self, other: &Self) -> bool {
        self.plugin == other.plugin
            && self.status == other.status
            && self.restarted == other.restarted
            && self.error == other.error
    }
}

#[derive(Debug)]
enum SayEntry {
    Lines(Vec<Line<'static>>),
    Card(String, String),
    Crash(CrashNotice),
}

pub enum SayBlock {
    Lines(Vec<Line<'static>>),
    Card(String, String),
}

impl SayBlock {
    pub(crate) fn into_lines(self) -> Vec<Line<'static>> {
        match self {
            Self::Lines(lines) => lines,
            Self::Card(title, text) => card_plain_lines(&title, &text),
        }
    }
}

fn card_plain_lines(title: &str, text: &str) -> Vec<Line<'static>> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let mut out = vec![Line::from(Span::styled(format!("\u{203b} {title}"), dim))];
    out.extend(
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| Line::from(Span::styled(format!("  {l}"), dim))),
    );
    out
}

static SAY_QUEUE: Mutex<Vec<SayEntry>> = Mutex::new(Vec::new());

static CRASH_TAIL: Mutex<Option<(CrashNotice, u32)>> = Mutex::new(None);

pub fn take_host_say() -> Vec<SayBlock> {
    let entries = SAY_QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    drain_say_entries(entries)
}

fn drain_say_entries(entries: Vec<SayEntry>) -> Vec<SayBlock> {
    let mut out: Vec<SayBlock> = Vec::new();
    let mut crashes: Vec<CrashNotice> = Vec::new();
    for e in entries {
        match e {
            SayEntry::Crash(c) => crashes.push(c),
            SayEntry::Card(title, text) => {
                if title == "Recap" {
                    if !crate::presence::recap_fresh() {
                        continue;
                    }
                    crate::presence::mark_recap_shown();
                }
                if !crashes.is_empty() {
                    out.push(SayBlock::Lines(vec![crash_notice_line(std::mem::take(
                        &mut crashes,
                    ))]));
                }
                out.push(SayBlock::Card(title, text));
            }
            SayEntry::Lines(lines) => {
                if !crashes.is_empty() {
                    out.push(SayBlock::Lines(vec![crash_notice_line(std::mem::take(
                        &mut crashes,
                    ))]));
                }
                out.push(SayBlock::Lines(lines));
            }
        }
    }
    if !crashes.is_empty() {
        out.push(SayBlock::Lines(vec![crash_notice_line(crashes)]));
    }
    out
}

fn plugin_short_name(name: &str) -> &str {
    name.strip_prefix("gray-").unwrap_or(name)
}

fn more_suffix(repeats: u32) -> String {
    if repeats > 0 {
        format!(" ({repeats} more)")
    } else {
        String::new()
    }
}

fn status_phrase(status: &str, outcome: &str) -> String {
    let friendly = gray_plugin::friendly_exit_status(status);
    if friendly == "interrupted" {
        format!("interrupted, {outcome}")
    } else {
        format!("crashed ({friendly}), {outcome}")
    }
}

fn crash_notice_line(crashes: Vec<CrashNotice>) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let bang = Style::new().fg(crate::theme::theme().error);
    let mut segments: Vec<String> = Vec::new();
    let mut run: Vec<&CrashNotice> = Vec::new();
    let flush_run = |run: &mut Vec<&CrashNotice>, segments: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        let status = &run[0].status;
        let repeats: u32 = run.iter().map(|c| c.repeats).sum();
        let seg = if run.iter().all(|c| &c.status == status) {
            let mut names: Vec<&str> = Vec::new();
            for c in run.iter() {
                let name = plugin_short_name(&c.plugin);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let names = names.join(", ");
            format!(
                "{names} {}{}",
                status_phrase(status, "restarted"),
                more_suffix(repeats)
            )
        } else {
            let mut items: Vec<(String, String, u32)> = Vec::new();
            for c in run.iter() {
                let name = plugin_short_name(&c.plugin).to_string();
                let status = gray_plugin::friendly_exit_status(&c.status);
                match items
                    .iter_mut()
                    .find(|(n, st, _)| *n == name && *st == status)
                {
                    Some(it) => it.2 += c.repeats,
                    None => items.push((name, status, c.repeats)),
                }
            }
            let items = items
                .iter()
                .map(|(n, st, r)| {
                    format!(
                        "{n} ({st}{})",
                        if *r > 0 {
                            format!(", {r} more")
                        } else {
                            String::new()
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{items} crashed, restarted")
        };
        run.clear();
        segments.push(seg);
    };
    for c in &crashes {
        if c.restarted {
            run.push(c);
            continue;
        }
        flush_run(&mut run, &mut segments);
        let why = c
            .error
            .as_deref()
            .map(|e| format!(": {e}"))
            .unwrap_or_default();
        segments.push(format!(
            "{} {}{why}{}",
            plugin_short_name(&c.plugin),
            status_phrase(&c.status, "restart failed"),
            more_suffix(c.repeats)
        ));
    }
    flush_run(&mut run, &mut segments);
    let body = segments.join("; ");
    Line::from(vec![
        Span::styled("  ", dim),
        Span::styled("!", bang),
        Span::styled(format!(" {body} · sidecar-stderr.log"), dim),
    ])
}

fn push_say(q: &mut Vec<SayEntry>, entry: SayEntry) {
    if q.len() >= MAX_SAY_QUEUE {
        q.remove(0);
    }
    q.push(entry);
}

fn queue_say_inner(entry: SayEntry) {
    if let Ok(mut q) = SAY_QUEUE.lock() {
        push_say(&mut q, entry);
    }

    request_wake();
}

pub(crate) fn queue_say(text: String) {
    if let Ok(mut tail) = CRASH_TAIL.lock()
        && tail.is_some()
        && let Ok(mut q) = SAY_QUEUE.lock()
    {
        flush_crash_tail(&mut tail, &mut q);
    }
    queue_say_inner(SayEntry::Lines(
        text.split('\n')
            .map(|l| {
                Line::from(Span::styled(
                    format!("  {l}"),
                    Style::new().add_modifier(Modifier::DIM),
                ))
            })
            .collect(),
    ));
}

pub(crate) fn take_side_answer() -> Option<SayBlock> {
    let mut q = SAY_QUEUE.lock().ok()?;
    let pos = q
        .iter()
        .position(|e| matches!(e, SayEntry::Card(t, _) if t == "btw"))?;
    let SayEntry::Card(title, text) = q.remove(pos) else {
        return None;
    };
    Some(SayBlock::Card(title, text))
}

pub(crate) fn drop_card(title: &str) {
    if let Ok(mut q) = SAY_QUEUE.lock() {
        q.retain(|e| !matches!(e, SayEntry::Card(t, _) if t == title));
    }
}

pub(crate) fn queue_card(title: String, text: String) {
    if title == "btw" && crate::stdio::is_active() {
        crate::stdio::emit(
            crate::stdio::protocol::Event::Say,
            serde_json::json!({
                "kind": "btw", "level": "info", "req": null, "turn_id": null,
                "text": crate::stdio::events::strip_ansi(&text),
            }),
        );
        return;
    }
    if title == "Recap" && !crate::presence::recap_fresh() {
        return;
    }
    if let Ok(mut q) = SAY_QUEUE.lock() {
        if title != "btw" {
            q.retain(|e| !matches!(e, SayEntry::Card(t, _) if *t == title));
        }
        push_say(&mut q, SayEntry::Card(title, text));
    }
    request_wake();
}

fn queue_crash_inner(
    tail: &mut Option<(CrashNotice, u32)>,
    q: &mut Vec<SayEntry>,
    notice: CrashNotice,
) {
    if let Some((last, n)) = tail
        && last.same_kind(&notice)
    {
        *n += 1;
        if *n < MAX_CRASH_REPEATS {
            return;
        }
        let mut summary = last.clone();
        summary.repeats = *n;
        *n = 0;
        push_say(q, SayEntry::Crash(summary));
        return;
    }
    flush_crash_tail(tail, q);
    *tail = Some((notice.clone(), 0));
    push_say(q, SayEntry::Crash(notice));
}

fn flush_crash_tail(tail: &mut Option<(CrashNotice, u32)>, q: &mut Vec<SayEntry>) {
    if let Some((mut last, n)) = tail.take()
        && n > 0
    {
        last.repeats = n;
        push_say(q, SayEntry::Crash(last));
    }
}

pub(crate) fn queue_crash(notice: CrashNotice) {
    if let Ok(mut tail) = CRASH_TAIL.lock()
        && let Ok(mut q) = SAY_QUEUE.lock()
    {
        queue_crash_inner(&mut tail, &mut q, notice);
    }

    request_wake();
}

static WAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn request_wake() {
    WAKE.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn wake_requested() -> bool {
    WAKE.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn clear_wake() {
    WAKE.store(false, std::sync::atomic::Ordering::Relaxed);
}

type BackgroundSource = (
    std::sync::Arc<dyn gray_core::agent::ToolExecutor>,
    gray_core::agent::ToolContext,
    Vec<std::sync::Arc<dyn gray_core::agent::PluginHooks>>,
);
static BACKGROUND_SOURCE: Mutex<Option<BackgroundSource>> = Mutex::new(None);

pub(crate) fn set_background_source(source: Option<BackgroundSource>) {
    *BACKGROUND_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = source;
}

pub(crate) fn background_source() -> Option<BackgroundSource> {
    BACKGROUND_SOURCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

static REPL_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) struct Restart {
    pub(crate) resume: bool,
    pub(crate) cwd: Option<std::path::PathBuf>,
}

static RESTART: Mutex<Option<Restart>> = Mutex::new(None);
static AUTO_RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_USER_INPUT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FOLDER_PINNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn request_auto_restart() {
    AUTO_RESTART.store(true, std::sync::atomic::Ordering::Release);
    request_wake();
}

pub(crate) fn auto_restart_requested() -> bool {
    AUTO_RESTART.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn clear_auto_restart() {
    AUTO_RESTART.store(false, std::sync::atomic::Ordering::Release);
}

pub(crate) fn note_user_input() {
    let ms = crate::turn_caps::process_start()
        .elapsed()
        .as_millis()
        .min(u64::MAX as u128) as u64;
    LAST_USER_INPUT_MS.store(ms.max(1), std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn idle_input_ms() -> u64 {
    let last = LAST_USER_INPUT_MS.load(std::sync::atomic::Ordering::Relaxed);
    if last == 0 {
        return u64::MAX;
    }
    let now = crate::turn_caps::process_start()
        .elapsed()
        .as_millis()
        .min(u64::MAX as u128) as u64;
    now.saturating_sub(last)
}

pub(crate) fn pin_folder() {
    FOLDER_PINNED.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn set_repl_active(on: bool) {
    REPL_ACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
    gray_core::agent::INTERACTIVE_SESSION.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn take_restart_request() -> Option<Restart> {
    RESTART.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn request_restart(params: &serde_json::Value) -> serde_json::Value {
    if !REPL_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        return serde_json::json!({"error": "host/restart: no interactive session to restart"});
    }
    let resume = params
        .get("resume")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let cwd = match str_param(params, "cwd") {
        "" => None,
        _ if FOLDER_PINNED.load(std::sync::atomic::Ordering::Relaxed) => {
            return serde_json::json!({"error": "host/restart: this session cannot change folder"});
        }
        dir => {
            let dir = std::path::PathBuf::from(dir);
            if !dir.is_absolute() || !dir.is_dir() {
                return serde_json::json!({
                    "error": format!("host/restart: {} is not an absolute path to a directory", dir.display())
                });
            }
            Some(dir)
        }
    };
    *RESTART.lock().unwrap_or_else(|e| e.into_inner()) = Some(Restart { resume, cwd });
    request_wake();
    serde_json::json!({"ok": true})
}

pub(crate) fn request_cwd(dir: std::path::PathBuf) -> Result<(), String> {
    if !REPL_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("no interactive session to move".to_string());
    }
    if FOLDER_PINNED.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("this session cannot change folder".to_string());
    }
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("not a directory: {}", dir.display()));
    }
    *RESTART.lock().unwrap_or_else(|e| e.into_inner()) = Some(Restart {
        resume: true,
        cwd: Some(dir),
    });
    request_wake();
    Ok(())
}

fn session_kind(origin: Option<&str>) -> &'static str {
    match origin {
        None => "tui",
        Some("print" | "subagent" | "nested") => "print",
        Some(_) => "gateway",
    }
}

async fn list_sessions(params: &serde_json::Value) -> serde_json::Value {
    let Some(root) = gray_sessions::session_store::default_root() else {
        return serde_json::json!({"sessions": []});
    };
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .clamp(1, 1000) as usize;
    let cwd_filter = params
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    let scan_root = root.clone();
    let live = tokio::task::spawn_blocking(move || {
        gray_sessions::session_store::running_sessions(&scan_root)
    })
    .await
    .unwrap_or_default();
    let store = gray_sessions::session_store::JsonlSessionStore::new(root);
    let mut summaries = match &cwd_filter {
        Some(c) => store.list_in(c).await,
        None => store.list().await,
    };
    summaries.retain(|s| cwd_filter.as_ref().is_none_or(|c| s.cwd == *c));
    summaries.sort_by_key(|s| std::cmp::Reverse(s.last_message_at));
    let running: std::collections::HashSet<String> =
        live.iter().map(|(id, _)| id.clone()).collect();
    let pid_of = |id: &str| live.iter().find(|(i, _)| i == id).and_then(|(_, p)| *p);
    let mut sessions: Vec<serde_json::Value> = Vec::new();
    for s in summaries
        .iter()
        .filter(|s| !crate::resume::is_empty_session(s) || running.contains(s.id.as_str()))
    {
        if sessions.len() >= limit {
            break;
        }
        let id = s.id.as_str();
        let is_running = running.contains(id);
        let interrupted =
            crate::resume::session_state(s, &running) == crate::resume::SessionState::Interrupted;
        sessions.push(serde_json::json!({
            "id": id,
            "running": is_running,
            "pid": pid_of(id),
            "cwd": s.cwd.display().to_string(),
            "kind": session_kind(s.origin.as_deref()),
            "last_active": s.last_message_at / 1000,
            "interrupted": interrupted,
            "title": s.title,
        }));
    }
    for (id, pid) in &live {
        if sessions.len() >= limit {
            break;
        }
        if !summaries.iter().any(|s| s.id.as_str() == id) && cwd_filter.is_none() {
            sessions.push(
                serde_json::json!({"id": id, "running": true, "pid": pid, "interrupted": false}),
            );
        }
    }
    serde_json::json!({"sessions": sessions})
}

static LIVE_PROVIDER: Mutex<Option<std::sync::Arc<dyn gray_core::agent::Provider>>> =
    Mutex::new(None);
static HEADLESS_SESSION: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn set_live_provider(p: Option<std::sync::Arc<dyn gray_core::agent::Provider>>) {
    *LIVE_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

pub(crate) fn set_headless_session(sid: Option<&str>) {
    *HEADLESS_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = sid.map(str::to_string);
}

fn current_session() -> Option<String> {
    live_session().or_else(|| {
        HEADLESS_SESSION
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    })
}

fn interactive() -> bool {
    REPL_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

fn str_param<'a>(params: &'a serde_json::Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn plugin_of(params: &serde_json::Value) -> String {
    let p = str_param(params, "_plugin");
    if p.is_empty() { "plugin" } else { p }.to_string()
}

fn status(params: &serde_json::Value) -> serde_json::Value {
    let key = str_param(params, "key").trim();
    if key.is_empty() {
        return serde_json::json!({"error": "host/status: missing key"});
    }
    if let Some(items) = params.get("items") {
        match serde_json::from_value(items.clone()) {
            Ok(items) => {
                crate::repl::jobs::set_watches(&format!("{}:{key}", plugin_of(params)), items)
            }
            Err(e) => return serde_json::json!({"error": format!("host/status: items: {e}")}),
        }
    }
    crate::statusline::set_status(key, str_param(params, "text").trim());
    request_wake();
    serde_json::json!({"ok": true})
}

fn notice(params: &serde_json::Value) -> serde_json::Value {
    let text = str_param(params, "text").trim();
    let action = str_param(params, "action").trim();
    let id = str_param(params, "id").trim();
    let line = if action.is_empty() {
        text.to_string()
    } else {
        format!("{text} \u{b7} {action}")
    };
    if !interactive() {
        return serde_json::json!({"shown": false});
    }
    match str_param(params, "slot") {
        "home" => {
            let Some(tui) = registered_tui() else {
                return serde_json::json!({"shown": false});
            };
            let key = format!("{}:{id}", plugin_of(params));
            let row = (!text.is_empty()).then(|| (text.replace('\n', " "), action.to_string()));
            let shown = tui
                .lock()
                .map(|mut t| t.set_home_row(key, row))
                .unwrap_or(false);
            request_wake();
            serde_json::json!({"shown": shown && !text.is_empty()})
        }
        "transcript" | "" => {
            if text.is_empty() {
                return serde_json::json!({"shown": false});
            }
            queue_say(line);
            request_wake();
            serde_json::json!({"shown": true})
        }
        other => serde_json::json!({"error": format!("host/notice: unknown slot {other}")}),
    }
}

async fn transcript(params: &serde_json::Value) -> serde_json::Value {
    let last = params
        .get("last")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 500) as usize;
    let Some(sid) = current_session() else {
        return serde_json::json!({"error": "host/transcript: no active session"});
    };
    let Some(root) = gray_sessions::session_store::default_root() else {
        return serde_json::json!({"error": "host/transcript: no session store"});
    };
    let store = gray_sessions::session_store::JsonlSessionStore::new(root);
    let entries = match store
        .load(&gray_sessions::session_store::SessionId::new(sid.clone()))
        .await
    {
        Ok((_, entries)) => entries,
        Err(_) => Vec::new(),
    };
    let mut messages: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| &e.message)
        .filter(|m| !m.injected)
        .filter_map(|m| {
            let role = match m.role {
                gray_core::message::Role::User => "user",
                gray_core::message::Role::Assistant => "assistant",
                _ => return None,
            };
            let text = m.text_content();
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            let capped: String = text.chars().take(4000).collect();
            Some(serde_json::json!({"role": role, "text": capped}))
        })
        .collect();
    let skip = messages.len().saturating_sub(last);
    messages.drain(..skip);
    serde_json::json!({"session_id": sid, "messages": messages})
}

async fn complete(params: &serde_json::Value) -> serde_json::Value {
    let prompt = str_param(params, "prompt");
    if prompt.trim().is_empty() {
        return serde_json::json!({"error": "host/complete: missing prompt"});
    }
    let provider = LIVE_PROVIDER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(provider) = provider else {
        return serde_json::json!({"error": "host/complete: no model configured"});
    };
    let system = str_param(params, "system");
    let req = gray_core::message::ChatRequest {
        system: (!system.trim().is_empty()).then(|| system.to_string()),
        messages: vec![gray_core::message::Message::user(prompt.to_string())],
        tools: Vec::new(),
        max_tokens: Some(
            params
                .get("max_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(512)
                .clamp(1, 8192) as u32,
        ),
    };
    match crate::oneshot::complete(provider, req).await {
        Ok(text) => serde_json::json!({"text": text}),
        Err(e) => serde_json::json!({"error": e}),
    }
}

fn session_title(params: &serde_json::Value) -> serde_json::Value {
    let title = str_param(params, "title").trim();
    let (Some(sid), Some(root)) = (
        current_session(),
        gray_sessions::session_store::default_root(),
    ) else {
        return serde_json::json!({"ok": false});
    };
    if title.is_empty() {
        return serde_json::json!({"ok": false});
    }
    let id = gray_sessions::session_store::SessionId::new(sid);
    if !gray_sessions::session_store::claim_auto_title(&root, &id) {
        return serde_json::json!({"ok": false});
    }
    let ok = gray_sessions::session_store::set_auto_title(&root, &id, title).unwrap_or(false);
    serde_json::json!({"ok": ok})
}

fn inject(params: &serde_json::Value) -> serde_json::Value {
    let text = str_param(params, "text").trim();
    if text.is_empty() || !interactive() {
        return serde_json::json!({"ok": false});
    }
    let (Some(sid), Ok(home)) = (live_session(), crate::setup::gray_home()) else {
        return serde_json::json!({"ok": false});
    };
    let Some(dir) = crate::session_mailbox::session_inbox(&home, &sid) else {
        return serde_json::json!({"ok": false});
    };
    let body = serde_json::json!({"card": plugin_of(params), "prompt": text}).to_string();
    let ok = crate::session_mailbox::write_entry(&dir, &body).is_ok();
    request_wake();
    serde_json::json!({"ok": ok})
}

static NEW_SESSION: Mutex<Option<(String, String)>> = Mutex::new(None);

fn new_session(params: &serde_json::Value) -> serde_json::Value {
    let text = str_param(params, "text").trim();
    let sid = str_param(params, "session");
    let ok = !text.is_empty()
        && interactive()
        && !crate::stdio::is_active()
        && live_session().as_deref() == Some(sid);
    if ok {
        *NEW_SESSION.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((sid.to_string(), text.to_string()));
        request_wake();
    }
    serde_json::json!({"ok": ok})
}

pub(crate) fn take_new_session(sid: Option<&str>) -> Option<String> {
    let (from, text) = NEW_SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()?;
    (sid == Some(from.as_str())).then_some(text)
}

static CONTROL: Mutex<Option<(String, crate::repl::Control)>> = Mutex::new(None);

fn control(params: &serde_json::Value) -> serde_json::Value {
    use crate::repl::{Control, ControlStep};
    let sid = str_param(params, "session");
    if !interactive() || sid.is_empty() {
        return serde_json::json!({"ok": false, "error": "only an open chat can be changed"});
    }
    let given = |key: &str| {
        let text = str_param(params, key).trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    let step = match str_param(params, "step") {
        "" => ControlStep::Stay,
        "compact" => ControlStep::Compact,
        "start_over" => ControlStep::StartOver,
        "back" => ControlStep::Back,
        other => {
            return serde_json::json!({"ok": false, "error": format!("unknown step {other}")});
        }
    };
    let wanted = Control {
        model: given("model"),
        effort: given("effort"),
        step,
        then: given("then").unwrap_or_default(),
    };
    if wanted.step == ControlStep::StartOver && wanted.then.is_empty() {
        return serde_json::json!({"ok": false, "error": "starting over needs a note in `then`"});
    }
    *CONTROL.lock().unwrap_or_else(|e| e.into_inner()) = Some((sid.to_string(), wanted));
    serde_json::json!({"ok": true})
}

pub(crate) fn take_control(sid: Option<&str>) -> Option<crate::repl::Control> {
    let (from, wanted) = CONTROL.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    (sid == Some(from.as_str())).then_some(wanted)
}

fn ghost(params: &serde_json::Value) -> serde_json::Value {
    if !interactive() {
        return serde_json::json!({"ok": false});
    }
    crate::ghost::set(str_param(params, "text"));
    serde_json::json!({"ok": true})
}

fn link_rules(params: &serde_json::Value) -> serde_json::Value {
    let rules: Vec<(String, String)> = params
        .get("rules")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some((
                r.get("pattern")?.as_str()?.to_string(),
                r.get("url")?.as_str()?.to_string(),
            ))
        })
        .collect();
    match crate::composer::transcript::linkify::set_rules(&plugin_of(params), &rules) {
        Ok(()) => serde_json::json!({"ok": true}),
        Err(e) => serde_json::json!({"ok": false, "error": format!("host/link_rules: {e}")}),
    }
}

async fn plugin_install(params: &serde_json::Value) -> serde_json::Value {
    let spec = str_param(params, "spec").trim().to_string();
    if !interactive() {
        return serde_json::json!({"ok": false, "message": "needs an interactive session"});
    }
    if spec.is_empty() {
        return serde_json::json!({"ok": false, "message": "missing spec"});
    }
    let home = match crate::plugin_cli::home() {
        Ok(h) => h,
        Err(e) => return serde_json::json!({"ok": false, "message": format!("{e:#}")}),
    };
    match crate::plugin_cli::install_spec_consent(&home, &spec).await {
        Ok(lines) => serde_json::json!({"ok": true, "message": lines.join("\n")}),
        Err(e) => serde_json::json!({"ok": false, "message": format!("install failed: {e:#}")}),
    }
}

pub(crate) fn provider_handler() -> HostHandler {
    std::sync::Arc::new(|method: String, params: serde_json::Value| {
        Box::pin(async move {
            if method != "host/cache_warmed" {
                return serde_json::json!({"error": format!("no host handler for {method}")});
            }
            let session = str_param(&params, "session");
            let ok = live_session().as_deref() == Some(session);
            if ok {
                crate::repl::session::note_prefix_warm(session);
                if crate::stdio::is_active() {
                    crate::stdio::cache_warmed();
                }
            }
            serde_json::json!({"ok": ok})
        })
    })
}

static LIVE_SESSION: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn set_live_session(sid: Option<&str>) {
    if let Ok(mut s) = LIVE_SESSION.lock() {
        *s = sid.map(str::to_string);
    }
}

pub(crate) fn live_session() -> Option<String> {
    LIVE_SESSION.lock().ok().and_then(|s| s.clone())
}

pub fn default_handler(cwd: PathBuf) -> HostHandler {
    std::sync::Arc::new(move |method: String, params: serde_json::Value| {
        let cwd = cwd.clone();
        let fut: std::pin::Pin<Box<dyn std::future::Future<Output = serde_json::Value> + Send>> =
            Box::pin(async move {
                match method.as_str() {
                    "host/background" => match background(params) {
                        Ok(()) => serde_json::json!({"ok": true}),
                        Err(e) => serde_json::json!({"error": format!("{e:#}")}),
                    },
                    HOST_SAY => {
                        if params.get("kind").and_then(|k| k.as_str()) == Some("plugin_crash") {
                            queue_crash(CrashNotice {
                                plugin: params
                                    .get("plugin")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("plugin")
                                    .to_string(),
                                status: params
                                    .get("status")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("exited")
                                    .to_string(),
                                restarted: params
                                    .get("restarted")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(true),
                                error: params
                                    .get("error")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string),
                                repeats: 0,
                            });
                        } else if let Some(text) = params.get("text").and_then(|t| t.as_str())
                            && !text.trim().is_empty()
                        {
                            match params.get("card").and_then(|c| c.as_str()) {
                                Some(title) if !title.trim().is_empty() => {
                                    queue_card(title.trim().to_string(), text.to_string())
                                }
                                _ => queue_say(text.to_string()),
                            }
                        }
                        serde_json::json!({"ok": true})
                    }
                    "host/restart" => request_restart(&params),
                    "host/sessions" => list_sessions(&params).await,
                    "host/notice" => notice(&params),
                    "host/status" => status(&params),
                    "host/transcript" => transcript(&params).await,
                    "host/complete" => complete(&params).await,
                    "host/session_title" => session_title(&params),
                    "host/inject" => inject(&params),
                    "host/new_session" => new_session(&params),
                    "host/control" => control(&params),
                    "host/ghost" => ghost(&params),
                    "host/link_rules" => link_rules(&params),
                    "host/notify" => {
                        let ok = crate::term_signals::notify(
                            str_param(&params, "title"),
                            str_param(&params, "body"),
                        );
                        serde_json::json!({"ok": ok})
                    }
                    "host/plugin_install" => plugin_install(&params).await,
                    HOST_ASK => crate::ask::handle_ask(params).await,
                    HOST_RUN => {
                        let prompt = params
                            .get("prompt")
                            .and_then(|p| p.as_str())
                            .unwrap_or("")
                            .to_string();
                        if prompt.trim().is_empty() {
                            return serde_json::json!({"error": "host/run: missing prompt"});
                        }
                        gray_plugin::host::run_prompt_child(&cwd, &prompt).await
                    }
                    _ => serde_json::json!({"error": format!("unknown host method {method}")}),
                }
            });
        fut
    })
}
