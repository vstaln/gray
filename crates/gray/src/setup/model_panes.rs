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

struct Geo {
    outer: Rect,
    inner: Rect,
    rail_w: u16,
    pane: Rect,
    detail_y: u16,
}

fn modal_h(term_h: u16) -> u16 {
    term_h.clamp(10, MODAL_MAX_H).min(term_h.saturating_sub(2))
}

fn geo(area: Rect) -> Geo {
    let w = area.width.clamp(48, 84).min(area.width.saturating_sub(4));
    let h = modal_h(area.height);
    let outer = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    let inner = Rect::new(outer.x + 1, outer.y + 1, w - 2, h - 2);
    let rail_w = RAIL_W
        .min(inner.width * 2 / 5)
        .max(10)
        .min(inner.width.saturating_sub(6));
    let pane = Rect::new(
        inner.x + rail_w + 1,
        inner.y + 2,
        inner.width.saturating_sub(rail_w + 1),
        list_rows(inner.height) as u16,
    );
    let detail_y = inner.y + inner.height - if roomy(inner.height) { 3 } else { 2 };
    Geo {
        outer,
        inner,
        rail_w,
        pane,
        detail_y,
    }
}

fn strip_rows(list_h: usize, lines: usize) -> usize {
    if lines == 0 {
        0
    } else {
        lines.min(list_h.saturating_sub(4)) + 1
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_scrollbar(
    frame: &mut Frame,
    x: u16,
    y: u16,
    h: usize,
    total: usize,
    top: usize,
    visible: usize,
    thumb: Color,
    track: Color,
) {
    if h == 0 || visible == 0 || total <= visible {
        return;
    }
    let thumb_len = (h * visible / total).max(1).min(h);
    let max_top = total.saturating_sub(visible);
    let start = if max_top == 0 {
        0
    } else {
        top.min(max_top) * (h - thumb_len) / max_top
    };
    for i in 0..h {
        let (glyph, color) = if i >= start && i < start + thumb_len {
            ("┃", thumb)
        } else {
            ("│", track)
        };
        frame.render_widget(
            Paragraph::new(Span::styled(glyph, Style::default().fg(color))),
            Rect::new(x, y + i as u16, 1, 1),
        );
    }
}

fn fit_spans(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    for span in spans {
        let w = Span::width(&span);
        if used + w <= room {
            used += w;
            out.push(span);
            continue;
        }
        let left = room.saturating_sub(used);
        if left > 0 {
            out.push(Span::styled(fit_chars(&span.content, left), span.style));
        }
        break;
    }
    out
}

pub(crate) struct PaneProvider {
    pub(crate) item: ConnectItem,
    pub(crate) list_key: String,
    pub(crate) connected: bool,
    native_connected: bool,
    pub(crate) removable: bool,
    pub(crate) installed: Option<InstalledProvider>,
    pub(crate) detected: bool,
    pub(crate) pending: bool,
    pub(crate) install: Option<String>,
}

impl PaneProvider {
    pub(crate) fn list_key(item: &ConnectItem) -> String {
        match &item.auth {
            ConnectAuth::Plugin { .. } => plugin_models_key(&item.id),
            _ => item.base_url.clone(),
        }
    }

    pub(crate) fn adoptable(&self, keys: &BTreeMap<String, String>) -> bool {
        self.install.is_none()
            && (self.connected || self.item.no_auth || keys.contains_key(&self.item.id))
    }

    pub(crate) fn key(&self, keys: &BTreeMap<String, String>, config: &Config) -> Option<String> {
        keys.get(&self.item.id)
            .cloned()
            .or_else(|| {
                provider_is_active(self, config)
                    .then(|| config.api_key.clone())
                    .flatten()
            })
            .filter(|k| !k.is_empty())
    }
}

fn fetch_provider_index() -> Option<gray_pkg::index::Index> {
    let client = gray_pkg::fetch::client().ok()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let secs = std::time::Duration::from_secs(5);
        if let Ok(Ok(index)) =
            tokio::time::timeout(secs, gray_pkg::index::fetch_hub_index(&client)).await
        {
            return Some(index);
        }
        tokio::time::timeout(secs, gray_pkg::index::fetch_index(&client))
            .await
            .ok()?
            .ok()
    })
}

