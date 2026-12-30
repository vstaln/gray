use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::providers::InstalledProvider;
use crate::text_width::fit_chars;

use super::catalog::{AuthEntry, PluginAuthPool};

pub(super) const LIST_TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const USAGE_TIMEOUT: Duration = Duration::from_secs(25);
pub(super) const CMD_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const RED: Color = Color::Rgb(232, 112, 112);
const CELLS: usize = 10;

pub(crate) fn cli_argvs() -> HashMap<String, Vec<String>> {
    let Ok(home) = super::catalog::gray_home() else {
        return HashMap::new();
    };
    let Ok(lock) = gray_plugin::lock::LockFile::load(&gray_plugin::lock::lock_path(&home)) else {
        return HashMap::new();
    };
    lock.plugins
        .into_iter()
        .filter(|(_, e)| e.enabled)
        .filter_map(|(name, e)| {
            let argv = e
                .cli_argv
                .filter(|a| !a.is_empty())
                .or_else(|| Some(e.argv).filter(|a| !a.is_empty()))?;
            Some((name, argv))
        })
        .collect()
}

pub(crate) fn gray_bin() -> std::ffi::OsString {
    std::env::current_exe()
        .map(Into::into)
        .unwrap_or_else(|_| "gray".into())
}

fn first_err_line(stderr: &[u8], fallback: &str) -> String {
    let err = String::from_utf8_lossy(stderr);
    err.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.trim_start_matches("error: ").to_string())
        .unwrap_or_else(|| fallback.to_string())
}

pub(crate) fn run(argv: &[String], args: &[&str], timeout: Duration) -> Result<String, String> {
    let (prog, base) = argv.split_first().ok_or("empty argv")?;
    let launch =
        crate::plugin_cli::plugin_launch(prog, base).map_err(|e| format!("spawn: {e:#}"))?;
    let mut stdout = tempfile::tempfile().map_err(|e| format!("stdout: {e}"))?;
    let mut stderr = tempfile::tempfile().map_err(|e| format!("stderr: {e}"))?;
    let mut command = std::process::Command::new(&launch.program);
    command.args(&launch.args);
    if let Some((key, value)) = launch.path {
        command.env(key, value);
    }
    let mut child = command
        .args(args)
        .env("GRAY_BIN", gray_bin())
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(|e| format!("stdout: {e}"))?)
        .stderr(stderr.try_clone().map_err(|e| format!("stderr: {e}"))?)
        .spawn()
        .map_err(|e| format!("spawn: {e}"))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            Err(e) => return Err(format!("wait: {e}")),
        }
    };
    let output = if status.success() {
        &mut stdout
    } else {
        &mut stderr
    };
    let mut bytes = Vec::new();
    output
        .rewind()
        .and_then(|()| output.read_to_end(&mut bytes))
        .map_err(|e| format!("read output: {e}"))?;
    if !status.success() {
        return Err(first_err_line(&bytes, "command failed"));
    }
    Ok(String::from_utf8_lossy(&bytes).trim().to_string())
}

pub(super) fn run_json(argv: &[String], args: &[&str], timeout: Duration) -> Result<Value, String> {
    let out = run(argv, args, timeout)?;
    serde_json::from_str(&out).map_err(|e| format!("bad account json: {e}"))
}

pub(crate) struct UsageEntry {
    label: Option<String>,
    card: Option<Value>,
    error: Option<String>,
}

fn fetch_usage(
    argv: &[String],
    fresh: bool,
    label: Option<&str>,
) -> Result<Vec<UsageEntry>, String> {
    let mut args = vec!["account", "usage", "--json"];
    if fresh {
        args.push("--fresh");
    }
    args.extend(label);
    let doc = run_json(argv, &args, USAGE_TIMEOUT)?;
    if let Some(provider) = doc["provider"].as_str().or_else(|| doc["plugin"].as_str()) {
        crate::usage_cache::record_usage(provider, &doc["accounts"]);
    }
    let list = doc["accounts"]
        .as_array()
        .ok_or("usage reply has no accounts list")?;
    Ok(list
        .iter()
        .map(|a| UsageEntry {
            label: a["label"].as_str().map(str::to_string),
            card: a["usage"].is_object().then(|| a["usage"].clone()),
            error: a["error"].as_str().map(str::to_string),
        })
        .collect())
}

