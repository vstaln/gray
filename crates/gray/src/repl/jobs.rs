use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gray_core::agent::{BackgroundJob, PluginHooks, ToolContext, ToolExecutor};

use crate::setup::{ManagerItem, ManagerSpec, run_install_manager};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wake {
    pub id: String,
    pub name: String,
    pub at: i64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct Watch {
    id: String,
    title: String,
    #[serde(default)]
    session: String,
    started_at: i64,
    #[serde(default)]
    updated_at: Option<i64>,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    output: String,
    #[serde(default)]
    stop: String,
}

static WATCHES: Mutex<std::collections::BTreeMap<String, Vec<Watch>>> =
    Mutex::new(std::collections::BTreeMap::new());

pub(crate) fn set_watches(owner: &str, watches: Vec<Watch>) {
    let mut all = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    if watches.is_empty() {
        all.remove(owner);
    } else {
        all.insert(owner.to_string(), watches);
    }
}

fn session_watches(sid: Option<&str>) -> Vec<Watch> {
    let all = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    all.values()
        .flatten()
        .filter(|w| w.session.is_empty() || Some(w.session.as_str()) == sid)
        .cloned()
        .collect()
}

pub(crate) fn watch_rows(sid: Option<&str>) -> Vec<serde_json::Value> {
    let now = gray_core::time::now_secs() as i64;
    let all = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .flat_map(|(owner, watches)| watches.iter().map(move |w| (owner, w)))
        .filter(|(_, w)| w.session.is_empty() || Some(w.session.as_str()) == sid)
        .map(|(owner, w)| {
            serde_json::json!({
                "id": w.id,
                "title": w.title,
                "status": owner.split_once(':').map_or("", |(_, key)| key),
                "command": w.detail,
                "elapsed_ms": now.saturating_sub(w.started_at).max(0) * 1000,
                "stopping": false,
                "output": w.output,
            })
        })
        .collect()
}

fn stop_watch(hooks: &[Arc<dyn PluginHooks>], id: &str, sid: Option<&str>) -> anyhow::Result<()> {
    tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(end_watch(hooks, id, sid))
    })
}

pub(crate) async fn end_watch(
    hooks: &[Arc<dyn PluginHooks>],
    id: &str,
    sid: Option<&str>,
) -> anyhow::Result<()> {
    let watch = session_watches(sid)
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| anyhow::anyhow!("{id} has already ended"))?;
    let (name, argv, raw) = super::split_plugin_command(&watch.stop)
        .ok_or_else(|| anyhow::anyhow!("{} cannot be stopped from here", watch.title))?;
    super::run_plugin_command(hooks, &name, argv, Some(raw))
        .await
        .ok_or_else(|| anyhow::anyhow!("{name} did not answer"))?;
    let mut all = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    for watches in all.values_mut() {
        watches.retain(|w| w.id != id);
    }
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
struct ListedJob {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    deliver: serde_json::Value,
    #[serde(default)]
    origin: Option<ListedOrigin>,
    #[serde(default)]
    next_run_at: Option<i64>,
}

#[derive(Debug, serde::Deserialize)]
struct ListedOrigin {
    platform: String,
    chat: String,
}

fn session_wakes(jobs: &[ListedJob], sid: &str) -> Vec<Wake> {
    let mut wakes: Vec<Wake> = jobs
        .iter()
        .filter(|j| {
            j.enabled.unwrap_or(true)
                && j.state.as_deref().unwrap_or("active") == "active"
                && j.deliver.as_str() == Some("origin")
                && j.origin.as_ref().is_some_and(|o| {
                    o.platform == crate::session_mailbox::SESSION_PLATFORM && o.chat == sid
                })
        })
        .filter_map(|j| {
            Some(Wake {
                id: j.id.clone(),
                name: j.name.clone(),
                at: j.next_run_at?,
            })
        })
        .collect();
    wakes.sort_by_key(|w| w.at);
    wakes
}

fn until(secs: i64) -> String {
    match secs {
        s if s <= 0 => "now".to_string(),
        s if s < 60 => format!("{s}s"),

        s if s < 3600 => format!("{}m", (s + 59) / 60),
        s if s < 86_400 => match (s / 3600, (s % 3600) / 60) {
            (h, 0) => format!("{h}h"),
            (h, m) => format!("{h}h {m}m"),
        },
        s => match (s / 86_400, (s % 86_400) / 3600) {
            (d, 0) => format!("{d}d"),
            (d, h) => format!("{d}d {h}h"),
        },
    }
}