pub(crate) fn build_rail(
    config: &Config,
    ollama: bool,
    index: Option<&gray_pkg::index::Index>,
) -> (Vec<PaneProvider>, BTreeMap<String, String>) {
    let catalog = catalog::load_catalog().unwrap_or_default();
    let home = crate::setup::catalog::gray_home().ok();
    let providers = home
        .as_ref()
        .map(|home| ProviderRegistry::load_cached(home).installed())
        .unwrap_or_default();
    let mut customs = load_custom_endpoints();
    let mut items = build_connect_items(&catalog, &providers, &customs);
    let base = normalize_custom_base_url(&config.base_url);
    let listed = config.credential_source == "plugin"
        || items.iter().any(|i| {
            !matches!(i.auth, ConnectAuth::Plugin { .. })
                && normalize_custom_base_url(&i.base_url) == base
        });
    let unsaved = (config.model.is_some() && !listed).then(|| catalog::custom_key_id(&base));
    if unsaved.is_some() {
        customs.push(catalog::CustomEndpoint {
            name: catalog::custom_display_name(&base),
            base_url: base,
            keyless: config.api_key.as_deref().unwrap_or_default().is_empty(),
        });
        items = build_connect_items(&catalog, &providers, &customs);
    }
    let mut auth = load_connect_auth();
    let registry_token = catalog::load_registry_token();
    if let Some(token) = registry_token.clone() {
        auth.entry(catalog::GRAY_PORTAL_ID.to_string())
            .or_insert(AuthEntry::Key(token));
    }
    let detected = detect_connect_candidates(ollama, |k| std::env::var(k).ok());
    sort_connect_items(&mut items, config, &auth, &detected);
    let mut keys = load_auth_keys();
    if let Some(token) = registry_token {
        keys.entry(catalog::GRAY_PORTAL_ID.to_string())
            .or_insert(token);
    }

    let mut rail: Vec<PaneProvider> = items
        .into_iter()
        .map(|item| {
            let installed = match &item.auth {
                ConnectAuth::Plugin { .. } => providers
                    .iter()
                    .find(|p| p.provider_id() == item.id)
                    .cloned(),
                _ => None,
            };
            PaneProvider {
                connected: item.is_connected(config, &auth),
                native_connected: false,
                removable: unsaved.as_ref() != Some(&item.id)
                    && super::connect::is_removable(&item, config, &auth),
                list_key: PaneProvider::list_key(&item),
                detected: detected.contains_key(&item.id),
                pending: false,
                installed,
                install: None,
                item,
            }
        })
        .collect();

    if let (Some(index), Some(home)) = (index, home.as_ref()) {
        let installed_names = crate::plugin_cli::installed_names(home);
        for (key, entry) in &index.plugins {
            if installed_names.contains(key.as_str()) || entry.providers.is_empty() {
                continue;
            }
            rail.push(PaneProvider {
                item: ConnectItem {
                    id: format!("plugin:{key}"),
                    name: entry
                        .providers
                        .first()
                        .map(|d| d.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| key.clone()),
                    sublabel: "(not installed)".to_string(),
                    base_url: String::new(),
                    no_auth: false,
                    auth: ConnectAuth::None,
                },
                list_key: format!("plugin:{key}"),
                connected: false,
                native_connected: false,
                removable: false,
                installed: None,
                detected: false,
                pending: false,
                install: Some(key.to_string()),
            });
        }
    }
    (rail, keys)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailRow {
    Provider(usize),
    Group,
    Spacer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupId {
    Logins,
    OAuth,
    ApiKey,
}

impl GroupId {
    pub(crate) fn label(self) -> &'static str {
        match self {
            GroupId::Logins => "Logins",
            GroupId::OAuth => "OAuth",
            GroupId::ApiKey => "API keys",
        }
    }
}

pub(crate) enum Place {
    Flat,
    Group(GroupId),
}

pub(crate) fn place(p: &PaneProvider) -> Place {
    if p.install.is_some() {
        return Place::Group(GroupId::Logins);
    }
    match &p.item.auth {
        ConnectAuth::Plugin { .. } => {
            let oauth = p
                .installed
                .as_ref()
                .is_some_and(|i| i.auth_method.kind == "oauth");
            Place::Group(if oauth {
                GroupId::OAuth
            } else {
                GroupId::Logins
            })
        }
        ConnectAuth::ApiKey => {
            if p.item.id == "custom"
                || p.connected
                || p.detected
                || p.pending
                || p.item.id.starts_with("custom:")
            {
                Place::Flat
            } else {
                Place::Group(GroupId::ApiKey)
            }
        }
        ConnectAuth::None => Place::Flat,
    }
}

const NOT_CONNECTED: &str = "Not connected";

fn rail_available(p: &PaneProvider) -> bool {
    p.install.is_none()
        && (p.connected || p.native_connected || p.pending || (p.item.id == "ollama" && p.detected))
}

fn rail_rows(rail: &[PaneProvider], open: bool) -> Vec<RailRow> {
    let mut rows = Vec::new();
    let mut unavailable = Vec::new();
    let mut custom = None;
    for (i, p) in rail.iter().enumerate() {
        let row = RailRow::Provider(i);
        match p.item.id.as_str() {
            catalog::GRAY_PORTAL_ID => {
                rows.insert(0, row);
                rows.insert(1, RailRow::Spacer);
            }
            "custom" => custom = Some(row),
            _ if rail_available(p) => rows.push(row),
            _ => unavailable.push(row),
        }
    }
    if !unavailable.is_empty() || custom.is_some() {
        rows.push(RailRow::Group);
        if open {
            rows.extend(unavailable);
            rows.extend(custom);
        }
    }
    rows
}

fn rail_filter_hits(rail: &[PaneProvider], filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    !f.is_empty() && rail.iter().any(|p| p.item.name.to_lowercase().contains(&f))
}

fn rail_rows_for(rail: &[PaneProvider], open: bool, filter: &str) -> Vec<RailRow> {
    if !rail_filter_hits(rail, filter) {
        return rail_rows(rail, open);
    }
    let f = filter.trim().to_lowercase();
    let mut out = Vec::new();
    let mut header = None;
    for r in rail_rows(rail, true) {
        match r {
            RailRow::Group => header = Some(r),
            RailRow::Provider(i)
                if rail[i].item.id == catalog::GRAY_PORTAL_ID
                    || rail[i].item.name.to_lowercase().contains(&f) =>
            {
                out.extend(header.take());
                out.push(r);
            }
            RailRow::Provider(_) | RailRow::Spacer => {}
        }
    }
    out
}

fn group_count(rail: &[PaneProvider]) -> usize {
    rail.iter()
        .filter(|p| p.item.id != catalog::GRAY_PORTAL_ID)
        .filter(|p| p.item.id == "custom" || !rail_available(p))
        .count()
}

fn enclosing_group(rows: &[RailRow], sel: usize) -> Option<usize> {
    let mut parent = None;
    for (i, r) in rows.iter().enumerate() {
        if i == sel {
            return parent;
        }
        if matches!(r, RailRow::Group) {
            parent = Some(i);
        }
    }
    None
}

fn row_provider<'a>(
    rail: &'a [PaneProvider],
    rows: &[RailRow],
    sel: usize,
) -> Option<&'a PaneProvider> {
    match rows.get(sel) {
        Some(RailRow::Provider(i)) => rail.get(*i),
        _ => None,
    }
}