fn auth_error(e: &str) -> bool {
    let e = e.to_lowercase();
    [
        "401",
        "403",
        "unauthorized",
        "expired",
        "not logged in",
        "login required",
        "invalid token",
    ]
    .iter()
    .any(|w| e.contains(w))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn iso_epoch(s: &str) -> Option<i64> {
    let (date, rest) = s.split_once(['T', ' '])?;
    let mut ymd = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let cut = rest.find(['Z', '+', '-', '.']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(cut);
    let mut hms = clock.split(':').map(|p| p.parse::<i64>().ok());
    let (hh, mi) = (hms.next()??, hms.next()??);
    let ss = hms.next().unwrap_or(Some(0))?;
    let zone = zone.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.as_bytes().first().copied() {
        None | Some(b'Z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let (oh, om) = zone[1..].split_once(':')?;
            let secs = oh.parse::<i64>().ok()? * 3_600 + om.parse::<i64>().ok()? * 60;
            if sign == b'+' { secs } else { -secs }
        }
        _ => return None,
    };
    Some(days_from_civil(y, m, d) * 86_400 + hh * 3_600 + mi * 60 + ss - offset)
}

fn countdown(resets_at: &str, now: i64) -> Option<String> {
    let left = iso_epoch(resets_at)? - now;
    if left <= 0 {
        return None;
    }
    Some(if left >= 86_400 {
        format!("{}d", left / 86_400)
    } else if left >= 3_600 {
        format!("{}h{:02}", left / 3_600, left % 3_600 / 60)
    } else {
        format!("{}m", left / 60)
    })
}

struct Gauge {
    label: String,
    pct: f64,
    reset: Option<String>,
}

fn gauge(w: &Value, now: i64) -> Option<Gauge> {
    Some(Gauge {
        label: match w["label"].as_str() {
            Some(label) => label.to_string(),
            None => w["id"].as_str()?.to_string(),
        },
        pct: w["used_percent"].as_f64()?,
        reset: w["resets_at"].as_str().and_then(|at| countdown(at, now)),
    })
}

fn gauges(card: &Value) -> Vec<Gauge> {
    let now = crate::usage_cache::now();
    card["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| gauge(w, now))
        .collect()
}

pub(crate) fn pct_color(pct: f64) -> Color {
    let t = crate::theme::theme();
    if pct >= 90.0 {
        RED
    } else if pct >= 70.0 {
        t.accent
    } else {
        t.text_muted
    }
}

enum Msg {
    List(Result<Value, String>),
    Usage(Result<Vec<UsageEntry>, String>),
}

struct PluginState {
    argv: Vec<String>,
    generation: u64,
    list: Option<Result<Value, String>>,
    usage: Option<Result<Vec<UsageEntry>, String>>,
    usage_busy: bool,
}

pub(crate) enum Tag {
    Pct(f64),
    Loading(Option<f64>),
    Expired,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Source {
    Cli(String),
    Vault(String),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Login(Option<String>),
    Add,
}

pub(crate) struct Strip {
    pub(crate) source: Source,
    pub(crate) items: Vec<Item>,
}

impl Strip {
    pub(crate) fn plugin(&self) -> Option<&str> {
        match &self.source {
            Source::Cli(p) => Some(p),
            Source::Vault(_) => None,
        }
    }
}

enum LoginUsage<'a> {
    Pending,
    Card(&'a Value),
    Failed(&'a str),
    Unknown,
}

fn window_pct(window: &crate::usage_cache::Window) -> f64 {
    window.last_seen_pct.unwrap_or(100.0)
}

fn age_ago(seen_at: i64) -> String {
    if seen_at <= 0 {
        return "age unknown".to_string();
    }
    crate::resume::format_relative(seen_at as u64 * 1000)
}

fn family_pct(seen: Vec<(Option<String>, f64)>) -> Option<f64> {
    let worst = seen.iter().map(|(_, pct)| *pct).reduce(f64::max)?;
    if seen.iter().any(|(family, _)| family.is_none()) {
        return Some(worst);
    }
    let mut families: Vec<(String, f64)> = Vec::new();
    for (family, pct) in seen {
        let family = family.unwrap_or_default();
        match families.iter_mut().find(|(f, _)| *f == family) {
            Some((_, max)) => *max = max.max(pct),
            None => families.push((family, pct)),
        }
    }
    if families.len() < 2 {
        return Some(worst);
    }
    Some(families.iter().map(|(_, pct)| pct).sum::<f64>() / families.len() as f64)
}

fn window_family(id: &str) -> Option<String> {
    let (family, span) = id.rsplit_once('-')?;
    matches!(span, "weekly" | "5h" | "daily" | "monthly").then(|| family.to_string())
}

fn cached_tag(provider: &str, account: Option<&str>, serving: bool, loading: bool) -> Option<Tag> {
    let now = crate::usage_cache::now();
    let mut seen = Vec::new();
    for window in crate::usage_cache::for_row(provider, account, serving) {
        let pct = match crate::usage_cache::state(&window, now) {
            crate::usage_cache::WindowState::Limit { .. } => window_pct(&window),
            crate::usage_cache::WindowState::Percent(pct) => pct,
            crate::usage_cache::WindowState::Unknown => continue,
        };
        seen.push((window_family(&window.window), pct));
    }
    match family_pct(seen) {
        Some(pct) if loading => Some(Tag::Loading(Some(pct))),
        Some(pct) => Some(Tag::Pct(pct)),
        None if loading => Some(Tag::Loading(None)),
        None => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheNote {
    Loading,
    Aged,
    Failed,
}

struct CachedRow {
    label: String,
    pct: f64,
    note: String,
    short: String,
    limit: bool,
    dim: bool,
}

fn cached_lines(
    windows: &[crate::usage_cache::Window],
    mode: CacheNote,
    w: usize,
) -> Vec<Line<'static>> {
    let t = crate::theme::theme();
    let fg = |c: Color| Style::default().fg(c);
    let now = crate::usage_cache::now();
    let fixed = 5 + 2 + CELLS + 2 + 4;
    let mut rows: Vec<CachedRow> = Vec::new();
    for window in windows {
        let (pct, head, limit, shows_age) = match crate::usage_cache::state(window, now) {
            crate::usage_cache::WindowState::Limit { resets } => match resets {
                Some(resets) => (
                    window_pct(window),
                    format!("limit \u{b7} resets {resets}"),
                    true,
                    false,
                ),
                None => (
                    window_pct(window),
                    if mode == CacheNote::Loading {
                        "limit".to_string()
                    } else {
                        format!("limit · seen {}", age_ago(window.seen_at))
                    },
                    true,
                    mode != CacheNote::Loading,
                ),
            },
            crate::usage_cache::WindowState::Percent(pct) => (pct, String::new(), false, false),
            crate::usage_cache::WindowState::Unknown => continue,
        };
        let mut parts: Vec<String> = Vec::new();
        if !head.is_empty() {
            parts.push(head.clone());
        }
        match mode {
            CacheNote::Loading => parts.push("loading".to_string()),
            CacheNote::Aged | CacheNote::Failed if !shows_age => {
                parts.push(age_ago(window.seen_at))
            }
            CacheNote::Aged | CacheNote::Failed => {}
        }
        if mode == CacheNote::Failed {
            parts.push("refresh failed".to_string());
        }
        let note = parts.join(" \u{b7} ");
        let short = if limit {
            match &head {
                h if h.starts_with("limit") => h
                    .split_once("resets ")
                    .map(|(_, r)| format!("limit \u{b7} {r}"))
                    .unwrap_or_else(|| "limit".to_string()),
                _ => "limit".to_string(),
            }
        } else if mode == CacheNote::Failed {
            age_ago(window.seen_at)
        } else {
            String::new()
        };
        let stale = window.seen_at > 0 && now.saturating_sub(window.seen_at) >= 86_400;
        rows.push(CachedRow {
            label: window
                .label
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| window.window.clone()),
            pct,
            note,
            short,
            limit,
            dim: stale || mode == CacheNote::Loading,
        });
    }
    if rows.is_empty() {
        return Vec::new();
    }
    let max_label = rows
        .iter()
        .map(|r| r.label.chars().count())
        .max()
        .unwrap_or(0);
    let lw = max_label.min(w.saturating_sub(fixed + 2));
    rows.iter()
        .map(|row| {
            let (pct, note, short, limit, dim) =
                (row.pct, &row.note, &row.short, row.limit, row.dim);
            let label = fit_chars(&row.label, lw);
            let pad = lw.saturating_sub(label.chars().count());
            let filled =
                ((pct.clamp(0.0, 100.0) * CELLS as f64 / 100.0).round() as usize).min(CELLS);
            let color = if dim { t.text_faint } else { pct_color(pct) };
            let label_fg = if dim { t.text_faint } else { t.text_dim };
            let note_fg = if dim || !limit { t.text_faint } else { RED };
            let mut spans = vec![
                Span::styled(format!("     {label}{}  ", " ".repeat(pad)), fg(label_fg)),
                Span::styled("━".repeat(filled), fg(color)),
                Span::styled("─".repeat(CELLS - filled), fg(t.text_faint)),
                Span::styled(format!("  {:>3.0}%", pct), fg(color)),
            ];
            if !note.is_empty() {
                let room = w.saturating_sub(fixed + lw + 2);
                let width = note.chars().count();
                let pick = if room >= width + 2 {
                    Some(note.clone())
                } else if !short.is_empty() && room >= short.chars().count() + 2 {
                    Some(short.clone())
                } else {
                    None
                };
                if let Some(text) = pick {
                    let pad = room - text.chars().count();
                    spans.push(Span::styled(
                        format!("{}{text}", " ".repeat(pad)),
                        fg(note_fg),
                    ));
                } else {
                    let left = w.saturating_sub(fixed + lw).max(1);
                    spans.push(Span::styled(
                        fit_chars(&format!(" · {note}"), left),
                        fg(note_fg),
                    ));
                }
            }
            Line::from(spans)
        })
        .collect()
}

fn account_head(
    pinned: bool,
    label: Option<&str>,
    email: Option<&str>,
    org: Option<&str>,
    lit: bool,
    w: usize,
) -> Vec<Span<'static>> {
    let t = crate::theme::theme();
    let pick = |c: Color| {
        if lit {
            Style::default().fg(t.on_selection)
        } else {
            Style::default().fg(c)
        }
    };
    let mut head = vec![Span::styled(
        if pinned { " ● " } else { "   " },
        pick(t.accent),
    )];
    let mut used = 3;
    match label.filter(|l| !l.is_empty()) {
        Some(l) => {
            head.push(Span::styled(
                fit_chars(l, w.saturating_sub(used)),
                pick(t.text_body).add_modifier(Modifier::BOLD),
            ));
            return head;
        }
        None if label.is_none() => {
            let who = email.unwrap_or("signed in").to_string();
            head.push(Span::styled(
                fit_chars(&who, w.saturating_sub(used)),
                pick(t.text_body),
            ));
            used = w;
        }
        None => {}
    }
    if used < w {
        let who = match (email, org) {
            (Some(e), Some(o)) => format!("{e} · {o}"),
            (Some(e), None) => e.to_string(),
            (None, Some(o)) => o.to_string(),
            (None, None) => String::new(),
        };
        head.push(Span::styled(
            fit_chars(&who, w.saturating_sub(used)),
            pick(t.text_dim),
        ));
    }
    head
}

pub(crate) fn portal_section(name: &str, who: Option<&str>, w: usize) -> Vec<Line<'static>> {
    let t = crate::theme::theme();
    let fg = |c: Color| Style::default().fg(c);
    let meta = "  ·  signed in";
    vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(
                fit_chars(name, w.saturating_sub(meta.chars().count() + 1)),
                fg(t.text_bright).add_modifier(Modifier::BOLD),
            ),
            Span::styled(meta, fg(t.text_dim)),
        ]),
        Line::from(account_head(true, None, who, None, false, w)),
    ]
}

