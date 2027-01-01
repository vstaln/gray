use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::Button;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState, Position, TextareaState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::agents::aside::{Aside, Errand};
use crate::agents::follow::{self, Relay};
use crate::agents::grid::{Cell as GridCell, Grid, Lane as GridLane, Parked, SLOTS, Way};
use crate::agents::jobs::Jobs;
use crate::agents::subagents::Subagent;
use crate::agents::watch::Follow;
use crate::art::icons::{self, GIcon};
use crate::art::ripple::Ripple;
use crate::chat::find::Find;
use crate::chat::flash;
use crate::chat::live::{self, Sight};
use crate::chat::model::{self, Fold, Item, Kind, Level, Row, Shrunk, Turn, clock, day, text_of};
use crate::chat::paste::PasteInline;
use crate::chat::recall::{self, Recall};
use crate::chat::slash::{self, Route};
use crate::chat::snooze;
use crate::chat::undo::Undo;
use crate::code::changes::{self, Note, Review};
use crate::code::git;
use crate::code::setup;
use crate::code::worktree;
use crate::config::actions::{self, Job};
use crate::config::basics;
use crate::config::prefs::{self, COMMANDS, Prefs, Shortcut, ZOOM};
use crate::extend::leaves::Leaf;
use crate::extend::named;
use crate::extend::pages::{self, Pages};
use crate::extend::plugins::{self, Field, Owner, Plugin};
use crate::extend::views::{self, Place};
use crate::look::studio::{Do, Question, Studio};
use crate::look::theme::{self, Skin, px};
use crate::models::accounts::{Account, Accounts};
use crate::models::connect::OFFERS;
use crate::models::fallbacks::{Fallback, Fallbacks};
use crate::models::names;
use crate::models::spend::Spend;
use crate::models::usage::{Usage, tokens};
use crate::panes::browser::{self, Browser};
use crate::panes::content::Seek;
use crate::panes::stage;
use crate::panes::terminal::Drawer;
use crate::system::awake;
use crate::system::engine::{Engine, EngineMsg, query, query_with_plugins};
use crate::system::machines::{self, Machines};
use crate::system::parcel;
use crate::system::remote::{self, Cure};
use crate::system::update;
use crate::view::Carried;

#[path = "app/actions.rs"]
mod app_actions;
mod asks;
mod engine;
mod keys;
mod picker;
mod sending;
mod sessions;
mod settings;
mod updates;

pub(crate) use app_actions::Act;
pub(crate) use keys::bind_keys;

actions!(gray, [Dismiss, Complete]);

const ASK: &str = "Ask Gray";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = gray, no_json)]
pub struct Run(pub SharedString);

pub const RECENT: &str = "*recent";
pub const MIXED: &str = "*mixed:";

fn said(statuses: &Value) -> Vec<(String, String)> {
    let texts = statuses.as_object().into_iter().flatten();
    texts
        .filter_map(|(k, t)| Some((k.clone(), t.as_str()?.to_string())))
        .collect()
}

fn lane_name(provider: &Value) -> String {
    let name = text_of(provider, "name");
    let name = name.strip_suffix(" subscription").unwrap_or(&name);
    name.split_once(" (")
        .map_or(name, |(head, _)| head)
        .trim()
        .into()
}

#[derive(Clone, PartialEq)]
pub(crate) struct Lane {
    provider: String,
    model: String,
    parts: Vec<Value>,
    effort: String,
    fast: bool,
}

impl Lane {
    fn of(conv: &Conv) -> Self {
        let parts = conv.composite["slots"].as_array();
        Self {
            provider: conv.provider.clone(),
            model: conv.model.clone(),
            parts: parts.cloned().unwrap_or_default(),
            effort: conv.effort.clone(),
            fast: conv.fast,
        }
    }