fn rail_step(rows: &[RailRow], sel: usize, up: bool) -> usize {
    let mut at = sel;
    loop {
        let next = if up {
            at.checked_sub(1)
        } else {
            (at + 1 < rows.len()).then_some(at + 1)
        };
        let Some(next) = next else {
            return sel;
        };
        if !matches!(rows[next], RailRow::Spacer) {
            return next;
        }
        at = next;
    }
}

fn active_rail_index(rail: &[PaneProvider], config: &Config) -> usize {
    rail.iter()
        .position(|p| p.pending)
        .or_else(|| rail.iter().position(|p| provider_is_active(p, config)))
        .unwrap_or(0)
}

fn active_row_index(rail: &[PaneProvider], rows: &[RailRow], config: &Config) -> usize {
    let target = active_rail_index(rail, config);
    rows.iter()
        .position(|r| *r == RailRow::Provider(target))
        .unwrap_or(0)
}

pub(crate) fn provider_is_active(p: &PaneProvider, config: &Config) -> bool {
    if config.credential_source == "plugin" || matches!(p.item.auth, ConnectAuth::Plugin { .. }) {
        return config.credential_source == "plugin" && config.provider_id == p.item.id;
    }
    !p.item.base_url.is_empty()
        && normalize_custom_base_url(&p.item.base_url)
            == normalize_custom_base_url(&config.base_url)
}

pub(crate) fn scoped_config(
    config: &Config,
    p: &PaneProvider,
    keys: &BTreeMap<String, String>,
) -> Config {
    let mut scoped = config.clone();
    if !provider_is_active(p, config) {
        scoped.model = None;
    }
    if let Some(installed) = &p.installed {
        scoped.base_url = installed.provider.transport.base_url.to_string();
        scoped.provider_id = installed.provider_id();
        scoped.credential_source = "plugin".to_string();
        scoped.auth_ref = installed.auth_ref();
        scoped.api_key = None;
    } else {
        scoped.base_url = p.item.base_url.clone();
        scoped.provider_id.clear();
        scoped.credential_source.clear();
        scoped.auth_ref.clear();
        scoped.api_key = p.key(keys, config);
    }
    scoped
}

#[derive(Default)]
struct PaneEfforts {
    stepped: HashMap<String, &'static str>,
}

impl PaneEfforts {
    fn key(p: &PaneProvider, model: &str) -> String {
        format!("{}\u{1f}{model}", p.list_key)
    }

    fn shown(
        &self,
        scoped: &Config,
        saved: &SavedConfig,
        p: &PaneProvider,
        model: &str,
    ) -> Option<&'static str> {
        let levels = row_levels(&p.list_key, model, false, &Parts::new());
        let initial = initial_effort_in(&p.list_key, scoped, saved, model, &levels)?;
        let want = self
            .stepped
            .get(&Self::key(p, model))
            .copied()
            .unwrap_or(initial);
        if levels.contains(&want) {
            Some(want)
        } else {
            super::variants::clamp_to_levels(&levels, want).or(Some(initial))
        }
    }

    fn was_stepped(&self, p: &PaneProvider, model: &str) -> bool {
        self.stepped.contains_key(&Self::key(p, model))
    }

    fn step(
        &mut self,
        scoped: &Config,
        saved: &SavedConfig,
        p: &PaneProvider,
        model: &str,
        forward: bool,
    ) -> bool {
        let Some(cur) = self.shown(scoped, saved, p, model) else {
            return false;
        };
        let levels = row_levels(&p.list_key, model, false, &Parts::new());
        let pos = levels.iter().position(|l| *l == cur).unwrap_or(0);
        let next = if forward {
            (pos + 1).min(levels.len().saturating_sub(1))
        } else {
            pos.saturating_sub(1)
        };
        match levels.get(next) {
            Some(level) if next != pos || levels.get(pos) != Some(&cur) => {
                self.stepped.insert(Self::key(p, model), level);
                true
            }
            _ => false,
        }
    }
}

fn is_composite(scope: &str, model: &str) -> bool {
    super::variants::row_shape(scope, model).is_some_and(|s| s.is_composite())
}

fn start_row(scope: &str, models: &[(String, String)], active: Option<&str>) -> usize {
    active
        .and_then(|cur| models.iter().position(|(id, _)| id == cur))
        .or_else(|| models.iter().position(|(id, _)| !is_composite(scope, id)))
        .unwrap_or(0)
}

pub(crate) struct SavedLists {
    home: std::path::PathBuf,
    lists: BTreeMap<String, Vec<super::variants::CachedRow>>,
}

impl SavedLists {
    pub(crate) fn load() -> Option<Self> {
        let home = catalog::gray_home().ok()?;
        let lists = super::context::provider_model_lists(&home);
        Some(Self { home, lists })
    }

    pub(crate) fn models(
        &self,
        saved: &SavedConfig,
        list_key: &str,
        sort_base: &str,
    ) -> Vec<(String, String)> {
        let mut models = super::context::provider_model_list_in(&self.home, &self.lists, list_key);
        saved.sort_models(list_key, sort_base, &mut models);
        models
    }
}

pub(crate) fn cached_models(
    lists: Option<&SavedLists>,
    saved: &SavedConfig,
    list_key: &str,
    base_url: &str,
) -> Vec<(String, String)> {
    let load = |key: &str| match lists {
        Some(l) => l.models(saved, key, base_url),
        None => saved_models_for(key, base_url),
    };
    let mut models = load(list_key);
    if models.is_empty() {
        let alt = normalize_custom_base_url(base_url);
        if alt != list_key {
            models = load(&alt);
        }
    }
    models
}