pub(crate) struct Logins {
    plugins: HashMap<String, PluginState>,
    vault: BTreeMap<String, PluginAuthPool>,
    tx: Sender<(String, u64, Msg)>,
    rx: Receiver<(String, u64, Msg)>,
}

impl Logins {
    pub(crate) fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            plugins: HashMap::new(),
            vault: BTreeMap::new(),
            tx,
            rx,
        }
    }

    pub(crate) fn start<'a>(&mut self, installed: impl IntoIterator<Item = &'a InstalledProvider>) {
        let argvs = cli_argvs();
        let mut fresh = Vec::new();
        for i in installed {
            if self.plugins.contains_key(&i.plugin) {
                continue;
            }
            let Some(argv) = argvs.get(&i.plugin) else {
                continue;
            };
            self.plugins.insert(
                i.plugin.clone(),
                PluginState {
                    argv: argv.clone(),
                    generation: 0,
                    list: None,
                    usage: None,
                    usage_busy: false,
                },
            );
            fresh.push(i.plugin.clone());
        }
        for plugin in fresh {
            self.refresh(&plugin, false);
        }
        self.load_vault();
    }

    fn load_vault(&mut self) {
        let Ok(home) = super::catalog::gray_home() else {
            return;
        };
        let store = crate::auth::CredentialStore::new(home.join("auth.json"));
        self.vault = store
            .load()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, v)| match v {
                AuthEntry::PluginPool(pool) => Some((k, pool)),
                _ => None,
            })
            .collect();
    }

    pub(crate) fn refresh(&mut self, plugin: &str, fresh: bool) {
        let Some(st) = self.plugins.get_mut(plugin) else {
            return;
        };
        st.generation += 1;
        st.usage_busy = true;
        let (tx, generation, argv, plugin) = (
            self.tx.clone(),
            st.generation,
            st.argv.clone(),
            plugin.to_string(),
        );
        std::thread::spawn(move || {
            let list = run_json(&argv, &["account", "list", "--json"], LIST_TIMEOUT);
            let _ = tx.send((plugin.clone(), generation, Msg::List(list)));
            let usage = fetch_usage(&argv, fresh, None);
            let _ = tx.send((plugin, generation, Msg::Usage(usage)));
        });
    }

    pub(crate) fn pump(&mut self) {
        while let Ok((plugin, generation, msg)) = self.rx.try_recv() {
            let Some(st) = self.plugins.get_mut(&plugin) else {
                continue;
            };
            if st.generation != generation {
                continue;
            }
            match msg {
                Msg::List(list) => {
                    if let Ok(doc) = &list {
                        let provider = doc["provider"]
                            .as_str()
                            .or_else(|| doc["plugin"].as_str())
                            .unwrap_or(plugin.as_str());
                        crate::usage_cache::record_health(provider, &doc["accounts"]);
                    }
                    if list.is_ok() || !st.list.as_ref().is_some_and(Result::is_ok) {
                        st.list = Some(list);
                    }
                }
                Msg::Usage(usage) => {
                    st.usage_busy = false;
                    st.usage = Some(usage);
                }
            }
        }
    }

    fn doc(&self, plugin: &str) -> Option<&Value> {
        self.plugins.get(plugin)?.list.as_ref()?.as_ref().ok()
    }

    fn provider_doc(&self, installed: &InstalledProvider) -> Option<&Value> {
        self.doc(&installed.plugin).filter(|doc| {
            doc["provider"].as_str().is_none_or(|provider| {
                provider == installed.provider.id || provider == installed.provider_id()
            })
        })
    }

    pub(crate) fn refreshing(&self, plugin: &str) -> bool {
        self.plugins.get(plugin).is_some_and(|st| st.usage_busy)
    }

    pub(crate) fn strip(&self, installed: &InstalledProvider) -> Option<Strip> {
        if let Some(doc) = self.provider_doc(installed) {
            let mut items: Vec<Item> = doc["accounts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["label"].as_str())
                .map(|l| Item::Login(Some(l.to_string())))
                .collect();
            if doc["ambient"] == true
                && !items
                    .iter()
                    .any(|i| matches!(i, Item::Login(Some(l)) if l == "default"))
            {
                items.insert(0, Item::Login(None));
            }
            items.push(Item::Add);
            return Some(Strip {
                source: Source::Cli(installed.plugin.clone()),
                items,
            });
        }
        let pending = self
            .plugins
            .get(&installed.plugin)
            .is_some_and(|s| s.list.is_none());
        let auth_ref = installed.auth_ref();
        let pool = self.vault.get(&auth_ref).filter(|_| !pending)?;
        Some(Strip {
            items: pool
                .accounts
                .iter()
                .map(|a| Item::Login(Some(a.label.clone())))
                .collect(),
            source: Source::Vault(auth_ref),
        })
    }

    pub(super) fn serving(doc: &Value) -> Option<String> {
        match doc["serving"]["kind"].as_str() {
            Some("account") => return doc["serving"]["label"].as_str().map(str::to_string),
            Some(_) => return None,
            None => {}
        }
        let accounts = doc["accounts"].as_array()?;
        accounts
            .iter()
            .find(|a| a["pinned"] == true)
            .or_else(|| accounts.first())
            .and_then(|a| a["label"].as_str())
            .map(str::to_string)
    }

    fn login_usage(&self, plugin: &str, label: Option<&str>) -> LoginUsage<'_> {
        let Some(st) = self.plugins.get(plugin) else {
            return LoginUsage::Unknown;
        };
        if st.usage_busy {
            return LoginUsage::Pending;
        }
        match &st.usage {
            None => LoginUsage::Unknown,
            Some(Err(e)) => LoginUsage::Failed(e),
            Some(Ok(entries)) => match entries.iter().find(|e| e.label.as_deref() == label) {
                Some(UsageEntry {
                    card: Some(card), ..
                }) => LoginUsage::Card(card),
                Some(UsageEntry { error: Some(e), .. }) => LoginUsage::Failed(e),
                _ => LoginUsage::Unknown,
            },
        }
    }

    fn card_pct(card: &Value) -> Option<f64> {
        family_pct(
            gauges(card)
                .into_iter()
                .map(|g| {
                    let family = g.label.split_once(" · ").map(|(_, f)| f.to_string());
                    (family, g.pct)
                })
                .collect(),
        )
    }

    fn pool_pct(&self, plugin: &str) -> Option<f64> {
        let entries = self.plugins.get(plugin)?.usage.as_ref()?.as_ref().ok()?;
        let seen: Vec<f64> = entries
            .iter()
            .filter_map(|e| e.card.as_ref().and_then(Self::card_pct))
            .collect();
        (seen.len() > 1).then(|| seen.iter().sum::<f64>() / seen.len() as f64)
    }

    pub(crate) fn rail_tag(&self, installed: &InstalledProvider) -> Option<Tag> {
        let Some(doc) = self.provider_doc(installed) else {
            return cached_tag(&installed.provider_id(), None, true, false);
        };
        let label = Self::serving(doc);
        if label.is_none() && doc["ambient"] != true {
            return None;
        }
        let pinned = doc["selected"].as_str().is_some_and(|s| !s.is_empty())
            || doc["accounts"]
                .as_array()
                .is_some_and(|a| a.iter().any(|acct| acct["pinned"] == true));
        if !pinned
            && !self.refreshing(&installed.plugin)
            && let Some(pct) = self.pool_pct(&installed.plugin)
        {
            return Some(Tag::Pct(pct));
        }
        let usage = self.login_usage(&installed.plugin, label.as_deref());
        if let LoginUsage::Card(card) = &usage
            && let Some(pct) = Self::card_pct(card)
        {
            return Some(Tag::Pct(pct));
        }
        if let LoginUsage::Failed(e) = &usage
            && auth_error(e)
        {
            return Some(Tag::Expired);
        }
        let loading = matches!(usage, LoginUsage::Pending);
        let provider = self.provider_of(&installed.plugin);
        cached_tag(&provider, label.as_deref(), true, loading)
    }

    fn provider_of(&self, plugin: &str) -> String {
        self.doc(plugin)
            .and_then(|d| d["provider"].as_str().or_else(|| d["plugin"].as_str()))
            .unwrap_or(plugin)
            .to_string()
    }

    fn cached_windows(&self, plugin: &str, label: Option<&str>) -> Vec<crate::usage_cache::Window> {
        let provider = self.provider_of(plugin);
        crate::usage_cache::for_row(&provider, label, self.serves(plugin, label))
    }

    fn serves(&self, plugin: &str, label: Option<&str>) -> bool {
        self.doc(plugin)
            .is_some_and(|doc| Self::serving(doc).as_deref() == label)
    }

    fn free_limits(&self, plugin: &str, label: Option<&str>) -> Vec<(String, i64)> {
        match self.serves(plugin, label) {
            true => crate::usage_cache::free_limits(&self.provider_of(plugin)),
            false => Vec::new(),
        }
    }

    fn strategy(&self, source: &Source) -> String {
        let s = match source {
            Source::Cli(p) => self
                .doc(p)
                .and_then(|d| d["strategy"].as_str())
                .unwrap_or("")
                .to_string(),
            Source::Vault(r) => self
                .vault
                .get(r)
                .map(|p| p.strategy.clone())
                .unwrap_or_default(),
        };
        if s.is_empty() {
            "fill_first".to_string()
        } else {
            s
        }
    }

    pub(crate) fn signed_out(&self, plugin: &str, label: &str) -> bool {
        matches!(self.login_usage(plugin, Some(label)), LoginUsage::Failed(e) if e.contains("signed out"))
    }

    pub(crate) fn has_cli(&self, plugin: &str) -> Option<Vec<String>> {
        self.plugins.get(plugin).map(|s| s.argv.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lines(
        &self,
        name: &str,
        strip: &Strip,
        sel: Option<usize>,
        cursor: usize,
        top: &mut usize,
        max_body: usize,
        adding: Option<&str>,
        w: usize,
    ) -> Vec<Line<'static>> {
        let t = crate::theme::theme();
        let fg = |c: Color| Style::default().fg(c);
        let logins = strip
            .items
            .iter()
            .filter(|i| matches!(i, Item::Login(_)))
            .count();
        let mut meta = String::from("  ·  ");
        if logins > 1 {
            let strategy = crate::tool_fmt::humanize_tool_name(&self.strategy(&strip.source));
            meta.push_str(&format!("{strategy} · "));
        }
        meta.push_str(&format!(
            "{logins} login{}",
            if logins == 1 { "" } else { "s" }
        ));
        let mut body: Vec<Line<'static>> = Vec::new();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let body_w = w.saturating_sub(2);
        for (idx, item) in strip.items.iter().enumerate() {
            let start = body.len();
            let lit = sel == Some(idx);
            let bar = if lit {
                Style::default().bg(t.accent)
            } else {
                Style::default()
            };
            let pick = |c: Color| if lit { fg(t.on_selection) } else { fg(c) };
            match item {
                Item::Add => {
                    let line = match adding {
                        Some(buf) => Line::from(vec![
                            Span::styled("   Name  ", pick(t.text_dim)),
                            Span::styled(format!("{buf}▌"), pick(t.text_bright)),
                        ]),
                        None => Line::from(Span::styled("   + add login", pick(t.accent))),
                    };
                    body.push(line.style(bar));
                }
                Item::Login(label) => {
                    body.extend(self.login_block(strip, label.as_deref(), lit, body_w));
                }
            }
            ranges.push((start, body.len()));
        }
        let total = body.len();
        let cap = max_body.max(3);
        if let Some(&(start, end)) = ranges.get(cursor.min(ranges.len().saturating_sub(1))) {
            if start < *top {
                *top = start;
            } else if end > *top + cap {
                *top = end.saturating_sub(cap).min(start);
            }
        }
        *top = (*top).min(total.saturating_sub(cap));
        let vis_h = total.min(cap);
        let scrollable = total > cap;
        let mut out = vec![Line::from(vec![
            Span::raw(" "),
            Span::styled(
                fit_chars(name, w.saturating_sub(meta.chars().count() + 1)),
                fg(t.text_bright).add_modifier(Modifier::BOLD),
            ),
            Span::styled(meta, fg(t.text_dim)),
        ])];
        let (thumb_top, thumb_end) = if scrollable {
            let th = ((vis_h * vis_h) / total).max(1);
            let tt = (*top * (vis_h.saturating_sub(th))) / (total.saturating_sub(vis_h)).max(1);
            (tt, tt + th)
        } else {
            (0, 0)
        };
        for (i, mut line) in body.into_iter().skip(*top).take(vis_h).enumerate() {
            if scrollable {
                let used: usize = line.spans.iter().map(Span::width).sum();
                let pad = w.saturating_sub(used + 2);
                if pad > 0 {
                    line.spans.push(Span::raw(" ".repeat(pad)));
                }
                let in_thumb = i >= thumb_top && i < thumb_end;
                line.spans.push(Span::styled(
                    if in_thumb { "┃" } else { "│" },
                    fg(if in_thumb { t.text_dim } else { t.bezel_lo }),
                ));
            }
            out.push(line);
        }
        out
    }

    fn login_block(
        &self,
        strip: &Strip,
        label: Option<&str>,
        lit: bool,
        w: usize,
    ) -> Vec<Line<'static>> {
        let t = crate::theme::theme();
        let fg = |c: Color| Style::default().fg(c);
        let bar = if lit {
            Style::default().bg(t.accent)
        } else {
            Style::default()
        };
        let (pinned, email, org, usage) = match &strip.source {
            Source::Cli(plugin) => {
                let acct = label.and_then(|l| {
                    self.doc(plugin)?["accounts"]
                        .as_array()?
                        .iter()
                        .find(|a| a["label"].as_str() == Some(l))
                        .cloned()
                });
                let usage = self.login_usage(plugin, label);
                let card_email = match &usage {
                    LoginUsage::Card(c) => c["email"].as_str().map(str::to_string),
                    _ => None,
                };
                let a = acct.unwrap_or(Value::Null);
                (
                    a["pinned"] == true,
                    a["email"].as_str().map(str::to_string).or(card_email),
                    a["org"].as_str().map(str::to_string),
                    Some(usage),
                )
            }
            Source::Vault(r) => {
                let pool = self.vault.get(r);
                let acct =
                    pool.and_then(|p| p.accounts.iter().find(|a| Some(a.label.as_str()) == label));
                (
                    pool.is_some_and(|p| p.selected.as_deref() == label && label.is_some()),
                    acct.and_then(|a| a.email.clone()),
                    None,
                    None,
                )
            }
        };
        let head = account_head(pinned, label, email.as_deref(), org.as_deref(), lit, w);
        let mut out = vec![Line::from(head).style(bar)];
        let dim = |s: &str, c: Color| Line::from(Span::styled(format!("     {s}"), fg(c)));
        let live = match &usage {
            Some(LoginUsage::Card(card)) => gauges(card),
            _ => Vec::new(),
        };
        let cached = if live.is_empty() {
            strip
                .plugin()
                .map(|plugin| self.cached_windows(plugin, label))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mode = match &usage {
            Some(LoginUsage::Pending) => Some(CacheNote::Loading),
            Some(LoginUsage::Failed(e)) if e.contains("signed out") || auth_error(e) => None,
            Some(LoginUsage::Failed(_)) => Some(CacheNote::Failed),
            _ => Some(CacheNote::Aged),
        };
        match &usage {
            Some(LoginUsage::Pending) if cached.is_empty() => out.push(dim("…", t.text_faint)),
            Some(LoginUsage::Failed(e)) if e.contains("signed out") => {
                out.push(dim("signed out · enter to log in", RED))
            }
            Some(LoginUsage::Failed(e)) if auth_error(e) => out.push(dim("login expired", RED)),
            Some(LoginUsage::Failed(_)) if cached.is_empty() => {
                out.push(dim("usage unavailable", t.text_faint))
            }
            _ => {}
        }
        if !live.is_empty() {
            out.extend(gauge_lines(&live, w));
        } else if let Some(mode) = mode {
            out.extend(cached_lines(&cached, mode, w));
        }
        for (name, at) in strip
            .plugin()
            .map(|plugin| self.free_limits(plugin, label))
            .unwrap_or_default()
        {
            let line = format!("{name}, back at {}", crate::usage_cache::clock(at));
            out.push(dim(&fit_chars(&line, w.saturating_sub(5)), t.text_dim));
        }
        out
    }

    pub(crate) fn act(&mut self, strip: &Strip, verb: Verb<'_>) -> String {
        match &strip.source {
            Source::Cli(plugin) => {
                let Some(argv) = self.has_cli(plugin) else {
                    return String::new();
                };
                let next;
                let args: Vec<&str> = match verb {
                    Verb::Pin(l) => vec!["account", "use", l],
                    Verb::Unpin => vec!["account", "use", "--clear"],
                    Verb::Remove(l) => vec!["account", "remove", l],
                    Verb::Strategy => {
                        next = flip(&self.strategy(&strip.source));
                        vec!["account", "strategy", next]
                    }
                };
                let msg = match run(&argv, &args, CMD_TIMEOUT) {
                    Ok(msg) => {
                        self.refresh(plugin, false);
                        msg
                    }
                    Err(e) => e,
                };
                msg.lines().next().unwrap_or_default().to_string()
            }
            Source::Vault(auth_ref) => {
                let next = flip(&self.strategy(&strip.source));
                let res = vault_mutate(auth_ref, |pool| {
                    match verb {
                        Verb::Pin(l) => {
                            anyhow::ensure!(
                                pool.accounts.iter().any(|a| a.label == l),
                                "no login {l:?}"
                            );
                            pool.selected = Some(l.to_string());
                        }
                        Verb::Unpin => pool.selected = None,
                        Verb::Remove(l) => {
                            pool.accounts.retain(|a| a.label != l);
                            if pool.selected.as_deref() == Some(l) {
                                pool.selected = None;
                            }
                        }
                        Verb::Strategy => pool.strategy = next.to_string(),
                    }
                    Ok(())
                });
                self.load_vault();
                match (res, verb) {
                    (Err(e), _) => e.to_string(),
                    (Ok(()), Verb::Pin(l)) => format!("pinned {l}"),
                    (Ok(()), Verb::Unpin) => "pin cleared".to_string(),
                    (Ok(()), Verb::Remove(l)) => format!("removed {l}"),
                    (Ok(()), Verb::Strategy) => {
                        format!("strategy: {}", crate::tool_fmt::humanize_tool_name(next))
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Verb<'a> {
    Pin(&'a str),
    Unpin,
    Remove(&'a str),
    Strategy,
}

fn flip(cur: &str) -> &'static str {
    if cur == "fill_first" {
        "least_used"
    } else {
        "fill_first"
    }
}

pub(super) fn vault_mutate(
    auth_ref: &str,
    f: impl FnOnce(&mut PluginAuthPool) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let home = super::catalog::gray_home()?;
    let store = crate::auth::CredentialStore::new(home.join("auth.json"));
    let _lock = store.lock()?;
    let mut map = store.load()?;
    let Some(AuthEntry::PluginPool(pool)) = map.get_mut(auth_ref) else {
        anyhow::bail!("no credential pool for {auth_ref}");
    };
    f(pool)?;
    store.replace_locked(&map)
}

fn gauge_lines(gs: &[Gauge], w: usize) -> Vec<Line<'static>> {
    let t = crate::theme::theme();
    let fg = |c: Color| Style::default().fg(c);
    let fixed = 5 + 2 + CELLS + 2 + 4;
    let reset_w = 2 + 10 + 5;
    let max_label = gs
        .iter()
        .map(|g| g.label.chars().count())
        .max()
        .unwrap_or(0);
    let with_reset = w >= fixed + reset_w + 6;
    let lw = max_label.min(w.saturating_sub(fixed + if with_reset { reset_w } else { 0 }));
    gs.iter()
        .map(|g| {
            let filled =
                ((g.pct.clamp(0.0, 100.0) * CELLS as f64 / 100.0).round() as usize).min(CELLS);
            let color = pct_color(g.pct);
            let label = fit_chars(&g.label, lw);
            let pad = lw.saturating_sub(label.chars().count());
            let mut spans = vec![
                Span::styled(format!("     {label}{}  ", " ".repeat(pad)), fg(t.text_dim)),
                Span::styled("━".repeat(filled), fg(color)),
                Span::styled("─".repeat(CELLS - filled), fg(t.text_faint)),
                Span::styled(format!("  {:>3.0}%", g.pct), fg(color)),
            ];
            if with_reset && let Some(c) = &g.reset {
                let left = 5 + lw + 2 + CELLS + 2 + 4;
                let gap = w.saturating_sub(left + 15);
                spans.push(Span::styled(
                    format!("{}resets in {c:>5}", " ".repeat(gap)),
                    fg(t.text_faint),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SignIn {
    pub(crate) plugin: String,
    pub(crate) run: Vec<String>,
}

pub(crate) fn sign_in_for(plugin: &str, reason: &str) -> Option<SignIn> {
    let lower = reason.to_ascii_lowercase();
    let missing = ["not found", "not installed"]
        .iter()
        .any(|sign| lower.contains(sign));
    let logged_out = [
        "not signed in",
        "not logged in",
        "signed out",
        "logged out",
        "no login",
    ]
    .iter()
    .any(|sign| lower.contains(sign));
    if !missing && !logged_out {
        return None;
    }
    let argv = cli_argvs().remove(plugin)?;
    let (label, supports_account) = sign_in_label(&argv);
    let login = if supports_account {
        let mut line = argv;
        line.extend(["account".to_string(), "add".to_string(), label]);
        line
    } else {
        sign_in_login(reason)
            .or_else(|| sign_in_cli_login(plugin))
            .unwrap_or_else(|| {
                let mut line = argv;
                line.extend(["account".to_string(), "add".to_string(), label]);
                line
            })
    };
    let install = missing.then(|| sign_in_install(plugin, reason)).flatten();
    let run = match install {
        Some(install) => sign_in_install_run(&install, &login),
        None => login,
    };
    Some(SignIn {
        plugin: plugin.to_string(),
        run,
    })
}

fn sign_in_label(argv: &[String]) -> (String, bool) {
    let mut taken: Vec<String> = Vec::new();
    let mut supports = false;
    if let Ok(doc) = run_json(argv, &["account", "list", "--json"], LIST_TIMEOUT) {
        supports = true;
        if let Some(rows) = doc["accounts"].as_array() {
            taken = rows
                .iter()
                .filter_map(|row| row["label"].as_str().map(str::to_string))
                .collect();
        }
    } else if let Ok(text) = run(argv, &["account", "list"], LIST_TIMEOUT) {
        if !text.trim().is_empty() {
            supports = true;
            for line in text.lines().skip(1) {
                if let Some(word) = line
                    .trim()
                    .trim_start_matches('*')
                    .split_whitespace()
                    .next()
                {
                    taken.push(word.to_string());
                }
            }
        }
    }
    let label = std::iter::once("main".to_string())
        .chain((2..).map(|n| format!("main-{n}")))
        .find(|label| !taken.iter().any(|taken| taken == label))
        .unwrap_or_else(|| "main".to_string());
    (label, supports)
}

fn sign_in_login(reason: &str) -> Option<Vec<String>> {
    let lower = reason.to_ascii_lowercase();
    let mut at = 0;
    while let Some(found) = lower[at..].find('`') {
        let start = at + found + 1;
        let end = lower[start..].find('`')? + start;
        let word = lower[start..end].trim();
        if (word.contains("login") || word.ends_with(" auth") || word.contains(" auth "))
            && !word.contains('|')
            && !word.contains('>')
        {
            let raw = reason[start..end].trim();
            if raw.contains('=') || raw.contains(';') || raw.contains('$') || raw.contains('&') {
                return Some(sign_in_shell(raw));
            }
            let parts: Vec<String> = raw.split_whitespace().map(str::to_string).collect();
            if !parts.is_empty() {
                return Some(parts);
            }
        }
        at = end + 1;
    }
    None
}

fn sign_in_cli_login(plugin: &str) -> Option<Vec<String>> {
    let words: &[&str] = match plugin {
        "grok" | "grok-sub" => &["grok", "login"],
        "cursor" | "cursor-sub" => &["cursor-agent", "login"],
        "claude" | "claude-sub" => &["claude", "auth", "login"],
        "cline" | "cline-sub" => &["cline", "auth"],
        "copilot" | "copilot-sub" => &["copilot", "login"],
        "antigravity" | "antigravity-sub" => &["agy", "login"],
        "devin" | "devin-sub" => &["devin", "auth", "login"],
        "codex" | "codex-sub" => &["codex", "login"],
        _ => return None,
    };
    Some(words.iter().map(|word| word.to_string()).collect())
}

fn sign_in_shell(cmd: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![
            "powershell".to_string(),
            "-NoProfile".to_string(),
            "-Command".to_string(),
            cmd.to_string(),
        ]
    } else {
        vec!["sh".to_string(), "-lc".to_string(), cmd.to_string()]
    }
}

fn sign_in_install(plugin: &str, reason: &str) -> Option<String> {
    match plugin {
        "grok" | "grok-sub" => Some(
            "curl -fsSL https://x.ai/cli/install.sh | GROK_BIN_DIR=\"$HOME/.local/bin\" bash"
                .to_string(),
        ),
        "cursor" | "cursor-sub" => Some("curl https://cursor.com/install -fsS | bash".to_string()),
        "claude" | "claude-sub" => Some("npm install -g @anthropic-ai/claude-code".to_string()),
        "cline" | "cline-sub" => Some("npm install -g cline".to_string()),
        "copilot" | "copilot-sub" => Some("npm install -g @github/copilot".to_string()),
        "antigravity" | "antigravity-sub" => {
            Some("curl -fsSL https://antigravity.google/cli/install.sh | bash".to_string())
        }
        "codex" | "codex-sub" => Some("npm install -g @openai/codex".to_string()),
        _ => {
            let lower = reason.to_ascii_lowercase();
            let mut at = 0;
            while let Some(found) = lower[at..].find('`') {
                let start = at + found + 1;
                let end = lower[start..].find('`')? + start;
                let cmd = reason[start..end].trim();
                if cmd.starts_with("npm install -g ")
                    || cmd.starts_with("npm i -g ")
                    || cmd.starts_with("curl ")
                {
                    return Some(cmd.to_string());
                }
                at = end + 1;
            }
            None
        }
    }
}

fn sign_in_install_run(install: &str, login: &[String]) -> Vec<String> {
    let login = login
        .iter()
        .map(|word| sign_in_quote(word))
        .collect::<Vec<_>>()
        .join(" ");
    if cfg!(windows) {
        vec![
            "powershell".to_string(),
            "-NoProfile".to_string(),
            "-Command".to_string(),
            format!("{install}; if ($LASTEXITCODE -eq 0) {{ & {login} }}"),
        ]
    } else {
        vec![
            "sh".to_string(),
            "-lc".to_string(),
            format!("{install} && exec {login}"),
        ]
    }
}

fn sign_in_quote(word: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", word.replace('"', "`\""))
    } else if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c))
    {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub(crate) fn account_argv() -> Option<Vec<String>> {
    cli_argvs().remove("account")
}

pub(crate) fn portal_cmd(args: &[&str]) -> Result<String, String> {
    let argv = account_argv().ok_or("the account plugin is not installed")?;
    run(&argv, args, CMD_TIMEOUT)
}