    fn level(&self) -> String {
        let speed = self.fast.then(|| "Fast".to_string());
        let effort = Some(effort_name(&self.effort)).filter(|e| !e.is_empty());
        effort
            .into_iter()
            .chain(speed)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn same(&self, other: &Self) -> bool {
        let picked =
            |lane: &Self| -> Vec<Value> { lane.parts.iter().map(|p| p["value"].clone()).collect() };
        let known = !self.parts.is_empty() && !other.parts.is_empty();
        self.model == other.model
            && (self.provider == other.provider || self.provider.is_empty())
            && (!known || picked(self) == picked(other))
            && (self.effort == other.effort || self.effort.is_empty() || other.effort.is_empty())
            && self.fast == other.fast
    }
}

const LIVE_ENGINES: usize = 4;
const TYPING: Duration = Duration::from_secs(3);
const SETTLE: Duration = Duration::from_millis(700);
const EDITING: [&str; 6] = [
    "secondary-a",
    "secondary-c",
    "secondary-v",
    "secondary-x",
    "secondary-z",
    "secondary-shift-z",
];
const NEWEST: usize = 200;
const REWRITES: [&str; 3] = ["undo", "redo", "retry"];
pub const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

pub const COLORS: [&str; 5] = ["accent", "background", "text", "side", "code"];
pub const SIDEBAR: f32 = 268.;
pub const PANE: f32 = 560.;
pub const NARROW: f32 = 760.;
pub const TIGHT: f32 = 1100.;

pub fn sidebar_width(width: f32) -> f32 {
    width.clamp(200., 440.)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

pub enum Side {
    Label(String),
    Session(usize),
}

pub struct Session {
    pub id: String,
    pub cwd: PathBuf,
    pub title: String,
    pub model: String,
    pub at: u64,
    pub cut: bool,
}

pub fn cut_off(session: &Value) -> bool {
    let end = session["last_end"].as_str();
    end.is_some_and(|end| end != "done") && session["dismissed_at"] != session["last_message_at"]
}

pub struct Prompt {
    pub text: String,
    pub files: Vec<PathBuf>,
    pub sent: bool,
    pub later: bool,
    pub command: bool,
    pub relay: Option<Relay>,
    req: Option<u64>,
    back: Option<Back>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Back {
    Edit,
    Drop,
    Later,
}

impl Prompt {
    pub fn new(text: String, files: Vec<PathBuf>) -> Self {
        Self {
            text,
            files,
            sent: false,
            later: false,
            command: false,
            relay: None,
            req: None,
            back: None,
        }
    }

    fn command(line: &str) -> Self {
        Self {
            command: true,
            ..Self::new(format!("/{line}"), Vec::new())
        }
    }

    pub fn passing(&self) -> bool {
        !matches!(self.relay, None | Some(Relay::Waiting(_)))
    }

    pub fn steers(&self) -> bool {
        !self.text.starts_with('/')
    }
}

pub struct Ask {
    pub id: Value,
    pub questions: Vec<Value>,
    pub at: usize,
    pub picked: BTreeSet<String>,
    pub cursor: usize,
    pub scope: Vec<Vec<usize>>,
    answers: Map<String, Value>,
    pub reply: Entity<InputState>,
    pub focus: FocusHandle,
    disturbed: Instant,
    _sub: Subscription,
}

pub struct Talk {
    pub key: usize,
    pub composer: Entity<TextareaState>,
    pub rows: Vec<Row>,
    pub list: ListState,
    pub slack: Pixels,
    pub below: bool,
    pub place: Option<ListOffset>,
    pub drawn: bool,
    pub seen: usize,
    pub offered: Option<String>,
}

impl Talk {
    /// How far the end of the chat lies below the bottom of its view.
    fn behind(&self) -> Option<Pixels> {
        let last = self.list.bounds_for_item(self.rows.len().checked_sub(1)?)?;
        Some(last.bottom() - self.slack - self.list.viewport_bounds().bottom())
    }
}

#[derive(Default)]
pub struct Inbox {
    pub waiting: Vec<usize>,
    pub finished: Vec<String>,
    pub working: Vec<usize>,
}

impl Inbox {
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty() && self.finished.is_empty() && self.working.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Resend {
    Message,
    Retry,
}

fn retries(line: &str) -> bool {
    line.trim()
        .strip_prefix('/')
        .is_some_and(|line| line.split_whitespace().next() == Some("retry"))
}

#[derive(Default)]
pub struct Conv {
    pub key: usize,
    pub session: Option<String>,
    pub cwd: PathBuf,
    pub turns: Vec<Turn>,
    pub queued: Vec<Prompt>,
    pub btw: Option<String>,
    pub tray: ScrollHandle,
    pub drawer: Option<Drawer>,
    engine: Option<Engine>,
    generation: usize,
    pub ready: bool,
    pub outbox: Vec<(&'static str, Value)>,
    pub pending: HashMap<u64, &'static str>,
    rewriting: bool,
    pub spoke: bool,
    pub jobs: Jobs,
    pub stale: bool,
    pub late: Option<&'static str>,
    pub pending_context: Option<String>,
    pub running: bool,
    pub worked: bool,
    halting: bool,
    pub jumping: bool,
    pub ghost: Option<String>,
    fresh: bool,
    emptied: bool,
    twin: usize,
    pub loading: bool,
    pub model: String,
    pub provider: String,
    lane: Option<Lane>,
    limits: String,
    pub account: Value,
    pub effort: String,
    pub fast: bool,
    pub composite: Value,
    pub usage: Usage,
    pub pending_pick: Option<String>,
    pending_pick_id: Option<u64>,
    pub warned: Option<Resend>,
    pub compacting: Option<u64>,
    pub statuses: Vec<(String, String)>,
    pub wake: Option<String>,
    pub ask: Option<Ask>,
    pub files: Vec<PathBuf>,
    pub notes: Vec<Note>,
    pub tree: Option<String>,
    pub trouble: Option<String>,
    pub aside: Option<Aside>,
    used: usize,
    pub sight: Option<Sight>,
    reading: usize,
    misread: bool,
    rest: Option<Instant>,
    pub apart_until: Option<Instant>,
    pub away: Option<String>,
    pub isolate: bool,
    pub creating: bool,
    pub setup: Option<setup::Running>,
    pub bookmarks: BTreeSet<u64>,
    pub follow: Follow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kinds {
    Everything,
    Models,
    Accounts,
    Fallbacks,
    Efforts,
    Part(usize),
    Folders,
    Machines,
    Runs,
    Password,
    Roam,
    Connect,
    Branches,
    Slash,
    Files,
    TextFonts,
    CodeFonts,
    Themes,
    Bindable,
    Placeable,
    Looks,
    Split,
    Subagents,
    Undo,
    History,
    Stash,
    Extra,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    General,
    Layout,
    Appearance,
    Shortcuts,
    Accounts,
    Spend,
    Plugins,
}

impl Tab {
    pub fn area(self) -> Option<&'static str> {
        match self {
            Self::General => Some("settings:general"),
            Self::Layout => Some("settings:layout"),
            Self::Appearance => Some("settings:appearance"),
            Self::Accounts => Some("settings:accounts"),
            Self::Shortcuts | Self::Spend | Self::Plugins => None,
        }
    }
}

impl Kinds {
    pub fn inline(self) -> bool {
        matches!(self, Self::Slash | Self::Files)
    }
}

#[derive(Clone)]
pub struct Choice {
    pub icon: GIcon,
    pub title: String,
    pub detail: String,
    pub group: &'static str,
    pub act: Act,
}

pub struct Picker {
    pub retry_turn: Option<(usize, u64)>,
    pub kind: Kinds,
    pub slash_cmd: Option<String>,
    all: Vec<Choice>,
    pub shown: Vec<Choice>,
    pub at: usize,
    pub scroll: ScrollHandle,
    pub seek: Option<Seek>,
    pub lane: String,
    pub level: usize,
}

pub const ROWS_SHOWN: usize = 200;

impl Picker {
    fn selected(&self) -> usize {
        self.at.min(self.shown.len().saturating_sub(1))
    }

    pub fn first_row(&self) -> usize {
        self.selected().saturating_sub(ROWS_SHOWN - 1)
    }

    fn row(&self) -> usize {
        self.selected() - self.first_row()
    }

    /// Whether an empty slash menu shows a few commands instead of all.
    pub fn brief(&self) -> bool {
        self.kind == Kinds::Slash && self.slash_cmd.is_none() && self.lane != picker::ALL
    }

    fn opening(&self) -> Vec<Choice> {
        let chats = self.all.iter().filter(|c| c.group == "Chats").count();
        let hidden = 8..chats.max(8);
        let cap = if self.kind == Kinds::Slash { 500 } else { 200 };
        let all = self.all.iter().enumerate();
        all.filter(|(i, c)| !hidden.contains(i) && c.group != "Pages")
            .take(cap)
            .map(|(_, c)| c.clone())
            .collect()
    }
}

pub struct Toggled {
    pub key: usize,
    pub row: Row,
    pub open: bool,
    pub shown: Vec<Row>,
    pub at: Instant,
}

pub struct Gray {
    pub toggled: Option<Toggled>,
    pub switched: [Option<Instant>; SLOTS],
    pub flipped: [Cell<(bool, Option<Instant>)>; SLOTS],
    pub intro: settings::Intro,
    pub departed: Option<(usize, Option<Instant>)>,
    pub names: RefCell<HashMap<(String, String), String>>,
    seen_models: RefCell<HashMap<String, Value>>,
    pub convs: Vec<Conv>,
    pub pointed: Option<(usize, usize)>,
    pub talks: [Talk; SLOTS],
    pub grid: Grid,
    pub parked: Vec<Parked>,
    pub staying: bool,
    pub split: Option<(usize, Way)>,
    pub at: usize,
    pub home: bool,
    pub boxed: bool,
    resume: Option<Option<String>>,
    pub(crate) drafts: Map<String, Value>,
    places: HashMap<String, (Row, Pixels)>,
    pub unread: BTreeSet<String>,
    pub live: HashMap<String, bool>,
    keeping: Option<Task<()>>,
    keys: usize,
    pub sessions: Vec<Session>,
    pub tabs: Vec<usize>,
    pub leaves: Vec<(usize, Leaf)>,
    pub settled: Tab,
    pub sought: String,
    pub fronted: usize,
    pub tab_scroll: ScrollHandle,
    pub apart: bool,
    pub swap: bool,
    pub main: Option<String>,
    making: Option<usize>,
    pub archived: BTreeSet<String>,
    pub sidebar_view: sessions::SidebarView,
    pub snoozed: snooze::Naps,
    pub detail: Option<usize>,
    pub limits: Option<usize>,
    pub lens: Option<crate::panes::lens::Lens>,
    pub easel: Option<crate::panes::lens::Easel>,
    pub float: crate::panes::float::Float,
    pub awake: awake::Hold,
    pub asked: Option<named::Asked>,
    pub carrying: bool,
    pub branch: Option<String>,
    listing: bool,
    list_again: bool,
    older: Option<Vec<Value>>,
    pub machines: Machines,
    pub catalog: Value,
    pub cataloguing: bool,
    pub near: bool,
    catalog_load: Option<Task<()>>,
    pub accounts: Accounts,
    pub ripple: Option<Ripple>,
    pub spend: Spend,
    pub sign_in: crate::models::connect::SignIn,
    pub wanted_lane: Option<String>,
    pub fallbacks: Fallbacks,
    pub picking: picker::Picking,
    pub updates: updates::Updates,
    typed: Instant,
    pub search: Entity<InputState>,
    pub look_name: Entity<InputState>,
    pub fields: HashMap<(String, String), Entity<InputState>>,
    field_subs: Vec<Subscription>,
    pub home_focus: FocusHandle,
    pub dial_focus: FocusHandle,
    pub undo: Option<Undo>,
    pub recall: Option<Recall>,
    pub find: Option<Find>,
    pub pane_view: app_actions::PaneView,
    minute: u64,
    pub stopping: HashMap<String, Option<String>>,
    pub stop_asked: Option<Instant>,
    pub painted: (f32, f32, bool),
    pub veiled: (bool, bool, bool),
    pub root_focus: FocusHandle,
    recent: Vec<(String, String)>,
    pub(crate) usual: HashMap<Option<String>, Value>,
    pub prefs: Prefs,
    pub skins: Vec<Skin>,
    pub studio: Option<(Entity<Studio>, Subscription)>,
    pub asking: Option<Question>,
    pub swatches: Vec<(&'static str, Entity<ColorPickerState>)>,
    coloring: Option<Task<()>>,
    pub plugin_page: settings::PluginPage,
    pub settings: Option<Tab>,
    left: Option<Instant>,
    pub shelf: bool,
    pub key_finder: Entity<InputState>,
    pub settings_focus: FocusHandle,
    pub recording: Option<String>,
    pub widget: Option<String>,
    pub pages: Pages,
    pub subagents: Vec<Subagent>,
    pub job: Option<Job>,
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    titles: HashMap<String, String>,
    pub trying: Option<(String, bool)>,
    torn: Vec<String>,
    told: Vec<String>,
    base_keys: Vec<KeyBinding>,
    pub(crate) closed: Vec<String>,
    pub last_find: String,
    broken: Vec<String>,
    pub files_view: crate::code::files::FilesView,
    pub zen: bool,
    pub markdown_source: bool,
    pub previews: HashMap<String, (Option<crate::chat::live::Stamp>, crate::chat::live::Preview)>,
    pub tall: f32,
    pub watch: crate::agents::watch::Watch,
    trail: Vec<String>,
    place: usize,
    pub side: Vec<Side>,
    pub side_list: ListState,
    _subs: Vec<Subscription>,
}

pub const NO_MODEL: &str = "No model is connected. Open the model menu to connect one.";

fn restarted() -> PathBuf {
    crate::data_dir().join("restarted")
}

fn unsent() -> PathBuf {
    crate::data_dir().join("unsent.json")
}

pub fn plainly(error: String) -> String {
    let lower = error.to_lowercase();
    let refused = ["401", "403", "cf-ray", "unauthorized"];
    match refused.iter().any(|w| lower.contains(w)) {
        true => "The sign-in was not accepted. Check the key or sign in again.".into(),
        false => error,
    }
}

pub fn complain(message: String, window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        window.push_notification(
            Notification::new()
                .message(message)
                .with_type(NotificationType::Error),
            cx,
        );
    });
}

pub fn home() -> PathBuf {
    crate::user_home().unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "." } else { "/" }))
}

pub fn folder_name(path: &Path) -> String {
    let path = &worktree::project_of(path);
    if let Some(name) = machines::named(path) {
        return name;
    }
    if *path == home() {
        return "Home".into();
    }
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

pub fn effort_name(level: &str) -> String {
    if level == "xhigh" {
        return "XHigh".into();
    }
    model::capital(level)
}

fn sentence(about: &str) -> String {
    model::capital(about.split(" (").next().unwrap_or(about))
}

pub fn reading_dir(cwd: &Path) -> PathBuf {
    if cwd.is_dir() || remote::far(cwd) {
        cwd.to_path_buf()
    } else {
        home()
    }
}

fn typed_folder(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some("") => home(),
        Some(rest) => home().join(rest.strip_prefix('/')?),
        None => PathBuf::from(text),
    };
    (path.is_absolute() && path.is_dir()).then(|| path.components().collect())
}

const LOOSE: usize = 400_000;

pub fn loose(query: &str, choice: &Choice) -> bool {
    score(query, &format!("{} {}", choice.title, choice.detail)).is_none_or(|s| s >= LOOSE)
}

fn score(query: &str, text: &str) -> Option<usize> {
    let text = text.to_lowercase();
    let mut total = 0;
    for word in query.to_lowercase().split_whitespace() {
        total += match text.find(word) {
            Some(at) => {
                let boundary = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric();
                let last = text.rfind('/').is_some_and(|slash| at > slash);
                at.min(60) + if boundary { 0 } else { 80 } + if last { 0 } else { 20 }
            }
            None => {
                let mut rest = text.chars();
                if !word.chars().all(|c| rest.any(|t| t == c)) {
                    return None;
                }
                400
            }
        };
    }
    Some(total * 1000 + text.len().min(999))
}

fn main_path() -> PathBuf {
    prefs::gray_home().join("main-chat.json")
}

fn main_chat() -> Option<String> {
    let said: Value = serde_json::from_slice(&std::fs::read(main_path()).ok()?).ok()?;
    said["session"].as_str().map(str::to_string)
}

fn keep_main_chat(id: &str) -> Result<(), String> {
    let mut said = serde_json::Map::new();
    said.insert("session".into(), id.into());
    crate::config::prefs::write_object(&main_path(), &said)
}

fn kept(id: &str) -> bool {
    let file = prefs::gray_home()
        .join("sessions")
        .join(format!("{id}.jsonl"));
    file.exists()
}

impl Gray {
    pub fn new(folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved: Value = std::fs::read(crate::data_dir().join("window.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let recent = saved["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m[0].as_str()?.into(), m[1].as_str()?.into())))
            .collect();
        let (me, main) = (cx.weak_entity(), window.window_handle());
        cx.on_system_notification_response(move |answer, cx| {
            let _ = main.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = me.update(cx, |this, cx| match answer.tag.parse() {
                    Ok(key) if this.known(key).is_some() => this.show(0, key, window, cx),
                    Ok(_) => {}
                    Err(_) => this.show_page(answer.tag.to_string(), window, cx),
                });
            });
        });
        let base_keys: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
        App::on_action(cx, |run: &Run, cx| {
            if run.0 == "quit" {
                cx.quit();
            }
        });
        let launched = std::env::current_dir()
            .ok()
            .filter(|d| *d != home() && d.parent().is_some());
        let given = folder.filter(|f| f.is_dir()).or(launched);
        let told = given.is_some();
        let cwd = given
            .or_else(|| saved["folder"].as_str().map(PathBuf::from))
            .filter(|f| f.is_dir() || remote::far(f))
            .unwrap_or_else(home);
        let talks = [(); SLOTS].map(|_| {
            let list = ListState::new(0, ListAlignment::Top, px(600.));
            list.set_follow_mode(FollowMode::Tail);
            Talk {
                key: 0,
                slack: px(0.),
                below: true,
                place: None,
                drawn: false,
                seen: 0,
                composer: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 12)
                        .submit_on_enter(true)
                        .placeholder(ASK)
                }),
                offered: None,
                rows: Vec::new(),
                list,
            }
        });
        let search = cx.new(|cx| InputState::new(window, cx));
        let finder = cx.new(|cx| InputState::new(window, cx).placeholder("Search plugins"));
        let key_finder = cx.new(|cx| InputState::new(window, cx).placeholder("Search shortcuts"));
        let look_name = cx.new(|cx| InputState::new(window, cx).placeholder("Name this look"));
        let swatches: Vec<_> = COLORS
            .into_iter()
            .map(|name| (name, cx.new(|cx| ColorPickerState::new(window, cx))))
            .collect();
        let mut subs = vec![
            cx.observe(&finder, |_, _, cx| cx.notify()),
            cx.observe(&key_finder, |_, _, cx| cx.notify()),
            cx.on_app_quit(|this, cx| {
                if let Some(browser) = &this.pane_view.browser {
                    browser.update(cx, |browser, _| browser.stop());
                }
                let _ = this.keep_now();
                this.awake.stop();
                for running in this.convs.iter().filter_map(|c| c.setup.as_ref()) {
                    running.kill();
                }
                let _ = std::fs::remove_dir_all(git::scratch());
                async {}
            }),
            cx.subscribe_in(
                &look_name,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.act(Act::SaveLook, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &search,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => {
                        this.accept(window, cx);
                    }
                    InputEvent::Change => this.filter(cx),
                    _ => {}
                },
            ),
            cx.on_focus_lost(window, |this, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.root_focus.focus(window, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.left = Some(Instant::now());
                } else {
                    if let Some(left) = this.left.take() {
                        this.came_back(left.elapsed().as_secs());
                    }
                    this.refresh_sessions(cx);
                    this.refresh_changes(cx);
                    for key in this.talks.each_ref().map(|t| t.key) {
                        this.reread(key, cx);
                    }
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.paint(window, cx);
                this.snapshot(cx);
            }),
            {
                let me = cx.weak_entity();
                cx.intercept_keystrokes(move |ev, window, cx| {
                    let taken = me.update(cx, |this, cx| {
                        this.typed = Instant::now();
                        this.record(&ev.keystroke, window, cx)
                    });
                    if taken.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                })
            },
        ];
        subs.extend(talks.iter().enumerate().map(|(side, talk)| {
            cx.subscribe_in(
                &talk.composer,
                window,
                move |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter {
                        shift: false,
                        secondary,
                    } => {
                        this.at = side;
                        let lines = this.prefs.enter_breaks();
                        if lines && !secondary {
                            if !this.chose(window, cx) {
                                let composer = this.talks[side].composer.clone();
                                composer.update(cx, |c, cx| c.replace("\n", window, cx));
                            }
                            return;
                        }
                        let before = this.conv().queued.len();
                        this.submit(window, cx);
                        if *secondary && !lines && this.conv().queued.len() > before {
                            this.send_now(side, before, window, cx);
                        }
                    }
                    InputEvent::Change => {
                        this.at = side;
                        this.typed(window, cx)
                    }
                    InputEvent::Focus if this.at != side => {
                        this.at = side;
                        cx.notify();
                    }
                    _ => {}
                },
            )
        }));
        subs.extend(swatches.iter().map(|(name, state)| {
            let name = *name;
            cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let mut colors = this.colors(cx);
                let color = format!("#{:06x}", theme::rgb_of(*color));
                colors.insert(name.into(), json!(color));
                this.recolor(colors, window, cx);
            })
        }));
        let kept = prefs::read_object(&unsent()).unwrap_or_default();
        let emptied = &kept.get("emptied").cloned().unwrap_or_default();
        let mut drafts = Map::new();
        for (slot, text) in kept
            .get("drafts")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let Some(text) = text.as_str().filter(|t| !t.is_empty()) else {
                continue;
            };
            let gone = emptied[slot.as_str()].as_str();
            let slot = match slot.strip_prefix("new2:").or(gone) {
                Some(cwd) => format!("new:{cwd}"),
                None => slot.clone(),
            };
            let joined = match drafts.get(&slot).and_then(Value::as_str) {
                Some(other) => format!("{other}\n\n{text}"),
                None => text.to_string(),
            };
            drafts.insert(slot, json!(joined));
        }
        let unread = strings(kept.get("unread").unwrap_or(&Value::Null));
        let intro = plugins::owned(Owner::Intro) && crate::config::basics::on("intro", true);
        let mut this = Self {
            convs: Vec::new(),
            talks,
            grid: Grid::of(0),
            parked: Vec::new(),
            staying: false,
            split: None,
            pointed: None,
            at: 0,
            home: false,
            intro: settings::Intro {
                play_intro: intro,
                intro_started: intro.then(Instant::now),
                intro_done: !intro,
            },
            departed: None,
            toggled: None,
            switched: Default::default(),
            flipped: Default::default(),
            names: RefCell::default(),
            seen_models: RefCell::default(),
            boxed: true,
            minute: 0,
            stopping: HashMap::new(),
            stop_asked: None,
            pane_view: app_actions::PaneView {
                pane: None,
                pane_width: saved["pane"].as_f64().map_or(PANE, |w| w.max(300.) as f32),
                drawer: false,
                drawer_height: saved["terminal"].as_f64().unwrap_or(260.) as f32,
                jobs_side: 0,
                browser: None,
                _browser_heard: None,
                inspector: None,
            },
            resume: None,
            drafts,
            places: HashMap::new(),
            unread: unread.into_iter().collect(),
            live: HashMap::new(),
            keeping: None,
            keys: 0,
            sessions: Vec::new(),
            tabs: Vec::new(),
            leaves: Vec::new(),
            settled: Tab::General,
            sought: String::new(),
            fronted: 0,
            tab_scroll: ScrollHandle::new(),
            apart: false,
            swap: false,
            main: main_chat(),
            making: None,
            archived: strings(&saved["archived"]).into_iter().collect(),
            sidebar_view: sessions::SidebarView {
                sidebar: saved["sidebar"].as_bool().unwrap_or(true),
                sidebar_width: saved["width"]
                    .as_f64()
                    .map_or(SIDEBAR, |w| sidebar_width(w as f32)),
                show_archived: false,
                show_snoozed: false,
                pinned: strings(&saved["pinned"]),
                renaming: None,
                menu: None,
                opened: None,
            },
            snoozed: snooze::read(&saved["snoozed"]),
            detail: None,
            limits: None,
            awake: awake::Hold::default(),
            lens: None,
            easel: None,
            float: Default::default(),
            asked: None,
            carrying: false,
            branch: None,
            listing: false,
            older: None,
            list_again: false,
            machines: Machines::load(),
            catalog: Value::Null,
            cataloguing: false,
            near: false,
            catalog_load: None,
            accounts: Accounts::default(),
            ripple: None,
            spend: Spend::default(),
            sign_in: crate::models::connect::SignIn {
                signing: None,
                sign_ins: Vec::new(),
                joining: None,
                unconfigured: false,
                starting: false,
                first_send: false,
                start_more: false,
            },
            wanted_lane: None,
            fallbacks: Fallbacks::default(),
            picking: picker::Picking {
                picker: None,
                command_picker: None,
                command_panel: None,
                commands: Vec::new(),
                command_args: HashMap::new(),
                command_stamps: prefs::command_stamps(),
                dismissed: String::new(),
                plugged: HashSet::new(),
                used: strings(&saved["commands"]),
            },
            updates: updates::Updates {
                programs: update::programs(),
                rebuilt: update::Stamps::default(),
                gui_update_pending: false,
                update_checked: Instant::now(),
            },
            typed: Instant::now(),
            left: None,
            search,
            look_name,
            fields: HashMap::new(),
            field_subs: Vec::new(),
            home_focus: cx.focus_handle(),
            dial_focus: cx.focus_handle(),
            undo: None,
            recall: None,
            find: None,
            zen: false,
            markdown_source: false,
            previews: HashMap::new(),
            painted: (0., 0., false),
            veiled: (false, false, false),
            root_focus: cx.focus_handle(),
            trail: Vec::new(),
            place: 0,
            side: Vec::new(),
            side_list: ListState::new(0, ListAlignment::Top, px(300.)),
            recent,
            usual: HashMap::new(),
            prefs: Prefs::default(),
            skins: Vec::new(),
            studio: None,
            asking: None,
            swatches,
            coloring: None,
            plugin_page: settings::PluginPage {
                plugins: Vec::new(),
                busy: BTreeSet::new(),
                optioned: BTreeSet::new(),
                parts: HashMap::new(),
                offers: Vec::new(),
                confirm: None,
                finder,
            },
            settings: None,
            shelf: false,
            key_finder,
            settings_focus: cx.focus_handle(),
            recording: None,
            widget: None,
            pages: Pages::default(),
            subagents: Vec::new(),
            job: None,
            stamps: Vec::new(),
            titles: HashMap::new(),
            trying: None,
            torn: Vec::new(),
            told: Vec::new(),
            base_keys,
            closed: Vec::new(),
            last_find: String::new(),
            broken: Vec::new(),
            files_view: crate::code::files::FilesView {
                files: None,
                branches: None,
                tree: Vec::new(),
                tree_of: PathBuf::new(),
                unfolded: BTreeSet::new(),
                tree_shut: false,
                viewed: None,
                goto: None,
                changes: None,
                stats: (0, 0),
                review: Review::default(),
            },
            tall: 0.,
            watch: Default::default(),
            _subs: subs,
        };
        for tab in saved["tabs"].as_array().into_iter().flatten() {
            if let Some(leaf) = tab["page"].as_str().and_then(Leaf::named) {
                this.keys += 1;
                this.tabs.push(this.keys);
                this.leaves.push((this.keys, leaf));
                continue;
            }
            let (Some(id), Some(cwd)) = (tab["session"].as_str(), tab["folder"].as_str()) else {
                continue;
            };
            this.keys += 1;
            this.tabs.push(this.keys);
            this.convs.push(Conv {
                key: this.keys,
                cwd: cwd.into(),
                session: Some(id.into()),
                loading: true,
                ..Conv::default()
            });
        }
        let back = std::fs::remove_file(restarted()).is_ok();
        let returning = back || this.prefs.home() == "last";
        let mut restored = None;
        if let Some(lanes) = saved["grid"]["lanes"].as_array().filter(|_| returning) {
            let (mut keys, mut out): ([usize; SLOTS], Vec<GridLane>) =
                ([0usize; SLOTS], Vec::new());
            for lane in lanes {
                let mut cells = Vec::new();
                for cell in lane["cells"].as_array().into_iter().flatten() {
                    let slot = cell["slot"].as_u64().map(|s| s as usize);
                    let (Some(slot), Some(id)) = (slot, cell["session"].as_str()) else {
                        continue;
                    };
                    if slot >= SLOTS || keys[slot] != 0 {
                        continue;
                    }
                    let known = this.convs.iter().find(|c| c.session.as_deref() == Some(id));
                    let key = match known.map(|c| c.key) {
                        Some(key) => key,
                        None => match cell["folder"].as_str() {
                            Some(folder) => {
                                this.keys += 1;
                                this.convs.push(Conv {
                                    key: this.keys,
                                    cwd: folder.into(),
                                    session: Some(id.into()),
                                    loading: true,
                                    ..Conv::default()
                                });
                                this.keys
                            }
                            None => continue,
                        },
                    };
                    keys[slot] = key;
                    let share = cell["share"].as_f64().unwrap_or(1.0) as f32;
                    cells.push(GridCell { slot, share });
                }
                if !cells.is_empty() {
                    let share = lane["share"].as_f64().unwrap_or(1.0) as f32;
                    out.push(GridLane { share, cells });
                }
            }
            if keys[0] != 0 && !out.is_empty() {
                let at = saved["grid"]["at"].as_u64().map(|s| s as usize);
                let at = at.filter(|s| *s < SLOTS && keys[*s] != 0).unwrap_or(0);
                restored = Some((keys, Grid { lanes: out }, at));
            }
        }
        this.apart = true;
        let cwd = if told { cwd } else { this.new_folder(cwd) };
        if let Some((keys, grid, at)) = restored {
            for slot in grid.slots().collect::<Vec<_>>() {
                this.talks[slot].key = keys[slot];
            }
            this.grid = grid;
            this.staying = true;
            this.show(0, keys[0], window, cx);
            let rest: Vec<usize> = this.grid.slots().filter(|s| *s != 0).collect();
            for slot in &rest {
                this.show(*slot, keys[*slot], window, cx);
            }
            this.at = at;
            this.refocus(window, cx);
            this.reload(window, cx);
            for slot in this.grid.slots().collect::<Vec<_>>() {
                this.reread(keys[slot], cx);
            }
        } else {
            this.show_new(0, cwd, window, cx);
            this.reload(window, cx);
            if returning {
                this.resume = Some(saved["session"].as_str().map(String::from));
            }
        }
        this.rejoin_held(cx);
        this.refresh_sessions(cx);
        this.load_catalog(cx);
        if !told {
            this.find_folder(window, cx);
        }
        this.watch_widget(cx);
        this.watch_pages(window, cx);
        this.watch_sessions(cx);
        this.keep_awake(cx);
        this.watch_machines(cx);
        this.watch_shown(window, cx);
        this.watch_subagents(window, cx);
        #[cfg(unix)]
        crate::system::door::listen(window, cx);
        cx.background_executor()
            .spawn(async { update::check_background() })
            .detach();
        cx.spawn_in(window, async move |this, cx| {
            let mut wakes = live::Wakes::default();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok((before, local)) = this.update(cx, |this, _| {
                    (this.stamps.clone(), this.machines.catalog_of.is_none())
                }) else {
                    break;
                };
                let looked = cx.background_executor().spawn(async move {
                    let mut wakes = wakes;
                    wakes.read();
                    let commands = local.then(prefs::command_stamps);
                    (prefs::stamps(), commands, update::programs(), wakes)
                });
                let (stamps, commands, programs, read) = looked.await;
                wakes = read;
                let ticked = this.update_in(cx, |this, window, cx| {
                    if before == this.stamps && stamps != before {
                        this.reload(window, cx);
                    } else {
                        this.tell_torn(window, cx);
                    }
                    if let Some(stamps) = commands
                        && this.machines.catalog_of.is_none()
                        && stamps != this.picking.command_stamps
                    {
                        this.picking.command_stamps = stamps;
                        this.replug(window, cx);
                        this.load_commands(cx);
                        cx.notify();
                    }
                    this.tell_rebuilt(programs, window, cx);
                    this.recycle_stale(window, cx);
                    this.maybe_auto_restart(window, cx);
                    if !this.plugin_page.busy.contains("update")
                        && this.updates.update_checked.elapsed() >= Duration::from_secs(3600)
                    {
                        this.updates.update_checked = Instant::now();
                        cx.background_executor()
                            .spawn(async { update::check_background() })
                            .detach();
                    }
                    let minute = model::now() / 60_000;
                    let turned = std::mem::replace(&mut this.minute, minute) != minute;
                    if turned {
                        this.turn_wall(window, cx);
                    }
                    let mut moved = this.wake_snoozed(cx);
                    moved |= turned && this.convs.iter().any(|c| c.running);
                    let talks = this.talks.each_ref().map(|t| t.key);
                    let shown: Vec<usize> = match () {
                        _ if this.settings.is_some() => Vec::new(),
                        _ if this.home => this.boxed.then_some(talks[0]).into_iter().collect(),
                        _ => this.grid.slots().map(|slot| talks[slot]).collect(),
                    };
                    for conv in &mut this.convs {
                        let seen = shown.contains(&conv.key);
                        let wake = conv.session.as_ref().and_then(|id| wakes.next(id));
                        moved |= seen && wake != conv.wake;
                        conv.wake = wake;
                        let ticked = conv.usage.ticked();
                        moved |= seen && (ticked || conv.running || conv.compacting.is_some());
                        moved |= seen && turned && crate::models::limits::counting(&conv.turns);
                        if conv.ready && conv.engine.is_some() && conv.usage.lapsed() {
                            conv.post("status", json!({"type": "status"}));
                        }
                    }
                    if moved {
                        cx.notify();
                    }
                    if window.is_window_active() || this.convs.iter().any(|c| c.running) {
                        this.keep_accounts(cx);
                    }
                    if let Some(Some(id)) = this.resume.take_if(|_| !this.listing) {
                        this.swap = true;
                        this.act(Act::Open(id), window, cx);
                    }
                });
                if ticked.is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }
}

const FRESH: &str = "✓ New conversation started";

fn retry_reason(details: &str) -> String {
    let why = match details.strip_prefix("quota exhausted: ") {
        Some(quota) => quota.rsplit_once(": ").map_or(quota, |(_, why)| why),
        None => details,
    };
    let why = why.trim();
    let why = why
        .strip_suffix("; send another message to retry")
        .unwrap_or(why);
    if why.starts_with("stream stalled") {
        return "The model stopped answering.".into();
    }
    match details.chars().count() {
        200 | 300 => format!("{why}…"),
        _ => why.to_string(),
    }
}