fn models_for<'a>(
    p: &PaneProvider,
    cache: &'a mut HashMap<String, Vec<(String, String)>>,
    lists: Option<&SavedLists>,
    saved: &SavedConfig,
    viewed: &mut String,
) -> &'a [(String, String)] {
    if *viewed != p.list_key {
        viewed.clone_from(&p.list_key);
        let fresh = cached_models(lists, saved, &p.list_key, &p.item.base_url);
        cache.entry(p.list_key.clone()).or_insert(fresh);
    }
    cache
        .entry(p.list_key.clone())
        .or_insert_with(|| cached_models(lists, saved, &p.list_key, &p.item.base_url))
        .as_slice()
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

const RAIL_W: u16 = 24;

struct PaneView<'a> {
    rail: &'a [PaneProvider],
    rows: &'a [RailRow],
    open: bool,
    rail_sel: usize,
    rail_top: usize,
    scoped: &'a Config,
    saved: &'a SavedConfig,
    efforts: &'a PaneEfforts,
    models: &'a [(String, String)],
    model_sel: usize,
    model_top: usize,
    focus: Focus,
    filter: &'a str,
    adoptable: bool,
    fetch_failed: bool,
    toggles: PickerToggles,
    config: &'a Config,
    confirm_remove: bool,
    notice: Option<&'a str>,
    logins: &'a super::logins::Logins,
    strip_lines: &'a [Line<'static>],
    strip_live: bool,
    usage_plugin: Option<&'a str>,
    pty: Option<&'a super::login_pty::PtyPane>,
    portal: Option<&'a PortalBox>,
    portal_in: bool,
    adding: bool,
    slot_sel: usize,
    slot_parts: &'a Parts,
    slot_effort: Option<&'a str>,
}

impl PaneView<'_> {
    fn provider(&self) -> Option<&PaneProvider> {
        row_provider(self.rail, self.rows, self.rail_sel)
    }

    fn highlighted(&self) -> Option<&(String, String)> {
        self.models
            .get(clamp_sel(self.model_sel, self.models.len()))
    }

    fn shown(&self, id: &str) -> Option<&'static str> {
        self.provider()
            .and_then(|p| self.efforts.shown(self.scoped, self.saved, p, id))
    }
}

enum PaneSection<'a> {
    None,
    Portal,
    Logins(&'a super::logins::Strip),
}

fn pane_section<'a>(
    provider: Option<&PaneProvider>,
    strip: Option<&'a super::logins::Strip>,
    boxed: bool,
    portal_in: bool,
) -> PaneSection<'a> {
    if boxed {
        return PaneSection::None;
    }
    if let Some(st) = strip {
        return PaneSection::Logins(st);
    }
    match provider {
        Some(p) if portal_in && p.item.id == catalog::GRAY_PORTAL_ID => PaneSection::Portal,
        _ => PaneSection::None,
    }
}

pub(super) fn fast_wire(
    scope: &str,
    model: &str,
    effort: Option<&str>,
    models: &[(String, String)],
    parts: &Parts,
) -> Option<String> {
    match super::variants::row_shape(scope, model) {
        Some(shape) if shape.is_unconstrained() => {
            let parts = selection_parts(&shape, parts);
            let own = shape.own_model(&parts)?;
            fast_wire(scope, own, effort, models, &Parts::new())
        }
        Some(shape) if !shape.variants.is_empty() => {
            let parts = selection_parts(&shape, parts);
            super::variants::has_variant(&shape.variants, true, &parts)
                .then(|| super::variants::resolve_variant(&shape.variants, effort, true, &parts))
                .flatten()
                .map(|v| v.id.clone())
        }
        _ => compose_fast_model(model, effort, models),
    }
}

pub(super) fn has_fast(
    scope: &str,
    model: &str,
    levels: &[&str],
    models: &[(String, String)],
) -> bool {
    std::iter::once(None)
        .chain(levels.iter().copied().map(Some))
        .any(|effort| fast_wire(scope, model, effort, models, &Parts::new()).is_some())
}

fn active_fast_wire(config: &Config) -> Option<String> {
    let scope = super::variants::models_scope(config);
    let rows = super::model_modal::canonical_model_rows(config);
    fast_wire(
        &scope,
        config.model.as_deref()?,
        config.thinking_effort.as_deref(),
        &rows,
        &config.model_parts,
    )
}

pub(crate) fn runs_fast(config: &Config) -> bool {
    config.fast_mode == Some(true) && active_fast_wire(config).is_some()
}

pub(crate) fn offers_fast(config: &Config) -> bool {
    active_fast_wire(config).is_some()
}

pub(crate) fn model_label<'a>(id: &'a str, name: &'a str) -> &'a str {
    if name.is_empty() { id } else { name }
}