fn age(secs: u64) -> String {
    match (secs / 3600, (secs % 3600) / 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

fn in_or_now(secs: i64) -> String {
    match until(secs) {
        now if now == "now" => now,
        t => format!("in {t}"),
    }
}

pub(crate) fn footer_label(jobs: usize, wakes: &[Wake], now: i64) -> Option<String> {
    let mut parts = Vec::new();
    match jobs {
        0 => {}
        1 => parts.push("1 job".to_string()),
        n => parts.push(format!("{n} jobs")),
    }
    if let Some(next) = wakes.first() {
        let when = in_or_now(next.at - now);
        parts.push(match wakes.len() {
            1 => format!("wake {when}"),
            n => format!("{n} wakes  next {when}"),
        });
    }
    (!parts.is_empty()).then(|| parts.join("  "))
}

const JOB_COMMAND_CHARS: usize = 72;

fn job_row(job: &BackgroundJob) -> String {
    let full =
        gray_tools::shell::label::core_command(gray_tools::shell::label::headline(&job.command))
            .command;
    let first = full.lines().next().unwrap_or_default();
    let mut shown: String = first.chars().take(JOB_COMMAND_CHARS).collect();
    if shown.len() < full.trim_end().len() {
        shown.push('\u{2026}');
    }
    let state = if job.stopping { "stopping  " } else { "" };
    format!("{shown}  {state}{}", age(job.elapsed.as_secs()))
}

fn wake_row(wake: &Wake, now: i64) -> String {
    format!(
        "wake {} ({}) \u{2014} {}",
        wake.name,
        &wake.id[..8.min(wake.id.len())],
        in_or_now(wake.at - now)
    )
}

fn watch_row(watch: &Watch, now: i64) -> String {
    let running = until((now - watch.started_at).max(1));
    match watch.updated_at {
        Some(at) => format!(
            "{}  {running}  updated {} ago",
            watch.title,
            until((now - at).max(1))
        ),
        None => format!("{}  {running}  no updates yet", watch.title),
    }
}

pub(crate) fn items(
    jobs: &[BackgroundJob],
    watches: &[Watch],
    wakes: &[Wake],
    now: i64,
) -> Vec<ManagerItem> {
    let job_items = jobs.iter().map(|j| ManagerItem {
        name: format!("job:{}", j.id),
        row: job_row(j),
        lit: !j.stopping,
        read_only: j.stopping,
        open: true,
    });
    let watch_items = watches.iter().map(|w| ManagerItem {
        name: format!("watch:{}", w.id),
        row: watch_row(w, now),
        lit: true,
        read_only: w.stop.is_empty(),
        open: true,
    });
    let wake_items = wakes.iter().map(|w| ManagerItem {
        name: format!("wake:{}", w.id),
        row: wake_row(w, now),
        lit: true,
        read_only: false,
        open: false,
    });
    job_items.chain(watch_items).chain(wake_items).collect()
}

pub(crate) fn dashboard(
    jobs: &[BackgroundJob],
    watches: &[Watch],
    wakes: &[Wake],
    now: i64,
) -> String {
    if jobs.is_empty() && watches.is_empty() && wakes.is_empty() {
        return JOBS_SPEC.empty_hint.to_string();
    }
    jobs.iter()
        .map(job_row)
        .chain(watches.iter().map(|w| watch_row(w, now)))
        .chain(wakes.iter().map(|w| wake_row(w, now)))
        .collect::<Vec<_>>()
        .join("\n")
}

const JOBS_SPEC: ManagerSpec = ManagerSpec {
    title: "Background",
    empty_hint: "Nothing is running in the background.",
    error_verb: "stop failed",
    action: "stop",
};

const WAKES_STALE_AFTER: Duration = Duration::from_secs(60);

const WAKES_FAILED_RETRY: Duration = Duration::from_secs(30);

struct WakesCache {
    home: PathBuf,
    sid: String,
    stamp: Option<std::time::SystemTime>,
    fetched: Instant,
    wakes: Vec<Wake>,
}

static WAKES_CACHE: Mutex<Option<WakesCache>> = Mutex::new(None);
static WAKES_FETCH_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn jobs_stamp(home: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(home.join("cron").join("jobs.json"))
        .and_then(|m| m.modified())
        .ok()
}

fn run_with_timeout(
    cmd: &mut std::process::Command,
    limit: Duration,
) -> Option<std::process::Output> {
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let stdout_reader = std::thread::spawn(move || {
        let mut stdout = stdout;
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut stderr = stderr;
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if started.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    Some(std::process::Output {
        status,
        stdout: stdout_reader.join().ok()?,
        stderr: stderr_reader.join().ok()?,
    })
}

fn cron_list_json(home: &Path) -> Option<Vec<u8>> {
    let exe = crate::update::exe_watch::on_disk_exe()
        .or_else(|_| std::env::current_exe())
        .ok()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["cron", "list", "--json"])
        .env("GRAY_HOME", home)
        .stdin(std::process::Stdio::null());
    let out = run_with_timeout(&mut cmd, Duration::from_secs(5))?;
    out.status.success().then_some(out.stdout)
}

fn wakes_from_json(body: &[u8], sid: &str) -> Vec<Wake> {
    let rows = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("jobs").and_then(|j| j.as_array()).cloned())
        .unwrap_or_default();
    let jobs: Vec<ListedJob> = rows
        .iter()
        .filter_map(|r| serde_json::from_value(r.clone()).ok())
        .collect();
    session_wakes(&jobs, sid)
}

pub(crate) fn load_wakes(home: &Path, sid: Option<&str>) -> Vec<Wake> {
    let Some(sid) = sid else {
        return Vec::new();
    };
    let stamp = jobs_stamp(home);
    if stamp.is_none() {
        return Vec::new();
    }
    {
        let cache = WAKES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref() {
            let fresh =
                c.stamp == stamp && (stamp.is_none() || c.fetched.elapsed() <= WAKES_STALE_AFTER);
            if c.home == home && c.sid == sid && fresh {
                return c.wakes.clone();
            }
        }
    }
    let Some(body) = cron_list_json(home) else {
        if !WAKES_FETCH_FAILED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!(
                target: "gray_agent",
                "cron list unavailable — keeping the last known wakes and retrying shortly"
            );
        }
        let mut cache = WAKES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let wakes = cache
            .as_ref()
            .filter(|c| c.home == home && c.sid == sid)
            .map(|c| c.wakes.clone())
            .unwrap_or_default();
        *cache = Some(WakesCache {
            home: home.to_path_buf(),
            sid: sid.to_string(),
            stamp,
            fetched: Instant::now()
                .checked_sub(WAKES_STALE_AFTER.saturating_sub(WAKES_FAILED_RETRY))
                .unwrap_or_else(Instant::now),
            wakes: wakes.clone(),
        });
        return wakes;
    };
    WAKES_FETCH_FAILED.store(false, std::sync::atomic::Ordering::Relaxed);
    let wakes = wakes_from_json(&body, sid);
    *WAKES_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(WakesCache {
        home: home.to_path_buf(),
        sid: sid.to_string(),
        stamp,
        fetched: Instant::now(),
        wakes: wakes.clone(),
    });
    wakes
}

pub(crate) fn remove(
    exec: Option<&dyn ToolExecutor>,
    ctx: &ToolContext,
    home: &Path,
    name: &str,
) -> anyhow::Result<()> {
    if let Some(id) = name.strip_prefix("job:") {
        anyhow::ensure!(
            exec.is_some_and(|e| e.cancel_background(ctx, id)),
            "job {id} is not running \u{2014} it may have just finished"
        );
        return Ok(());
    }
    if let Some(id) = name.strip_prefix("wake:") {
        anyhow::ensure!(
            remove_wake(home, id)?,
            "unknown wake {id:?} \u{2014} it may have already fired"
        );
        return Ok(());
    }
    anyhow::bail!("not a job or a wake: {name}")
}

pub(crate) fn remove_wake(home: &Path, id: &str) -> anyhow::Result<bool> {
    let removed = cron_remove(home, id)?;
    if removed {
        *WAKES_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    Ok(removed)
}

fn cron_remove(home: &Path, id: &str) -> anyhow::Result<bool> {
    let exe = crate::update::exe_watch::on_disk_exe().or_else(|_| std::env::current_exe())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["cron", "remove", id])
        .env("GRAY_HOME", home)
        .stdin(std::process::Stdio::null());
    let out = run_with_timeout(&mut cmd, Duration::from_secs(15))
        .ok_or_else(|| anyhow::anyhow!("`gray cron remove` timed out"))?;
    if out.status.success() {
        return Ok(true);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("unknown cron job") {
        return Ok(false);
    }
    let detail = stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.strip_prefix("Error: ").unwrap_or(l))
        .unwrap_or("`gray cron remove` failed");
    anyhow::bail!("{detail}")
}

pub(crate) fn show(
    shared: Option<&crate::composer::SharedTui>,
    home: &Path,
    exec: Option<Arc<dyn ToolExecutor>>,
    hooks: &[Arc<dyn PluginHooks>],
    ctx: ToolContext,
) {
    let jobs = exec
        .as_ref()
        .map(|e| e.background_jobs(&ctx))
        .unwrap_or_default();
    let watches = session_watches(ctx.session_id.as_deref());
    let wakes = load_wakes(home, ctx.session_id.as_deref());
    let idle = jobs.is_empty() && watches.is_empty() && wakes.is_empty();
    let Some(tui) = shared.filter(|_| !idle) else {
        super::say(
            shared,
            &dashboard(&jobs, &watches, &wakes, gray_core::time::now_secs() as i64),
        );
        return;
    };
    let bg = tui.lock().expect("tui lock").snapshot();
    match super::with_modal_sync(shared, || run_jobs_modal(Some(&bg), home, exec, hooks, ctx)) {
        Ok(true) => super::say(shared, "background work updated"),
        Ok(false) => {}
        Err(e) => super::say_err(shared, &format!("jobs picker failed: {e}")),
    }
}

pub(crate) fn run_jobs_modal(
    bg: Option<&crate::setup::BackgroundSnapshot>,
    home: &Path,
    exec: Option<Arc<dyn ToolExecutor>>,
    hooks: &[Arc<dyn PluginHooks>],
    ctx: ToolContext,
) -> anyhow::Result<bool> {
    let sid = ctx.session_id.clone();
    let list = || {
        exec.as_ref()
            .map(|e| e.background_jobs(&ctx))
            .unwrap_or_default()
    };
    let mut changed = false;
    let mut selected: Option<String> = None;
    loop {
        let (stopped, open) = run_install_manager(
            bg,
            &JOBS_SPEC,
            || {
                let wakes = load_wakes(home, sid.as_deref());
                items(
                    &list(),
                    &session_watches(sid.as_deref()),
                    &wakes,
                    gray_core::time::now_secs() as i64,
                )
            },
            |name| match name.strip_prefix("watch:") {
                Some(id) => stop_watch(hooks, id, sid.as_deref()),
                None => remove(exec.as_deref(), &ctx, home, name),
            },
            selected.as_deref(),
        )?;
        changed |= stopped;
        let Some(name) = open else {
            return Ok(changed);
        };
        let snapshot = bg
            .cloned()
            .unwrap_or_else(crate::setup::BackgroundSnapshot::default_initial);
        if let Some(watch) = session_watches(sid.as_deref())
            .into_iter()
            .find(|w| name.strip_prefix("watch:") == Some(w.id.as_str()))
        {
            let mut pages = || {
                let live = session_watches(sid.as_deref())
                    .into_iter()
                    .find(|w| w.id == watch.id);
                let shown = live.as_ref().unwrap_or(&watch);
                vec![text_page(&shown.title, &shown.detail, &shown.output)]
            };
            super::pager::run_pager(pages(), Some(&mut pages), &snapshot, true)?;
        }
        if let Some(job) = list()
            .into_iter()
            .find(|j| name.strip_prefix("job:") == Some(j.id.as_str()))
        {
            let mut pages = || vec![output_page(&job)];
            super::pager::run_pager(pages(), Some(&mut pages), &snapshot, true)?;
        }
        selected = Some(name);
    }
}

const OUTPUT_TAIL_BYTES: u64 = 64 * 1024;

fn output_page(job: &BackgroundJob) -> super::pager::PagerPage {
    use std::io::{Seek, SeekFrom};

    let mut bytes = Vec::new();
    let read = std::fs::File::open(&job.log).and_then(|mut file| {
        let start = file.metadata()?.len().saturating_sub(OUTPUT_TAIL_BYTES);
        file.seek(SeekFrom::Start(start))?;
        file.take(OUTPUT_TAIL_BYTES).read_to_end(&mut bytes)
    });
    let output = match read {
        Ok(_) => crate::tui::strip_ansi(&String::from_utf8_lossy(&bytes)),
        Err(e) => format!("could not read {}: {e}", job.log.display()),
    };
    text_page(&job.id, &job.command, &output)
}

fn text_page(tab: &str, command: &str, output: &str) -> super::pager::PagerPage {
    use ratatui::style::Style;
    use ratatui::text::{Line, Span};

    let theme = crate::theme::theme();
    let width = crossterm::terminal::size()
        .map_or(84, |(cols, _)| usize::from(cols.saturating_sub(6)))
        .clamp(20, 84);
    let styled = |text: &str, color| {
        crate::composer::transcript::wrap_styled_line(
            Line::from(Span::styled(
                text.replace('\t', "    "),
                Style::default().fg(color),
            )),
            width,
        )
    };
    let lines = command
        .lines()
        .flat_map(|line| styled(line, theme.text_dim))
        .chain([Line::default()])
        .chain(output.lines().flat_map(|line| {
            let shown = line.trim_end_matches('\r').rsplit('\r').next();
            styled(shown.unwrap_or_default(), theme.text_body)
        }))
        .collect();
    super::pager::PagerPage {
        tab: tab.to_string(),
        lines,
    }
}

pub(crate) fn spawn_footer_poller() {
    tokio::spawn(async move {
        let home = crate::setup::gray_home().ok();
        let mut shown: Option<String> = None;
        let mut wakes: Vec<Wake> = Vec::new();
        let mut wakes_for: Option<String> = None;
        let mut tick = 0u64;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tick = tick.wrapping_add(1);
            let source = crate::host::background_source();
            let jobs = source
                .as_ref()
                .map_or(0, |(exec, ctx, _)| exec.background_jobs(ctx).len());

            let sid = crate::host::live_session();
            if tick.is_multiple_of(5) || sid != wakes_for {
                if let Some(h) = home.clone() {
                    let sid_for_load = sid.clone();
                    if let Ok(loaded) =
                        tokio::task::spawn_blocking(move || load_wakes(&h, sid_for_load.as_deref()))
                            .await
                    {
                        wakes = loaded;
                    }
                } else {
                    wakes = Vec::new();
                }
                wakes_for = sid;
            }
            let label = footer_label(jobs, &wakes, gray_core::time::now_secs() as i64);
            if label == shown {
                continue;
            }
            let Some(shared) = crate::host::registered_tui() else {
                continue;
            };

            if let Ok(mut tui) = shared.try_lock() {
                tui.set_background_work(label.clone());
                shown = label;
            }
        }
    });
}

