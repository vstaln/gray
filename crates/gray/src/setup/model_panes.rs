use std::collections::{BTreeMap, HashMap, HashSet};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll, read};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::config::Config;
use crate::providers::{InstalledProvider, ProviderRegistry};
use crate::setup::presets::detect_connect_candidates;

use super::catalog::{
    self, AUTH_MODE_API_KEY, AUTH_MODE_NONE, AuthEntry, ConnectAuth, ConnectItem, SavedConfig,
    build_connect_items, load_auth_keys, load_connect_auth, load_custom_endpoints,
    load_saved_config_at, lock_saved_config_at, normalize_custom_base_url, plugin_models_key,
    save_saved_config_at, saved_config_path, sort_connect_items,
};
use super::model_modal::{
    PickerToggles, commit_row_effort, compose_fast_model, fetch_models_live, fit_chars,
    initial_effort_in, known_context, merge_models, meter_spans, model_refresh_due, rate_text,
    row_levels, saved_models_for, selection_parts,
};
use super::provider_auth::activate_plugin_connection;
use super::ui::{BackgroundSnapshot, render_dimmed_background};
use super::variants::{Parts, effort_word};

mod draw;
mod efforts;
mod providers;
mod rail;

use draw::{PaneSection, PaneView, clamp_sel, draw, geo, list_height, pane_section, strip_rows};
use efforts::{PaneEfforts, is_composite, models_for, start_row};
pub(crate) use efforts::{SavedLists, cached_models, model_label, offers_fast, runs_fast};
pub(in crate::setup) use efforts::{fast_wire, has_fast};
use providers::fetch_provider_index;
pub(crate) use providers::{PaneProvider, build_rail};
use rail::{
    NOT_CONNECTED, RailRow, active_row_index, enclosing_group, group_count, rail_available,
    rail_filter_hits, rail_rows, rail_rows_for, rail_step, row_provider,
};
pub(crate) use rail::{Place, place, provider_is_active, scoped_config};

pub(crate) enum PanesOutcome {
    Picked,
    Dismissed,
    Connect(String),
    Install(String),
    Removed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Rail,
    Models,
    Logins,
    Slots,
}

#[derive(Default)]
struct PortalBox {
    buf: String,
    error: Option<String>,
    busy: bool,
}

enum Job {
    Login(Result<String, String>),
    Logout(Result<String, String>),
    Whoami(Option<String>),
}

const PORTAL_URL: &str = "https://gray.alignment.id/account";
const MODAL_MAX_H: u16 = 34;

fn installed_of(rail: &[PaneProvider]) -> impl Iterator<Item = &InstalledProvider> {
    rail.iter().filter_map(|p| p.installed.as_ref())
}

fn reselect(rail: &[PaneProvider], rows: &[RailRow], id: Option<&str>, fallback: usize) -> usize {
    id.and_then(|id| rail.iter().position(|p| p.item.id == id))
        .and_then(|i| rows.iter().position(|r| *r == RailRow::Provider(i)))
        .unwrap_or(fallback)
        .min(rows.len().saturating_sub(1))
}

fn save_key_connection(config: &Config, saved: &mut SavedConfig) {
    saved.base_url = Some(config.base_url.clone());
    saved.api_key = None;
    saved.auth_mode = Some(
        if config.api_key.is_none() {
            AUTH_MODE_NONE
        } else {
            AUTH_MODE_API_KEY
        }
        .into(),
    );
    saved.provider_id.clear();
    saved.credential_source.clear();
    saved.auth_ref.clear();
    saved.model = config.model.clone();
}

fn commit_pick(
    config: &mut Config,
    p: &PaneProvider,
    keys: &BTreeMap<String, String>,
    model: &str,
    parts: Option<&Parts>,
    (shown, stepped): (Option<&str>, bool),
    toggles: PickerToggles,
) -> anyhow::Result<()> {
    if parts.is_none() {
        config.model_parts.clear();
    }
    match &p.installed {
        Some(installed) => activate_plugin_connection(config, installed, model)?,
        None => *config = scoped_config(config, p, keys),
    }
    config.model = Some(model.to_string());
    if let Some(parts) = parts {
        config.model_parts = parts.clone();
    }
    let path = saved_config_path()?;
    let _lock = lock_saved_config_at(&path)?;
    let mut saved = load_saved_config_at(&path);
    if p.installed.is_none() {
        save_key_connection(config, &mut saved);
    }
    saved.model = config.model.clone();
    if let Some(parts) = parts {
        let mem_key = crate::setup::effort_memory_key(&config.provider_id, &config.base_url, model);
        saved.remember_parts(&mem_key, parts);
    }
    commit_row_effort(config, &mut saved, shown, stepped);
    toggles.commit(config, &mut saved);
    if parts.is_some() {
        crate::config::export_provider_env(config);
    }
    save_saved_config_at(&path, &saved)
}