fn draw(frame: &mut Frame, bg: &BackgroundSnapshot, v: &PaneView) {
    let area = frame.area();
    if area.width < 24 || area.height < 10 {
        render_dimmed_background(frame, bg);
        let msg = if area.width >= 48 {
            " terminal too small for /models (need 24x10) "
        } else {
            " need 24x10 "
        };
        let w = (msg.chars().count() as u16).min(area.width);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height / 2;
        frame.render_widget(Clear, Rect::new(x, y, w, 1));
        frame.render_widget(
            Paragraph::new(Span::styled(
                fit_chars(msg, w as usize),
                Style::default().fg(crate::theme::theme().text_bright),
            )),
            Rect::new(x, y, w, 1),
        );
        return;
    }
    render_dimmed_background(frame, bg);
    let t = crate::theme::theme();
    let fg = |c: Color| Style::default().fg(c);
    let bold = |c: Color| fg(c).add_modifier(Modifier::BOLD);
    let fill = |c: Color| Style::default().bg(c);
    let g = geo(area);
    let (outer, inner, rail_w, detail_y) = (g.outer, g.inner, g.rail_w, g.detail_y);
    frame.render_widget(Clear, outer);
    frame.render_widget(Paragraph::new("").style(fill(t.raised_bg)), outer);
    let list_h = g.pane.height as usize;
    let list_y = g.pane.y;
    let pane_x = g.pane.x;
    let pane_w = g.pane.width;
    let row = |x: u16, y: u16, w: u16| Rect::new(x, y, w, 1);
    let provider = v.provider();
    let highlighted = v.highlighted();
    let scope = provider.map_or("", |p| p.list_key.as_str());
    let comp_shape = highlighted
        .and_then(|(id, _)| super::variants::row_shape(scope, id).filter(|sh| sh.is_composite()));
    let slot_bar_h = comp_shape
        .as_ref()
        .map(|sh| sh.slots.len() + 1)
        .unwrap_or(0)
        .min(list_h / 2);
    let strip_h = strip_rows(list_h.saturating_sub(slot_bar_h), v.strip_lines.len());
    let model_y = list_y + strip_h as u16;
    let model_h = list_h.saturating_sub(strip_h + slot_bar_h);

    let filter = if v.filter.is_empty() {
        vec![Span::styled("type to filter ", fg(t.text_faint))]
    } else {
        vec![
            Span::styled("filter ", fg(t.text_faint)),
            Span::styled(
                v.filter.to_string(),
                fg(t.text_bright).add_modifier(Modifier::UNDERLINED),
            ),
            Span::raw(" "),
        ]
    };
    let mut head = vec![Span::raw(" ")];
    if let Some(p) = provider {
        head.push(Span::styled(
            p.item.name.clone(),
            bold(if v.adoptable {
                t.text_bright
            } else {
                t.text_dim
            }),
        ));
    } else if v.rows.get(v.rail_sel) == Some(&RailRow::Group) {
        head.push(Span::styled(NOT_CONNECTED.to_string(), bold(t.text_dim)));
    }
    if provider.is_some_and(|p| p.install.is_some()) {
        head.push(Span::styled(" · not installed", fg(t.accent)));
    } else if !v.adoptable && provider.is_some() {
        head.push(Span::styled(" · not connected", fg(t.text_faint)));
    } else if let Some((id, name)) = highlighted {
        head.push(Span::styled(
            format!(" · {}", model_label(id, name)),
            fg(t.text_body),
        ));
        if !is_composite(scope, id)
            && let Some(eff) = v.shown(id)
        {
            head.push(Span::styled(
                format!(" · {}", effort_word(eff)),
                fg(t.text_body),
            ));
        }
        if v.toggles.fast {
            head.push(Span::styled(" · Fast", fg(t.accent)));
        }
    }
    let filter_w: usize = filter.iter().map(Span::width).sum();
    let head_w: usize = head.iter().map(Span::width).sum();
    let inner_w = inner.width as usize;
    let show_filter = !v.filter.is_empty() || head_w + filter_w + 1 <= inner_w;
    let head_room = if show_filter {
        inner_w.saturating_sub(filter_w + 1)
    } else {
        inner_w
    };
    let head_line = if head_w > head_room {
        Line::from(fit_spans(head, head_room.max(1)))
    } else {
        Line::from(head)
    };
    frame.render_widget(
        Paragraph::new(head_line),
        row(inner.x, inner.y, inner.width),
    );
    if show_filter {
        frame.render_widget(
            Paragraph::new(Line::from(filter)).alignment(Alignment::Right),
            row(inner.x, inner.y, inner.width),
        );
    }

    let rail_scroll = v.rows.len() > list_h;
    let rail_room = (rail_w as usize).saturating_sub(usize::from(rail_scroll));
    for (r, kind) in v.rows.iter().enumerate().skip(v.rail_top).take(list_h) {
        let on = r == v.rail_sel;
        let lit = on && v.focus == Focus::Rail;
        let bar = match (lit, on) {
            (true, _) => fill(t.accent),
            (_, true) => fill(t.bezel_lo),
            _ => Style::default(),
        };
        let y = list_y + (r - v.rail_top) as u16;
        let RailRow::Provider(i) = *kind else {
            if *kind == RailRow::Spacer {
                continue;
            }
            let shown = v.rows[r + 1..]
                .iter()
                .take_while(|x| matches!(x, RailRow::Provider(_)))
                .count();
            let icon = if v.open || shown > 0 {
                " ▾ "
            } else {
                " ▸ "
            };
            let text = if lit {
                bold(t.on_selection)
            } else if on {
                bold(t.text_bright)
            } else {
                bold(t.text_body)
            };
            let total = group_count(v.rail).max(shown);
            let label = fit_chars(NOT_CONNECTED, rail_room.saturating_sub(3));
            let head_w = Span::raw(icon).width() + label.chars().count();
            let pos = enclosing_group(v.rows, v.rail_sel)
                .filter(|g| *g == r)
                .map(|g| v.rail_sel - g);
            let fits = |s: &str| head_w + s.chars().count() <= rail_room;
            let plain = format!(" {total}");
            let count = pos
                .map(|p| format!(" {p}/{total}"))
                .filter(|f| fits(f))
                .or_else(|| fits(&plain).then_some(plain))
                .unwrap_or_default();
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(icon, fg(if lit { t.on_selection } else { t.accent })),
                    Span::styled(label, text),
                    Span::styled(count, fg(if lit { t.on_selection } else { t.text_faint })),
                ]))
                .style(bar),
                row(inner.x, y, rail_w),
            );
            continue;
        };
        let p = &v.rail[i];
        let text = if lit {
            bold(t.on_selection)
        } else if on {
            bold(t.text_bright)
        } else {
            fg(if rail_available(p) {
                t.text_body
            } else {
                t.text_faint
            })
        };
        let in_group = enclosing_group(v.rows, r).is_some();
        let mark = Span::styled(
            if p.item.id == "custom" {
                " + "
            } else if p.install.is_some() {
                " ○ "
            } else if p.pending {
                " • "
            } else if rail_available(p) {
                " ✓ "
            } else {
                "   "
            },
            fg(if lit {
                t.on_selection
            } else if p.item.id == "custom" || p.pending {
                t.accent
            } else {
                t.success
            }),
        );
        let name_room = rail_room.saturating_sub(if in_group { 6 } else { 4 });
        let tag = p
            .installed
            .as_ref()
            .filter(|_| in_group)
            .and_then(|i| v.logins.rail_tag(i))
            .map(|tag| match tag {
                super::logins::Tag::Pct(pct) => {
                    (format!("{pct:.0}%"), super::logins::pct_color(pct))
                }
                super::logins::Tag::Loading(pct) => (
                    match pct {
                        Some(pct) => format!("{pct:.0}%…"),
                        None => "loading".to_string(),
                    },
                    t.text_faint,
                ),
                super::logins::Tag::Expired if name_room >= 13 + 1 + 6 => {
                    ("login expired".to_string(), super::logins::RED)
                }
                super::logins::Tag::Expired => ("expired".to_string(), super::logins::RED),
            });
        let tag_w = tag.as_ref().map_or(0, |(s, _)| s.chars().count() + 1);
        let name = if p.item.id == "custom" {
            "Custom endpoint".to_string()
        } else {
            fit_chars(&p.item.name, name_room.saturating_sub(tag_w))
        };
        let mut spans = vec![mark];
        if in_group {
            spans.push(Span::raw(" "));
        }
        let used = spans.iter().map(Span::width).sum::<usize>() + name.chars().count();
        spans.push(Span::styled(name, text));
        if let Some((s, color)) = tag {
            let pad = (rail_w as usize).saturating_sub(used + tag_w);
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(
                s,
                fg(if lit { t.on_selection } else { color }),
            ));
        }
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(bar),
            row(inner.x, y, rail_w),
        );
    }

    if rail_scroll {
        draw_scrollbar(
            frame,
            inner.x + rail_w - 1,
            list_y,
            list_h,
            v.rows.len(),
            v.rail_top,
            list_h,
            t.accent,
            t.bezel_lo,
        );
    }

    if let Some(pty) = v.pty {
        pty.draw(frame, g.pane);
    } else if let Some(pb) = v.portal {
        let w = pane_w as usize;
        let mut lines = vec![
            Line::from(Span::styled(
                fit_chars(" Opened gray.alignment.id/account in your browser.", w),
                fg(t.text_body),
            )),
            Line::from(Span::styled(
                fit_chars(
                    " Sign in, choose Generate CLI login code, paste it below.",
                    w,
                ),
                fg(t.text_dim),
            )),
            Line::from(Span::styled(
                fit_chars(&format!(" {PORTAL_URL}"), w),
                fg(t.text_faint),
            )),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" code  ", fg(t.text_dim)),
                Span::styled(
                    format!("{}▌", fit_chars(&pb.buf, w.saturating_sub(9))),
                    fg(t.text_bright),
                ),
            ]),
        ];
        if pb.busy {
            lines.push(Line::from(Span::styled(" signing in…", fg(t.text_faint))));
        } else if let Some(e) = &pb.error {
            lines.push(Line::from(Span::styled(
                fit_chars(&format!(" {e}"), w),
                fg(super::logins::RED),
            )));
        }
        frame.render_widget(Paragraph::new(lines), g.pane);
    } else if let Some(p) = provider {
        let shown = strip_h.saturating_sub(1);
        for (k, line) in v.strip_lines.iter().take(shown).enumerate() {
            frame.render_widget(
                Paragraph::new(line.clone()).style(line.style),
                row(pane_x, list_y + k as u16, pane_w),
            );
        }
        if strip_h > 0 {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "─".repeat(pane_w.saturating_sub(1) as usize),
                    fg(t.bezel_lo),
                )),
                row(pane_x, list_y + shown as u16, pane_w),
            );
        }
        if v.models.is_empty() {
            let on_group = v.rows.get(v.rail_sel) == Some(&RailRow::Group);
            let msg = if on_group && v.open {
                " ← to collapse"
            } else if on_group {
                " enter/→ to expand"
            } else {
                match (v.adoptable, v.filter.is_empty()) {
                    (false, _) if provider.is_some_and(|p| p.install.is_some()) => {
                        " enter to install"
                    }
                    (false, _) => " no models yet",
                    (true, true) if v.fetch_failed => " couldn't load models — enter to retry",
                    (true, true) => " fetching models…",
                    (true, false) => " no matches",
                }
            };
            frame.render_widget(
                Paragraph::new(Span::styled(msg, fg(t.text_faint))),
                row(pane_x, model_y, pane_w),
            );
        }
        let active = provider_is_active(p, v.config);
        let model_scroll = v.models.len() > model_h;
        for (m, (id, name)) in v.models.iter().enumerate().skip(v.model_top).take(model_h) {
            let sel = m == v.model_sel && v.focus == Focus::Models;
            let current = active && v.config.model.as_deref() == Some(id);
            let base = if sel {
                fill(t.accent)
            } else {
                Style::default()
            };
            let text = base.patch(if sel {
                bold(t.on_selection)
            } else if current {
                fg(t.text_bright)
            } else {
                fg(t.text_body)
            });
            let full_label = model_label(id, name);
            let avail = (pane_w as usize).saturating_sub(3 + usize::from(model_scroll));
            let min_name = full_label.chars().count().min(12).min(avail);
            let suffix = if is_composite(scope, id) {
                vec![Span::styled(
                    "▸ ",
                    fg(if sel { t.on_selection } else { t.text_dim }),
                )]
            } else {
                let meter = v
                    .efforts
                    .shown(v.scoped, v.saved, p, id)
                    .map(|eff| meter_spans(&row_levels(scope, id, false, &Parts::new()), eff, sel))
                    .unwrap_or_default();
                let meter_w: usize = meter.iter().map(Span::width).sum();
                if meter_w + min_name > avail {
                    Vec::new()
                } else {
                    meter
                }
            };
            let suffix_w: usize = suffix.iter().map(Span::width).sum();
            let name_w = avail.saturating_sub(suffix_w);
            let label = fit_chars(full_label, name_w);
            let mut spans = vec![Span::styled(
                if current { " ✓ " } else { "   " },
                fg(if sel { t.on_selection } else { t.success }),
            )];
            spans.extend(crate::repl::picker::underline_match(&label, v.filter, text));
            spans.push(Span::raw(
                " ".repeat(name_w.saturating_sub(label.chars().count())),
            ));
            spans.extend(suffix);
            frame.render_widget(
                Paragraph::new(Line::from(spans)).style(base),
                row(pane_x, model_y + (m - v.model_top) as u16, pane_w),
            );
        }
        if model_scroll {
            draw_scrollbar(
                frame,
                pane_x + pane_w - 1,
                model_y,
                model_h,
                v.models.len(),
                v.model_top,
                model_h,
                t.accent,
                t.bezel_lo,
            );
        }
        if let (Some((cid, _)), Some(shape)) = (highlighted, comp_shape.as_ref())
            && slot_bar_h > 1
        {
            let bar_y = model_y + model_h as u16;
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "─".repeat(pane_w.saturating_sub(1) as usize),
                    fg(t.bezel_lo),
                )),
                row(pane_x, bar_y, pane_w),
            );
            let levels = row_levels(scope, cid, v.toggles.fast, v.slot_parts);
            let cur_eff = levels
                .iter()
                .copied()
                .find(|&l| Some(l) == v.slot_effort)
                .or_else(|| levels.first().copied());
            let opt_w = shape
                .slots
                .iter()
                .flat_map(|s| &s.options)
                .map(|o| o.name.chars().count())
                .max()
                .unwrap_or(10)
                .clamp(10, 20);
            for (si, slot) in shape.slots.iter().enumerate().take(slot_bar_h - 1) {
                let active_row = v.focus == Focus::Slots && si == v.slot_sel;
                let picked_id = v.slot_parts.get(&slot.key).map(String::as_str);
                let opt_idx = picked_id
                    .and_then(|oid| slot.options.iter().position(|o| o.id == oid))
                    .unwrap_or(0);
                let opt_name = slot
                    .options
                    .get(opt_idx)
                    .map(|o| o.name.as_str())
                    .unwrap_or("—");
                let padded_opt = format!("{:<width$}", fit_chars(opt_name, opt_w), width = opt_w);
                let total_opts = slot.options.len().max(1);
                let mut spans = vec![
                    Span::styled(
                        if active_row { " ▸ " } else { "   " },
                        fg(if active_row { t.accent } else { t.text_dim }),
                    ),
                    Span::styled(
                        format!("{:<10}", fit_chars(&slot.label, 10)),
                        if active_row {
                            bold(t.text_bright)
                        } else {
                            fg(t.text_dim)
                        },
                    ),
                ];
                if active_row {
                    spans.push(Span::styled("◀ ", fg(t.accent)));
                    spans.push(Span::styled(padded_opt, bold(t.accent)));
                    spans.push(Span::styled(" ▶", fg(t.accent)));
                } else {
                    spans.push(Span::styled(format!("  {padded_opt}  "), fg(t.text_body)));
                }
                spans.push(Span::styled(
                    format!("  {} of {}", opt_idx + 1, total_opts),
                    fg(t.text_faint),
                ));
                if si == 0
                    && let Some(eff) = cur_eff
                    && levels.len() > 1
                {
                    let meter = meter_spans(&levels, eff, false);
                    let used: usize = spans.iter().map(Span::width).sum();
                    let meter_w: usize = meter.iter().map(Span::width).sum();
                    let pad = (pane_w as usize).saturating_sub(used + meter_w).max(2);
                    spans.push(Span::raw(" ".repeat(pad)));
                    spans.extend(meter);
                }
                frame.render_widget(
                    Paragraph::new(Line::from(spans)),
                    row(pane_x, bar_y + 1 + si as u16, pane_w),
                );
            }
        }
    }

    let dim = |s: String| Span::styled(s, fg(t.text_dim));
    let mut detail = vec![Span::raw(" ")];
    match highlighted {
        _ if v.confirm_remove => {
            if let Some(p) = provider {
                detail.extend([
                    dim("Remove ".into()),
                    Span::styled(p.item.name.clone(), bold(t.text_bright)),
                    dim("? its saved credential is deleted".into()),
                ]);
            }
        }
        _ if v.notice.is_some() => detail.extend(v.notice.map(|n| dim(n.to_string()))),
        _ if v.usage_plugin.is_some_and(|p| v.logins.refreshing(p)) => {
            detail.push(dim("refreshing usage…".into()))
        }
        _ if provider.is_some_and(|p| p.install.is_some()) => {
            detail.push(dim("not installed — enter to install".into()))
        }
        _ if v.rows.get(v.rail_sel) == Some(&RailRow::Group) => detail.push(dim(if v.open {
            "← to collapse".into()
        } else {
            "enter/→ to expand".into()
        })),
        _ if !v.adoptable => detail.push(dim("enter to sign in".into())),
        _ if v.fetch_failed => {
            if let Some(p) = provider {
                detail.push(Span::styled(
                    format!(
                        "couldn't load models from {} — check the URL or key",
                        p.item.base_url
                    ),
                    fg(crate::theme::theme().error),
                ));
            }
        }
        Some((id, _)) if is_composite(scope, id) => detail.push(dim(if v.focus == Focus::Slots {
            "←→ change slot · tab effort · enter select".into()
        } else {
            "enter edits slots · ←→ quick-cycle".into()
        })),
        Some((id, _)) => {
            let mut parts: Vec<Vec<Span>> = Vec::new();
            if let Some(c) = known_context(id) {
                parts.push(vec![
                    dim("Context ".into()),
                    Span::styled(super::context::format_context_length(c), fg(t.text_body)),
                ]);
            }
            if fast_wire(scope, id, v.shown(id), v.models, &Parts::new()).is_some() {
                parts.push(vec![
                    dim("Fast ".into()),
                    if v.toggles.fast {
                        Span::styled("on", fg(t.accent))
                    } else {
                        Span::styled("off", fg(t.text_body))
                    },
                ]);
            }
            if !v.toggles.show_reasoning {
                parts.push(vec![
                    dim("Reasoning ".into()),
                    Span::styled("hidden", fg(t.text_body)),
                ]);
            }
            if let Some(r) = super::context::get_model_rate(id) {
                let used: usize =
                    parts.iter().flatten().map(Span::width).sum::<usize>() + parts.len() * 3;
                let room = (inner.width as usize).saturating_sub(used + 2);
                parts.push(vec![dim(rate_text(&r, room))]);
            }
            for (i, part) in parts.into_iter().enumerate() {
                if i > 0 {
                    detail.push(Span::styled(" · ", fg(t.text_faint)));
                }
                detail.extend(part);
            }
        }
        None => {}
    }
    frame.render_widget(
        Paragraph::new(Line::from(detail)),
        row(inner.x, detail_y, inner.width),
    );

    let has_effort = highlighted.is_some_and(|(id, _)| v.shown(id).is_some());
    let has_fast = highlighted.is_some_and(|(id, _)| {
        v.toggles.fast || fast_wire(scope, id, v.shown(id), v.models, &Parts::new()).is_some()
    });
    let on_group = v.rows.get(v.rail_sel) == Some(&RailRow::Group);
    let enter = if on_group {
        if v.open { "collapse" } else { "expand" }
    } else {
        match (v.adoptable, v.focus) {
            (false, _) if provider.is_some_and(|p| p.install.is_some()) => "install",
            (false, _) => "sign in",
            _ if v.fetch_failed && v.models.is_empty() => "retry",
            (true, Focus::Rail) => "open",
            (true, Focus::Models | Focus::Logins | Focus::Slots) => "select",
        }
    };
    let has_strip = v.strip_live;
    let portal_row = provider.is_some_and(|p| p.item.id == catalog::GRAY_PORTAL_ID);
    let keys = if let Some(pty) = v.pty {
        let mut keys = if pty.exited() {
            vec![("enter", "return", true), ("F2", "details", true)]
        } else {
            vec![("esc", "cancel", true), ("F2", "details", true)]
        };
        if !pty.exited() && pty.link().is_some() {
            keys.insert(0, ("ctrl+o", "open link", true));
        }
        keys
    } else if v.portal.is_some() {
        vec![("enter", "sign in", true), ("esc", "cancel", true)]
    } else if v.adding {
        vec![("enter", "add login", true), ("esc", "cancel", true)]
    } else if v.confirm_remove {
        vec![("enter", "remove", true), ("esc", "cancel", true)]
    } else if v.focus == Focus::Slots {
        vec![
            ("↑↓", "slot", true),
            ("←→", "model", true),
            ("tab", "effort", true),
            ("enter", "select", true),
            ("esc", "back", true),
        ]
    } else if v.focus == Focus::Logins {
        let mut keys = vec![
            ("↑↓", "move", true),
            ("tab", "models", true),
            ("a", "add", true),
            ("p", "pin", true),
            ("c", "unpin", true),
            ("d", "remove", true),
            ("s", "strategy", true),
        ];
        if v.usage_plugin.is_some() {
            keys.push(("r", "refresh", true));
        }
        keys.push(("esc", "back", true));
        keys
    } else {
        let mut keys = vec![
            ("↑↓", "move", true),
            ("⇧↑↓", "provider", true),
            ("←→", "effort", has_effort),
        ];
        if has_strip {
            keys.push(("tab", "logins", true));
        }
        keys.push(("^f", "fast", has_fast));
        keys.push(("^r", "reasoning", true));
        keys.push(("enter", enter, true));
        if portal_row && v.portal_in {
            keys.push(("L", "log out", true));
        }
        if provider.is_some_and(|p| p.removable) {
            keys.push(("del", "remove", true));
        }
        keys.push(("esc", "close", true));
        keys
    };
    let footer = crate::repl::picker::key_hints(
        keys,
        &["←→", "^f", "del", "tab", "r", "c", "^r", "⇧↑↓", "↑↓"],
        inner.width as usize,
    );
    frame.render_widget(
        Paragraph::new(footer),
        row(inner.x, inner.y + inner.height - 1, inner.width),
    );
}

fn roomy(inner_h: u16) -> bool {
    inner_h >= 12
}

fn list_rows(inner_h: u16) -> usize {
    inner_h.saturating_sub(if roomy(inner_h) { 6 } else { 5 }) as usize
}

fn list_height(term_h: u16) -> usize {
    list_rows(modal_h(term_h).saturating_sub(2))
}

fn clamp_sel(sel: usize, len: usize) -> usize {
    sel.min(len.saturating_sub(1))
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