pub(crate) fn session_ctx(cwd: &Path, sid: Option<&str>) -> ToolContext {
    ToolContext {
        cwd: cwd.to_path_buf(),
        cancel: tokio_util::sync::CancellationToken::new(),
        session_id: sid.map(str::to_string),
    }
}

const QUIT_CONFIRM_WINDOW: Duration = Duration::from_secs(10);

static QUIT_ARMED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

pub(crate) fn quit_warning(running: &[BackgroundJob], armed: bool) -> Option<String> {
    if running.is_empty() || armed {
        return None;
    }
    let names: Vec<&str> = running.iter().map(|j| j.id.as_str()).collect();
    let count = match running.len() {
        1 => "1 background job is".to_string(),
        n => format!("{n} background jobs are"),
    };
    Some(format!(
        "{count} still running ({}). Quit again within {}s to stop {} and exit, or /jobs to manage.",
        names.join(", "),
        QUIT_CONFIRM_WINDOW.as_secs(),
        if running.len() == 1 { "it" } else { "them" },
    ))
}

pub(crate) fn confirm_quit(exec: Option<&dyn ToolExecutor>, ctx: &ToolContext) -> Option<String> {
    let running = exec.map(|e| e.background_jobs(ctx)).unwrap_or_default();
    let mut armed_at = QUIT_ARMED_AT.lock().unwrap_or_else(|e| e.into_inner());
    let armed = armed_at.is_some_and(|t| t.elapsed() < QUIT_CONFIRM_WINDOW);
    let warning = quit_warning(&running, armed);
    *armed_at = warning.as_ref().map(|_| std::time::Instant::now());
    warning
}

fn cancel_running(exec: &dyn ToolExecutor, ctx: &ToolContext) -> bool {
    let running = exec.background_jobs(ctx);
    if running.is_empty() {
        return false;
    }
    for job in &running {
        exec.cancel_background(ctx, &job.id);
    }
    true
}

pub(crate) async fn stop_all(exec: &dyn ToolExecutor, ctx: &ToolContext) {
    if !cancel_running(exec, ctx) {
        return;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while !exec.background_jobs(ctx).is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(crate) fn stop_all_blocking() {
    let Some((exec, ctx, _)) = crate::host::background_source() else {
        return;
    };
    if !cancel_running(exec.as_ref(), &ctx) {
        return;
    }
    let deadline = std::time::Instant::now() + Duration::from_millis(1500);
    while !exec.background_jobs(&ctx).is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}