pub(crate) fn run_model_panes(
    config: &mut Config,
    bg: Option<&BackgroundSnapshot>,
    focus_row: Option<&str>,
) -> anyhow::Result<PanesOutcome> {
    let (_session, mut terminal) = super::open_modal()?;
    model_panes_loop(&mut terminal, config, bg, focus_row, None)
}

pub(crate) fn model_panes_loop(
    terminal: &mut super::ModalTerminal,
    config: &mut Config,
    bg: Option<&BackgroundSnapshot>,
    focus_row: Option<&str>,
    pending: Option<(&str, Option<&str>)>,
) -> anyhow::Result<PanesOutcome> {
    let bg_snapshot = bg
        .cloned()
        .unwrap_or_else(BackgroundSnapshot::default_initial);

    let opened = std::time::Instant::now();
    let (ollama_tx, ollama_rx) = std::sync::mpsc::channel::<bool>();
    let mut ollama = super::context::ollama_last_seen().unwrap_or(false);
    std::thread::spawn(move || {
        let _ = ollama_tx.send(super::context::ollama_running());
    });
    let (index_tx, index_rx) = std::sync::mpsc::channel::<Option<gray_pkg::index::Index>>();
    std::thread::spawn(move || {
        let _ = index_tx.send(fetch_provider_index());
    });
    let mut provider_index: Option<gray_pkg::index::Index> = None;
    let mut first_draw = true;
    let mut before = config.clone();
    let activity = catalog::provider_activity();
    let pending: Option<(String, Option<String>)> =
        pending.map(|(id, key)| (id.to_string(), key.map(str::to_string)));
    let ranked_rail = |config: &Config, ollama, index: Option<&gray_pkg::index::Index>| {
        let (mut rail, mut keys) = build_rail(config, ollama, index);
        if let Some((id, Some(key))) = &pending {
            keys.insert(id.clone(), key.clone());
        }
        for p in &mut rail {
            if pending.as_ref().is_some_and(|(id, _)| &p.item.id == id) {
                p.pending = true;
            }
        }
        rail.sort_by_cached_key(|p| {
            let key = catalog::provider_activity_key(
                &p.item.id,
                &p.item.base_url,
                matches!(p.item.auth, ConnectAuth::Plugin { .. }),
            );
            std::cmp::Reverse(activity.get(&key).copied().unwrap_or(0))
        });
        (rail, keys)
    };
    let (mut rail, mut keys) = ranked_rail(config, ollama, None);
    let mut open = false;
    let mut rows = rail_rows(&rail, open);
    let mut model_cache: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut viewed_list = String::new();
    let mut efforts = PaneEfforts::default();
    let mut toggles = PickerToggles::from_config(config);
    let mut focus_row = focus_row.map(str::to_string);
    let mut focus = Focus::Models;
    let mut rail_sel = active_row_index(&rail, &rows, config);
    let mut rail_top = 0usize;
    let mut model_sel = 0usize;
    let mut model_top = 0usize;
    let mut filter = String::new();
    let mut filter_moved = false;
    let mut filter_home: Option<usize> = None;
    let mut place_current = true;
    let mut confirm_remove = false;
    let mut do_remove = false;
    let mut notice: Option<String> = None;
    let mut removed: Option<String> = None;
    let mut logins = super::logins::Logins::new();
    logins.start(installed_of(&rail));
    let mut strip_sel = 0usize;
    let mut strip_top = 0usize;
    let mut slot_sel: usize = 0;
    let mut slot_model: Option<String> = None;
    let mut slot_parts: Parts = config.model_parts.clone();
    let mut slot_effort: Option<String> = None;
    let mut adding: Option<String> = None;
    let mut confirm_login: Option<String> = None;
    let mut confirm_logout = false;
    let mut pty: Option<super::login_pty::PtyPane> = None;
    let mut portal: Option<PortalBox> = None;
    let mut portal_opened = false;
    let mut portal_in = catalog::load_registry_token().is_some();
    let mut portal_who: Option<String> = None;
    let (job_tx, job_rx) = std::sync::mpsc::channel::<Job>();
    let whoami = |tx: &std::sync::mpsc::Sender<Job>| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let who = super::logins::portal_cmd(&["whoami"])
                .ok()
                .and_then(|o| o.lines().next().map(str::to_string));
            let _ = tx.send(Job::Whoami(who));
        });
    };
    if portal_in {
        whoami(&job_tx);
    }

    let (refresh_tx, refresh_rx) = std::sync::mpsc::channel::<(String, Vec<(String, String)>)>();
    let mut fetching: HashSet<String> = HashSet::new();
    let mut fetch_failed: HashSet<String> = HashSet::new();
    let kick = |p: &PaneProvider,
                key: Option<String>,
                fetching: &mut HashSet<String>,
                tx: &std::sync::mpsc::Sender<(String, Vec<(String, String)>)>| {
        if !fetching.insert(p.list_key.clone()) {
            return;
        }
        let installed = p.installed.clone();
        let base = p.item.base_url.clone();
        let list_key = p.list_key.clone();
        let tx = tx.clone();
        std::thread::spawn(move || {
            let live = fetch_models_live(&list_key, installed, &base, key.as_deref());
            let _ = tx.send((list_key, live));
        });
    };

    let committed = (|| -> anyhow::Result<PanesOutcome> {
        let saved = catalog::saved_config_locked();
        let saved_lists = SavedLists::load();
        let mut dirty = true;
        let mut seen = None;
        loop {
            if let Ok(up) = ollama_rx.try_recv()
                && up != ollama
            {
                dirty = true;
                ollama = up;
                let keep = row_provider(&rail, &rows, rail_sel).map(|p| p.item.id.clone());
                (rail, keys) = ranked_rail(config, ollama, provider_index.as_ref());
                logins.start(installed_of(&rail));
                rows = rail_rows(&rail, open);
                rail_sel = keep
                    .and_then(|id| rail.iter().position(|p| p.item.id == id))
                    .and_then(|i| rows.iter().position(|r| *r == RailRow::Provider(i)))
                    .unwrap_or(rail_sel)
                    .min(rows.len().saturating_sub(1));
            }
            if let Ok(index) = index_rx.try_recv() {
                dirty = true;
                provider_index = index;
                let keep = row_provider(&rail, &rows, rail_sel).map(|p| p.item.id.clone());
                (rail, keys) = ranked_rail(config, ollama, provider_index.as_ref());
                logins.start(installed_of(&rail));
                rows = rail_rows(&rail, open);
                rail_sel = keep
                    .and_then(|id| rail.iter().position(|p| p.item.id == id))
                    .and_then(|i| rows.iter().position(|r| *r == RailRow::Provider(i)))
                    .unwrap_or(rail_sel)
                    .min(rows.len().saturating_sub(1));
            }
            logins.pump();
            while let Ok(job) = job_rx.try_recv() {
                dirty = true;
                let reload = match job {
                    Job::Login(Ok(_)) => {
                        portal = None;
                        notice = Some("Signed in to Gray".to_string());
                        whoami(&job_tx);
                        true
                    }
                    Job::Login(Err(e)) => {
                        if let Some(pb) = portal.as_mut() {
                            pb.busy = false;
                            pb.error = Some(e);
                        }
                        false
                    }
                    Job::Logout(r) => {
                        portal_who = None;
                        notice = Some(match r {
                            Ok(msg) => msg.lines().next().unwrap_or("Signed out").to_string(),
                            Err(e) => e,
                        });
                        true
                    }
                    Job::Whoami(who) => {
                        portal_who = who;
                        false
                    }
                };
                if reload {
                    portal_in = catalog::load_registry_token().is_some();
                    let keep = row_provider(&rail, &rows, rail_sel).map(|p| p.item.id.clone());
                    (rail, keys) = ranked_rail(config, ollama, provider_index.as_ref());
                    rows = rail_rows(&rail, open);
                    rail_sel = reselect(&rail, &rows, keep.as_deref(), rail_sel);
                }
            }
            while let Ok((list_key, live)) = refresh_rx.try_recv() {
                dirty = true;
                fetching.remove(&list_key);
                if list_key != viewed_list {
                    viewed_list.clear();
                }
                if live.is_empty() {
                    fetch_failed.insert(list_key);
                    continue;
                }
                fetch_failed.remove(&list_key);
                if let Some(p) = rail.iter().find(|p| p.list_key == list_key) {
                    model_cache.insert(
                        list_key.clone(),
                        merge_models(&list_key, &p.item.base_url, live),
                    );
                }
            }

            if std::mem::take(&mut do_remove)
                && let Some(p) = row_provider(&rail, &rows, rail_sel)
            {
                let id = p.item.id.clone();
                let name = super::connect::forget_provider(&p.item, config)?;
                before = config.clone();
                (rail, keys) = ranked_rail(config, ollama, provider_index.as_ref());
                logins.start(installed_of(&rail));
                rows = rail_rows(&rail, open);
                rail_sel = rail
                    .iter()
                    .position(|q| q.item.id == id)
                    .and_then(|i| rows.iter().position(|r| *r == RailRow::Provider(i)))
                    .unwrap_or(rail_sel)
                    .min(rows.len().saturating_sub(1));
                place_current = true;
                model_top = 0;
                notice = Some(format!("Removed {name}"));
                removed = Some(name);
            }
            for p in &mut rail {
                p.native_connected = p.installed.as_ref().is_some_and(|installed| {
                    installed.auth_method.kind != "oauth"
                        && logins.strip(installed).is_some_and(|strip| {
                            strip
                                .items
                                .iter()
                                .any(|item| matches!(item, super::logins::Item::Login(_)))
                        })
                });
            }
            let sel_provider = match rows.get(rail_sel) {
                Some(RailRow::Provider(i)) => Some(*i),
                _ => None,
            };
            if !filter.is_empty() && filter_home.is_none() {
                filter_home = sel_provider;
            }
            let wanted = filter.trim().to_lowercase();
            let home_hits = filter_home
                .and_then(|i| model_cache.get(&rail[i].list_key))
                .is_some_and(|ms| {
                    ms.iter().any(|(id, name)| {
                        id.to_lowercase().contains(&wanted) || name.to_lowercase().contains(&wanted)
                    })
                });
            let rail_filtered = !home_hits && rail_filter_hits(&rail, &filter);
            rows = if rail_filtered {
                rail_rows_for(&rail, open, &filter)
            } else {
                rail_rows(&rail, open)
            };
            let names_filter = |i: usize| rail[i].item.name.to_lowercase().contains(&wanted);
            let row_of = |i: usize| rows.iter().position(|r| *r == RailRow::Provider(i));
            let moved = std::mem::take(&mut filter_moved);
            rail_sel = if moved && rail_filtered {
                filter_home
                    .filter(|&i| names_filter(i))
                    .and_then(row_of)
                    .or_else(|| {
                        rows.iter()
                            .position(|r| matches!(r, RailRow::Provider(i) if names_filter(*i)))
                    })
                    .unwrap_or(0)
            } else if moved {
                filter_home
                    .and_then(row_of)
                    .or_else(|| sel_provider.and_then(row_of))
                    .unwrap_or(rail_sel)
            } else {
                sel_provider.and_then(row_of).unwrap_or(rail_sel)
            }
            .min(rows.len().saturating_sub(1));
            if filter.is_empty() {
                filter_home = None;
            }
            rail_top = rail_top.min(rail_sel);
            let provider = row_provider(&rail, &rows, rail_sel);
            let adoptable = provider.is_some_and(|p| p.adoptable(&keys));
            let all_models = provider
                .map(|p| {
                    models_for(
                        p,
                        &mut model_cache,
                        saved_lists.as_ref(),
                        &saved,
                        &mut viewed_list,
                    )
                    .to_vec()
                })
                .unwrap_or_default();
            if let Some(p) = provider
                && adoptable
                && !fetch_failed.contains(&p.list_key)
                && (all_models.is_empty() || model_refresh_due(&p.list_key))
            {
                kick(p, p.key(&keys, config), &mut fetching, &refresh_tx);
            }
            let models: Vec<(String, String)> = if filter.is_empty() || rail_filtered {
                all_models
            } else {
                let f = filter.to_lowercase();
                all_models
                    .into_iter()
                    .filter(|(id, name)| {
                        id.to_lowercase().contains(&f) || name.to_lowercase().contains(&f)
                    })
                    .collect()
            };
            let scope = provider.map_or("", |p| p.list_key.as_str());
            if place_current {
                place_current = false;
                let active = provider
                    .filter(|p| provider_is_active(p, config))
                    .and(config.model.as_deref());
                model_sel = start_row(scope, &models, focus_row.take().as_deref().or(active));
            }
            model_sel = clamp_sel(model_sel, models.len());
            let scoped = provider
                .map(|p| scoped_config(config, p, &keys))
                .unwrap_or_else(|| config.clone());

            let term = terminal.size()?;
            let term_area = Rect::new(0, 0, term.width, term.height);
            let strip = provider
                .and_then(|p| p.installed.as_ref())
                .and_then(|i| logins.strip(i));
            match &strip {
                Some(st) => strip_sel = strip_sel.min(st.items.len().saturating_sub(1)),
                None => {
                    adding = None;
                    if focus == Focus::Logins {
                        focus = Focus::Rail;
                    }
                }
            }
            let pane_w = geo(term_area).pane.width as usize;
            let (strip_lines, strip_live) = match pane_section(
                provider,
                strip.as_ref(),
                pty.is_some() || portal.is_some(),
                portal_in && portal_who.is_some(),
            ) {
                PaneSection::Logins(st) => {
                    let max_list = list_height(term.height);
                    let max_body = max_list.saturating_sub(10).clamp(5, 8);
                    (
                        logins.lines(
                            provider.map_or("", |p| p.item.name.as_str()),
                            st,
                            (focus == Focus::Logins).then_some(strip_sel),
                            strip_sel,
                            &mut strip_top,
                            max_body,
                            adding.as_deref(),
                            pane_w,
                        ),
                        true,
                    )
                }
                PaneSection::Portal => (
                    super::logins::portal_section(
                        provider.map_or("Gray", |p| p.item.name.as_str()),
                        portal_who.as_deref(),
                        pane_w,
                    ),
                    false,
                ),
                PaneSection::None => (Vec::new(), false),
            };
            if let Some(pt) = pty.as_mut() {
                let pane = geo(term_area).pane;
                pt.tick(Rect::new(
                    pane.x + 1,
                    pane.y + 1,
                    pane.width.saturating_sub(2),
                    pane.height.saturating_sub(2),
                ));
                pt.open_link_once();
            }
            let list_h = list_height(term.height);
            let model_h = list_h
                .saturating_sub(strip_rows(list_h, strip_lines.len()))
                .max(1);
            if rail_sel < rail_top {
                rail_top = rail_sel;
            } else if rail_sel >= rail_top + list_h {
                rail_top = rail_sel + 1 - list_h;
            }
            if model_sel < model_top {
                model_top = model_sel;
            } else if model_sel >= model_top + model_h {
                model_top = model_sel + 1 - model_h;
            }

            let highlighted = models.get(model_sel).map(|(id, _)| id.clone());
            let shown = provider
                .zip(highlighted.as_deref())
                .and_then(|(p, id)| efforts.shown(&scoped, &saved, p, id));
            let fast_supported = toggles.fast
                || highlighted.as_deref().is_some_and(|id| {
                    fast_wire(scope, id, shown, &models, &Parts::new()).is_some()
                });

            let tags: Vec<_> = rail
                .iter()
                .map(|p| {
                    let tag = p.installed.as_ref().and_then(|i| logins.rail_tag(i));
                    let tag = tag.map(|tag| match tag {
                        super::logins::Tag::Pct(pct) => format!("{pct}"),
                        super::logins::Tag::Loading(pct) => format!("loading {pct:?}"),
                        super::logins::Tag::Expired => "expired".to_string(),
                    });
                    (p.native_connected, tag)
                })
                .collect();
            let refreshing = strip
                .as_ref()
                .and_then(|st| st.plugin())
                .is_some_and(|p| logins.refreshing(p));
            let now_seen = Some((term, tags, strip_lines.clone(), refreshing));
            if seen != now_seen {
                seen = now_seen;
                dirty = true;
            }

            let backlog = !first_draw && poll(std::time::Duration::ZERO)?;
            if !backlog {
                if let Some(id) = highlighted.as_deref()
                    && let Some(shape) =
                        super::variants::row_shape(scope, id).filter(|sh| sh.is_composite())
                {
                    if slot_model.as_deref() != Some(id) {
                        slot_model = Some(id.to_string());
                        slot_sel = 0;
                        let seed =
                            (config.model.as_deref() == Some(id)).then_some(&config.model_parts);
                        slot_parts = shape.settle_parts(seed);
                        let levels = row_levels(scope, id, toggles.fast, &slot_parts);
                        if !slot_effort.as_deref().is_some_and(|e| levels.contains(&e)) {
                            slot_effort = levels.first().map(|s| (*s).to_string());
                        }
                    }
                } else if focus == Focus::Slots {
                    focus = Focus::Models;
                }
                if std::mem::take(&mut dirty) || pty.is_some() {
                    terminal.draw(|f| {
                        draw(
                            f,
                            &bg_snapshot,
                            &PaneView {
                                rail: &rail,
                                rows: &rows,
                                open,
                                rail_sel,
                                rail_top,
                                scoped: &scoped,
                                saved: &saved,
                                efforts: &efforts,
                                models: &models,
                                model_sel,
                                model_top,
                                focus,
                                filter: &filter,
                                adoptable,
                                fetch_failed: provider
                                    .is_some_and(|p| fetch_failed.contains(&p.list_key)),
                                toggles,
                                config,
                                confirm_remove,
                                notice: notice.as_deref(),
                                logins: &logins,
                                strip_lines: &strip_lines,
                                strip_live,
                                usage_plugin: strip.as_ref().and_then(|st| st.plugin()),
                                pty: pty.as_ref(),
                                portal: portal.as_ref(),
                                portal_in,
                                adding: adding.is_some(),
                                slot_sel,
                                slot_parts: &slot_parts,
                                slot_effort: slot_effort.as_deref(),
                            },
                        )
                    })?;
                }
            }
            if std::mem::take(&mut first_draw) {
                log::debug!(target: "gray_timing", "model_panes first_draw elapsed_ms={}", opened.elapsed().as_millis());
            }

            let wait = if pty.is_some() { 30 } else { 200 };
            if !poll(std::time::Duration::from_millis(wait))? {
                continue;
            }
            dirty = true;
            let key = match read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => key,
                Event::Paste(text) => {
                    let clean = || -> String {
                        text.chars().filter(|c| !c.is_control()).collect::<String>()
                    };
                    if let Some(pt) = pty.as_mut() {
                        pt.paste(&text);
                    } else if let Some(pb) = portal.as_mut() {
                        pb.buf.push_str(clean().trim());
                    } else if let Some(buf) = adding.as_mut() {
                        buf.push_str(clean().trim());
                    }
                    continue;
                }
                _ => continue,
            };
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            notice = None;
            let logout_armed = std::mem::take(&mut confirm_logout);
            if let Some(pt) = pty.as_mut() {
                if let super::login_pty::PtyKey::Close = pt.key(key) {
                    let plugin = pt.plugin.clone();
                    pty = None;
                    logins.refresh(&plugin, false);
                }
                continue;
            }
            if let Some(pb) = portal.as_mut() {
                match key.code {
                    KeyCode::Esc => portal = None,
                    KeyCode::Char('c') if ctrl => portal = None,
                    KeyCode::Char('u') if ctrl => pb.buf.clear(),
                    KeyCode::Enter if !pb.busy && !pb.buf.trim().is_empty() => {
                        pb.busy = true;
                        pb.error = None;
                        let code = pb.buf.trim().to_string();
                        let tx = job_tx.clone();
                        std::thread::spawn(move || {
                            let r = super::logins::portal_cmd(&["login", &code]);
                            let _ = tx.send(Job::Login(r));
                        });
                    }
                    KeyCode::Backspace => {
                        pb.buf.pop();
                    }
                    KeyCode::Char(ch) if !ctrl => pb.buf.push(ch),
                    _ => {}
                }
                continue;
            }
            if let Some(buf) = adding.as_mut() {
                match key.code {
                    KeyCode::Esc => adding = None,
                    KeyCode::Char('c') if ctrl => adding = None,
                    KeyCode::Enter => {
                        let label = buf.trim().to_string();
                        if label.is_empty() {
                            continue;
                        }
                        adding = None;
                        let Some(plugin) = strip.as_ref().and_then(|st| st.plugin()) else {
                            continue;
                        };
                        let Some(argv) = logins.has_cli(plugin) else {
                            continue;
                        };
                        let pane = geo(term_area).pane;
                        let inner = Rect::new(
                            pane.x + 1,
                            pane.y + 1,
                            pane.width.saturating_sub(2),
                            pane.height.saturating_sub(2),
                        );
                        match super::login_pty::PtyPane::spawn(
                            plugin,
                            format!("add login · {label}"),
                            &argv,
                            &["account", "add", &label],
                            inner,
                        ) {
                            Ok(p) => pty = Some(p),
                            Err(e) => notice = Some(format!("add login failed: {e}")),
                        }
                    }
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Char(ch) if !ctrl && !ch.is_whitespace() => buf.push(ch),
                    _ => {}
                }
                continue;
            }
            let moving = crate::keymap::select_move(&key);
            if focus == Focus::Logins
                && !(shift && moving.is_some())
                && let Some(st) = strip.as_ref()
            {
                use super::logins::{Item, Verb};
                let pending = confirm_login.take();
                let sel_label = match st.items.get(strip_sel) {
                    Some(Item::Login(Some(l))) => Some(l.clone()),
                    _ => None,
                };
                let can_add = st.plugin().is_some();
                if let Some(up) = moving {
                    strip_sel = if up {
                        strip_sel.saturating_sub(1)
                    } else {
                        (strip_sel + 1).min(st.items.len().saturating_sub(1))
                    };
                    continue;
                }
                match key.code {
                    KeyCode::Tab | KeyCode::BackTab => focus = Focus::Models,
                    KeyCode::Esc if pending.is_some() => {}
                    KeyCode::Esc | KeyCode::Left => focus = Focus::Rail,
                    KeyCode::Char('c') if ctrl => return Ok(PanesOutcome::Dismissed),
                    KeyCode::Char('r') if ctrl => toggles.toggle_reasoning(),
                    KeyCode::Char('a') if can_add => {
                        adding = Some(String::new());
                        strip_sel = st.items.len().saturating_sub(1);
                    }
                    KeyCode::Enter if can_add && st.items.get(strip_sel) == Some(&Item::Add) => {
                        adding = Some(String::new());
                    }
                    KeyCode::Enter
                        if sel_label
                            .as_deref()
                            .zip(st.plugin())
                            .is_some_and(|(l, p)| logins.signed_out(p, l)) =>
                    {
                        let (Some(label), Some(plugin)) = (sel_label.clone(), st.plugin()) else {
                            continue;
                        };
                        let Some(argv) = logins.has_cli(plugin) else {
                            continue;
                        };
                        let pane = geo(term_area).pane;
                        let inner = Rect::new(
                            pane.x + 1,
                            pane.y + 1,
                            pane.width.saturating_sub(2),
                            pane.height.saturating_sub(2),
                        );
                        match super::login_pty::PtyPane::spawn(
                            plugin,
                            format!("log in · {label}"),
                            &argv,
                            &["account", "login", &label],
                            inner,
                        ) {
                            Ok(p) => pty = Some(p),
                            Err(e) => notice = Some(format!("log in failed: {e}")),
                        }
                    }
                    KeyCode::Enter => {
                        if let Some(l) = &sel_label {
                            notice = Some(logins.act(st, Verb::Pin(l)));
                        }
                    }
                    KeyCode::Char('a') => {
                        notice = Some("no account CLI for this provider".to_string());
                    }
                    KeyCode::Char('p') => {
                        if let Some(l) = &sel_label {
                            notice = Some(logins.act(st, Verb::Pin(l)));
                        }
                    }
                    KeyCode::Char('c') => notice = Some(logins.act(st, Verb::Unpin)),
                    KeyCode::Char('d') => {
                        if let Some(l) = sel_label {
                            if pending.as_deref() == Some(l.as_str()) {
                                notice = Some(logins.act(st, Verb::Remove(&l)));
                            } else {
                                notice = Some(format!("press d again to remove {l} · esc cancels"));
                                confirm_login = Some(l);
                            }
                        }
                    }
                    KeyCode::Char('s') => notice = Some(logins.act(st, Verb::Strategy)),
                    KeyCode::Char('r') => {
                        if let Some(pl) = st.plugin() {
                            logins.refresh(pl, true);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if focus == Focus::Slots {
                if let (Some(p), Some(id)) = (provider, highlighted.as_deref())
                    && let Some(shape) =
                        super::variants::row_shape(scope, id).filter(|sh| sh.is_composite())
                {
                    let n_slots = shape.slots.len().max(1);
                    if let Some(up) = moving {
                        slot_sel = if up {
                            slot_sel.saturating_sub(1)
                        } else {
                            (slot_sel + 1).min(n_slots - 1)
                        };
                        continue;
                    }
                    match key.code {
                        KeyCode::Esc => focus = Focus::Models,
                        KeyCode::Left | KeyCode::Right => {
                            if let Some(slot) = shape.slots.get(slot_sel)
                                && !slot.options.is_empty()
                            {
                                let cur = slot_parts.get(&slot.key).map(String::as_str);
                                let idx = cur
                                    .and_then(|c| slot.options.iter().position(|o| o.id == c))
                                    .unwrap_or(0);
                                let next_idx = if key.code == KeyCode::Right {
                                    (idx + 1) % slot.options.len()
                                } else {
                                    (idx + slot.options.len() - 1) % slot.options.len()
                                };
                                if let Some(next_parts) = shape.option_parts(
                                    &slot_parts,
                                    &slot.key,
                                    &slot.options[next_idx].id,
                                ) {
                                    slot_parts = next_parts;
                                }
                            }
                        }
                        KeyCode::Tab => {
                            let levels = row_levels(scope, id, toggles.fast, &slot_parts);
                            if !levels.is_empty() {
                                let idx = slot_effort
                                    .as_deref()
                                    .and_then(|e| levels.iter().position(|l| *l == e))
                                    .unwrap_or(0);
                                slot_effort = Some(levels[(idx + 1) % levels.len()].to_string());
                            }
                        }
                        KeyCode::Enter => {
                            commit_pick(
                                config,
                                p,
                                &keys,
                                id,
                                Some(&slot_parts),
                                (slot_effort.as_deref(), slot_effort.is_some()),
                                toggles,
                            )?;
                            return Ok(PanesOutcome::Picked);
                        }
                        _ => {}
                    }
                    continue;
                }
                focus = Focus::Models;
            }
            if std::mem::take(&mut confirm_remove) {
                do_remove = key.code == KeyCode::Enter;
                continue;
            }
            let last_model = models.len().saturating_sub(1);
            if let Some(up) = moving {
                if shift || focus == Focus::Rail {
                    rail_sel = rail_step(&rows, rail_sel, up);
                    place_current = true;
                    model_top = 0;
                    strip_sel = 0;
                } else if up {
                    model_sel = model_sel.saturating_sub(1);
                } else {
                    model_sel = (model_sel + 1).min(last_model);
                }
                continue;
            }
            match key.code {
                KeyCode::Esc if !filter.is_empty() => {
                    filter.clear();
                    filter_moved = true;
                }
                KeyCode::Esc => return Ok(PanesOutcome::Dismissed),
                KeyCode::Char('c') if ctrl => return Ok(PanesOutcome::Dismissed),
                KeyCode::Char('r') if ctrl => toggles.toggle_reasoning(),
                KeyCode::Char('f') if ctrl => {
                    if fast_supported {
                        toggles.toggle_fast(true);
                    } else if let Some(id) = highlighted.as_deref() {
                        notice = Some(format!("no fast mode for {id}"));
                    }
                }
                KeyCode::Delete => confirm_remove = provider.is_some_and(|p| p.removable),
                KeyCode::Char('d') if ctrl => {
                    confirm_remove = provider.is_some_and(|p| p.removable);
                }
                KeyCode::Enter => match focus {
                    _ if rows.get(rail_sel) == Some(&RailRow::Group) => {
                        open = !open;
                        rows = rail_rows(&rail, open);
                    }
                    _ if !adoptable
                        && provider.is_some_and(|p| p.item.id == catalog::GRAY_PORTAL_ID) =>
                    {
                        portal = Some(PortalBox::default());
                        if !std::mem::replace(&mut portal_opened, true) {
                            crate::util::open_in_browser(PORTAL_URL);
                        }
                    }
                    _ if !adoptable => {
                        if let Some(p) = provider {
                            if let Some(name) = &p.install {
                                return Ok(PanesOutcome::Install(name.clone()));
                            }
                            return Ok(PanesOutcome::Connect(p.item.id.clone()));
                        }
                    }
                    _ if models.is_empty()
                        && provider.is_some_and(|p| fetch_failed.contains(&p.list_key)) =>
                    {
                        if let Some(p) = provider {
                            fetch_failed.remove(&p.list_key);
                            model_cache.remove(&p.list_key);
                            fetching.remove(&p.list_key);
                        }
                    }
                    Focus::Rail | Focus::Logins | Focus::Slots => focus = Focus::Models,
                    Focus::Models => {
                        let (Some(p), Some(id)) = (provider, highlighted.as_deref()) else {
                            continue;
                        };
                        if is_composite(scope, id) {
                            focus = Focus::Slots;
                            slot_sel = 0;
                            continue;
                        }
                        let stepped = efforts.was_stepped(p, id);
                        commit_pick(config, p, &keys, id, None, (shown, stepped), toggles)?;
                        return Ok(PanesOutcome::Picked);
                    }
                },
                KeyCode::Up | KeyCode::Down if shift => {
                    rail_sel = rail_step(&rows, rail_sel, key.code == KeyCode::Up);
                    focus = Focus::Rail;
                    place_current = true;
                    model_top = 0;
                    strip_sel = 0;
                }
                KeyCode::PageUp => model_sel = model_sel.saturating_sub(model_h),
                KeyCode::PageDown => model_sel = (model_sel + model_h).min(last_model),
                KeyCode::Left | KeyCode::Right if focus == Focus::Models => {
                    let forward = key.code == KeyCode::Right;
                    let mut moved = false;
                    if let (Some(p), Some(id)) = (provider, highlighted.as_deref()) {
                        if let Some(shape) =
                            super::variants::row_shape(scope, id).filter(|sh| sh.is_composite())
                        {
                            if let Some(slot) = shape.slots.first()
                                && !slot.options.is_empty()
                            {
                                let cur = slot_parts.get(&slot.key).map(String::as_str);
                                let idx = cur
                                    .and_then(|c| slot.options.iter().position(|o| o.id == c))
                                    .unwrap_or(0);
                                let next_idx = if forward {
                                    (idx + 1) % slot.options.len()
                                } else {
                                    (idx + slot.options.len() - 1) % slot.options.len()
                                };
                                if let Some(next_parts) = shape.option_parts(
                                    &slot_parts,
                                    &slot.key,
                                    &slot.options[next_idx].id,
                                ) {
                                    slot_parts = next_parts;
                                    moved = true;
                                }
                            }
                        } else {
                            moved = efforts.step(&scoped, &saved, p, id, forward);
                        }
                    }
                    if !moved && !forward {
                        focus = Focus::Rail;
                    }
                }
                KeyCode::Left if focus == Focus::Rail => match rows.get(rail_sel).copied() {
                    Some(RailRow::Group) => {
                        open = false;
                        rows = rail_rows(&rail, open);
                    }
                    Some(RailRow::Provider(_)) => {
                        if let Some(parent) = enclosing_group(&rows, rail_sel) {
                            rail_sel = parent;
                        }
                    }
                    _ => {}
                },
                KeyCode::Right
                    if focus == Focus::Rail && rows.get(rail_sel) == Some(&RailRow::Group) =>
                {
                    open = true;
                    rows = rail_rows(&rail, open);
                }
                KeyCode::Right => focus = Focus::Models,
                KeyCode::Tab if strip.is_some() => {
                    focus = match focus {
                        Focus::Logins => Focus::Models,
                        _ => Focus::Logins,
                    };
                }
                KeyCode::Tab => {
                    if fast_supported {
                        toggles.toggle_fast(true);
                    } else if let Some(id) = highlighted.as_deref() {
                        notice = Some(format!("no fast mode for {id}"));
                    }
                }
                KeyCode::BackTab => {
                    focus = match focus {
                        Focus::Rail => Focus::Models,
                        Focus::Models | Focus::Logins | Focus::Slots => Focus::Rail,
                    };
                }
                KeyCode::Char('L')
                    if filter.is_empty()
                        && portal_in
                        && provider.is_some_and(|p| p.item.id == catalog::GRAY_PORTAL_ID) =>
                {
                    if logout_armed {
                        notice = Some("signing out…".to_string());
                        let tx = job_tx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(Job::Logout(super::logins::portal_cmd(&["logout"])));
                        });
                    } else {
                        confirm_logout = true;
                        notice = Some("press L again to log out of Gray".to_string());
                    }
                }
                KeyCode::Backspace => {
                    filter.pop();
                    filter_moved = true;
                    place_current = true;
                }
                KeyCode::Char(c) if !ctrl && !(filter.is_empty() && c == ' ') => {
                    filter.push(c);
                    filter_moved = true;
                    place_current = true;
                }
                _ => {}
            }
        }
    })();
    if !matches!(committed, Ok(PanesOutcome::Picked)) {
        *config = before;
    }
    if let Some(p) = rail.iter().find(|p| provider_is_active(p, config)) {
        cached_models(
            SavedLists::load().as_ref(),
            &catalog::saved_config_locked(),
            &p.list_key,
            &p.item.base_url,
        );
    }
    committed.map(|outcome| match (outcome, removed) {
        (PanesOutcome::Dismissed, Some(name)) => PanesOutcome::Removed(name),
        (outcome, _) => outcome,
    })
}
