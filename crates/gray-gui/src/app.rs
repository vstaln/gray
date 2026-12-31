use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::Button;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::diff::DiffState;
use gpui_kit::component::input::{InputEvent, InputState, Position, TextareaState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::accounts::{Account, Accounts};
use crate::actions::{self, Job};
use crate::aside::{Aside, Errand};
use crate::awake;
use crate::basics;
use crate::browser::{self, Browser};
use crate::changes::{self, Note, Review};
use crate::connect::{Joining, OFFERS};
use crate::content::Seek;
use crate::engine::{Engine, EngineMsg, query, query_with_plugins};
use crate::fallbacks::{Fallback, Fallbacks};
use crate::files::{Node, Shown};
use crate::find::Find;
use crate::flash;
use crate::follow::{self, Relay};
use crate::git;
use crate::grid::{Cell as GridCell, Grid, Lane as GridLane, Parked, SLOTS, Way};
use crate::icons::{self, GIcon};
use crate::jobs::Jobs;
use crate::leaves::Leaf;
use crate::live::{self, Sight};
use crate::machines::{self, Machines};
use crate::model::{self, Fold, Item, Kind, Level, Row, Shrunk, Turn, clock, day, text_of};
use crate::named;
use crate::names;
use crate::pages::{self, Pages};
use crate::parcel;
use crate::paste::PasteInline;
use crate::plugins::{self, Field, Owner, Plugin};
use crate::prefs::{self, COMMANDS, Prefs, Shortcut, ZOOM};
use crate::recall::{self, Recall};
use crate::remote::{self, Cure};
use crate::ripple::Ripple;
use crate::setup;
use crate::slash::{self, Route};
use crate::snooze;
use crate::spend::Spend;
use crate::stage;
use crate::studio::{Do, Question, Studio};
use crate::subagents::Subagent;
use crate::terminal::Drawer;
use crate::theme::{self, Skin, px};
use crate::undo::Undo;
use crate::update;
use crate::usage::{Usage, tokens};
use crate::view::Carried;
use crate::views::{self, Place};
use crate::watch::Follow;
use crate::worktree;

actions!(gray, [Dismiss, Complete]);

const ASK: &str = "Ask Gray";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = gray, no_json)]
pub struct Run(pub SharedString);

fn bind_keys(base: &[KeyBinding], prefs: &Prefs, cx: &mut App) {
    cx.clear_key_bindings();
    cx.bind_keys(base.to_vec());
    cx.bind_keys([KeyBinding::new(
        "secondary-shift-v",
        PasteInline,
        Some("Input"),
    )]);
    for context in [None, Some("Input")] {
        cx.bind_keys(prefs.shortcuts().into_iter().filter_map(|s| {
            let run = Run(s.id.into());
            Some(KeyBinding::new(&s.keys?, run, context))
        }));
        cx.bind_keys([
            KeyBinding::new("escape", Dismiss, context),
            KeyBinding::new("tab", Complete, context),
        ]);
        cx.bind_keys((1..=9).map(|n| {
            KeyBinding::new(
                &format!("secondary-{n}"),
                Run(format!("tab-{n}").into()),
                context,
            )
        }));
        if prefs
            .shortcuts()
            .iter()
            .any(|s| s.id == "zoom-in" && s.keys.as_deref() == Some("secondary-="))
        {
            for keys in ["secondary-+", "secondary-shift-="] {
                cx.bind_keys([KeyBinding::new(keys, Run("zoom-in".into()), context)]);
            }
        }
    }
    let inside = Some("Terminal");
    let typed = |keys: &str| {
        Keystroke::parse(keys)
            .is_ok_and(|k| k.modifiers == Modifiers::control() && k.key.len() == 1)
    };
    let own = prefs.shortcuts().into_iter().filter(|s| s.id != "terminal");
    let own = own.filter_map(|s| s.keys).filter(|keys| typed(keys));
    cx.bind_keys(own.map(|keys| KeyBinding::new(&keys, NoAction, inside)));
    cx.bind_keys(
        ["escape", "tab", "shift-tab"].map(|keys| KeyBinding::new(keys, NoAction, inside)),
    );
    let page = EDITING.into_iter().chain(["escape", "tab", "shift-tab"]);
    cx.bind_keys(page.map(|keys| KeyBinding::new(keys, NoAction, Some("Browser"))));
    let menus = base.iter().filter(|b| {
        matches!(b.predicate().as_deref(), Some(KeyBindingContextPredicate::Identifier(n)) if n == "PopupMenu")
    });
    cx.bind_keys(menus.cloned());
}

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
struct Lane {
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
enum Back {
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
    switch_confirmed: Option<bool>,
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
pub enum Act {
    New,
    Main,
    Repo(PathBuf),
    AddFolder(PathBuf),
    Move(String),
    BrowseMove,
    DropFolder(PathBuf),
    BrowseExtra,
    Open(String),
    Home,
    Show(usize),
    Pane(&'static str),
    Visit(String),
    Page(String),
    PageDo(String, Vec<String>, bool),
    PageEdit(String, Vec<String>, String, String),
    PageSub(String, Vec<String>),
    PagePick(String, Vec<String>, bool),
    PageRun(String, String),
    PageTerminal(String),
    PageFold(String),
    PageAgain(String),
    Draft(String),
    Subagent(String),
    StopSubagents(Vec<String>),
    Unfold(PathBuf),
    File(PathBuf),
    Play(PathBuf),
    Enlarge(PathBuf),
    Keep(PathBuf),
    Line(PathBuf, usize),
    Reveal(PathBuf),
    Edit(PathBuf),
    Add(PathBuf),
    Beside(String),
    Below(String),
    BesideNew,
    Split(Way),
    Leave(usize),
    Placeable,
    Unpane,
    Go(isize),
    Folder(PathBuf),
    Branch(String, bool),
    Isolate,
    Browse,
    Machine(String),
    RunOn(String),
    Place(Option<String>),
    Roam(String, String),
    Mend(String, Cure),
    Model(String, String),
    Connect(String),
    RefreshModels(String),
    Join(String),
    CopyKey,
    Disconnect(String),
    Link(String),
    Effort(String),
    Fast(bool),
    Part(Option<String>, String, String),
    Pick(Kinds),
    Sidebar,
    Pin(String),
    Tabbed(String),
    CloseTab(usize),
    CloseOtherTabs(usize),
    Jump(usize),
    Rename(String),
    Renamed,
    Archive(String),
    Archived,
    Snooze(String, Option<u64>),
    Snoozed,
    RemoveWorktree(String),
    Settings,
    Shut,
    Plugin(String),
    Tab(Tab),
    Account(Account),
    Fallback(Fallback),
    Set(Vec<&'static str>, Option<Value>),
    Shown(String, bool),
    Job(String, usize, Option<String>),
    PagePane(String),
    PageJump(usize),
    Wear(String, bool),
    Theme(Do),
    Basic(&'static str, bool),
    Look(Option<String>),
    SaveLook,
    Clear,
    Uncolor,
    Record(String),
    Unset(String),
    Options(String),
    Change(&'static str, String),
    Shelf(bool),
    Confirm(Option<(&'static str, String)>),
    Choose(String, String, Value),
    Run(&'static str),
    Stop,
    StopJob(String),
    Background,
    Slash(String),
    Mention(String),
    Attach,
    Undo(usize, usize),
    Aside(Errand, String),
    Recall(String, Vec<PathBuf>),
    Unstash(String),
    Zen,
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

type BranchList = Vec<(String, Option<PathBuf>)>;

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
    pub play_intro: bool,
    pub intro_started: Option<Instant>,
    pub intro_done: bool,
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
    pub show_archived: bool,
    pub snoozed: snooze::Naps,
    pub show_snoozed: bool,
    pub detail: Option<usize>,
    pub limits: Option<usize>,
    pub lens: Option<crate::lens::Lens>,
    pub easel: Option<crate::lens::Easel>,
    pub float: crate::float::Float,
    pub renaming: Option<(String, Entity<InputState>, Subscription)>,
    pub awake: awake::Hold,
    pub menu: Option<String>,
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
    pub joining: Option<Joining>,
    pub starting: bool,
    pub signing: Option<String>,
    pub wanted_lane: Option<String>,
    pub fallbacks: Fallbacks,
    pub commands: Vec<(String, String)>,
    pub sign_ins: Vec<String>,
    pub command_args: HashMap<String, Vec<(String, String)>>,
    command_stamps: Vec<(PathBuf, Option<std::time::SystemTime>)>,
    programs: update::Stamps,
    rebuilt: update::Stamps,
    gui_update_pending: bool,
    update_checked: Instant,
    typed: Instant,
    pub unconfigured: bool,
    pub search: Entity<InputState>,
    pub look_name: Entity<InputState>,
    pub fields: HashMap<(String, String), Entity<InputState>>,
    field_subs: Vec<Subscription>,
    pub home_focus: FocusHandle,
    pub dial_focus: FocusHandle,
    pub picker: Option<Picker>,
    pub command_picker: Option<crate::command_ui::CommandPicker>,
    pub command_panel: Option<crate::command_ui::CommandPanel>,
    pub undo: Option<Undo>,
    pub recall: Option<Recall>,
    pub find: Option<Find>,
    pub dismissed: String,
    pub sidebar: bool,
    pub sidebar_width: f32,
    pub drawer: bool,
    pub pane: Option<&'static str>,
    pub browser: Option<Entity<Browser>>,
    _browser_heard: Option<Subscription>,
    minute: u64,
    pub stopping: HashMap<String, Option<String>>,
    pub stop_asked: Option<Instant>,
    pub jobs_side: usize,
    pub pane_width: f32,
    pub drawer_height: f32,
    pub painted: (f32, f32, bool),
    pub veiled: (bool, bool, bool),
    pub root_focus: FocusHandle,
    pub pinned: Vec<String>,
    recent: Vec<(String, String)>,
    pub(crate) usual: HashMap<Option<String>, Value>,
    pub prefs: Prefs,
    pub skins: Vec<Skin>,
    pub studio: Option<(Entity<Studio>, Subscription)>,
    pub asking: Option<Question>,
    pub swatches: Vec<(&'static str, Entity<ColorPickerState>)>,
    coloring: Option<Task<()>>,
    pub plugins: Vec<Plugin>,
    pub busy: BTreeSet<String>,
    pub settings: Option<Tab>,
    pub optioned: BTreeSet<String>,
    pub parts: HashMap<String, Vec<plugins::Part>>,
    pub offers: Vec<plugins::Offer>,
    left: Option<Instant>,
    pub shelf: bool,
    pub confirm: Option<(&'static str, String)>,
    pub finder: Entity<InputState>,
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
    pub changes: Option<Entity<DiffState>>,
    pub stats: (usize, usize),
    pub review: Review,
    files: Option<(PathBuf, Vec<String>)>,
    branches: Option<(PathBuf, BranchList)>,
    pub tree: Vec<Node>,
    pub tree_of: PathBuf,
    pub zen: bool,
    pub markdown_source: bool,
    pub inspector: Option<crate::inspector::Inspector>,
    pub previews: HashMap<String, (Option<crate::live::Stamp>, crate::live::Preview)>,
    pub tall: f32,
    pub unfolded: BTreeSet<PathBuf>,
    pub tree_shut: bool,
    pub viewed: Option<(PathBuf, Shown)>,
    pub goto: Option<usize>,
    pub watch: crate::watch::Watch,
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
    crate::prefs::write_object(&main_path(), &said)
}

fn kept(id: &str) -> bool {
    let file = prefs::gray_home()
        .join("sessions")
        .join(format!("{id}.jsonl"));
    file.exists()
}

impl Gray {
    pub fn intro_active(&self) -> bool {
        if !self.play_intro || self.intro_done || !plugins::owned(Owner::Intro) {
            return false;
        }
        self.intro_started
            .is_some_and(|started| started.elapsed() < crate::intro::INTRO_DURATION)
    }

    pub fn skip_intro(&mut self, cx: &mut Context<Self>) {
        if !self.intro_done {
            self.intro_done = true;
            cx.notify();
        }
    }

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
                if let Some(browser) = &this.browser {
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
                        let before = this.conv().queued.len();
                        this.submit(window, cx);
                        if *secondary && this.conv().queued.len() > before {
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
        let intro = plugins::owned(Owner::Intro) && crate::basics::on("intro", true);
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
            play_intro: intro,
            intro_started: intro.then(Instant::now),
            intro_done: !intro,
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
            jobs_side: 0,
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
            show_archived: false,
            snoozed: snooze::read(&saved["snoozed"]),
            show_snoozed: false,
            detail: None,
            limits: None,
            renaming: None,
            awake: awake::Hold::default(),
            lens: None,
            easel: None,
            float: Default::default(),
            menu: None,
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
            joining: None,
            signing: None,
            wanted_lane: None,
            fallbacks: Fallbacks::default(),
            commands: Vec::new(),
            sign_ins: Vec::new(),
            command_args: HashMap::new(),
            command_stamps: prefs::command_stamps(),
            programs: update::programs(),
            rebuilt: update::Stamps::default(),
            gui_update_pending: false,
            update_checked: Instant::now(),
            typed: Instant::now(),
            left: None,
            unconfigured: false,
            search,
            look_name,
            fields: HashMap::new(),
            field_subs: Vec::new(),
            home_focus: cx.focus_handle(),
            dial_focus: cx.focus_handle(),
            picker: None,
            command_picker: None,
            command_panel: None,
            undo: None,
            recall: None,
            find: None,
            dismissed: String::new(),
            zen: false,
            markdown_source: false,
            inspector: None,
            previews: HashMap::new(),
            sidebar: saved["sidebar"].as_bool().unwrap_or(true),
            sidebar_width: saved["width"]
                .as_f64()
                .map_or(SIDEBAR, |w| sidebar_width(w as f32)),
            drawer: false,
            pane: None,
            browser: None,
            _browser_heard: None,
            pane_width: saved["pane"].as_f64().map_or(PANE, |w| w.max(300.) as f32),
            drawer_height: saved["terminal"].as_f64().unwrap_or(260.) as f32,
            painted: (0., 0., false),
            veiled: (false, false, false),
            root_focus: cx.focus_handle(),
            trail: Vec::new(),
            place: 0,
            side: Vec::new(),
            side_list: ListState::new(0, ListAlignment::Top, px(300.)),
            pinned: strings(&saved["pinned"]),
            recent,
            usual: HashMap::new(),
            prefs: Prefs::default(),
            skins: Vec::new(),
            studio: None,
            asking: None,
            swatches,
            coloring: None,
            plugins: Vec::new(),
            busy: BTreeSet::new(),
            settings: None,
            optioned: BTreeSet::new(),
            parts: HashMap::new(),
            offers: Vec::new(),
            shelf: false,
            confirm: None,
            finder,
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
            starting: false,
            torn: Vec::new(),
            told: Vec::new(),
            base_keys,
            closed: Vec::new(),
            last_find: String::new(),
            broken: Vec::new(),
            changes: None,
            stats: (0, 0),
            review: Review::default(),
            files: None,
            branches: None,
            tree: Vec::new(),
            tree_of: PathBuf::new(),
            tall: 0.,
            unfolded: BTreeSet::new(),
            tree_shut: false,
            viewed: None,
            goto: None,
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
        crate::door::listen(window, cx);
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
                        && stamps != this.command_stamps
                    {
                        this.command_stamps = stamps;
                        this.replug(window, cx);
                        this.load_commands(cx);
                        cx.notify();
                    }
                    this.tell_rebuilt(programs, window, cx);
                    this.recycle_stale(window, cx);
                    this.maybe_auto_restart(window, cx);
                    if !this.busy.contains("update")
                        && this.update_checked.elapsed() >= Duration::from_secs(3600)
                    {
                        this.update_checked = Instant::now();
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
                        moved |= seen && turned && crate::limits::counting(&conv.turns);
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

    pub fn conv(&self) -> &Conv {
        self.conv_at(self.at)
    }

    pub fn conv_at(&self, side: usize) -> &Conv {
        self.convs
            .iter()
            .find(|c| c.key == self.talks[side].key)
            .unwrap_or(&self.convs[0])
    }

    pub fn conv_mut(&mut self) -> &mut Conv {
        let key = self.talks[self.at].key;
        let at = self.convs.iter().position(|c| c.key == key).unwrap_or(0);
        &mut self.convs[at]
    }

    pub fn new_key(&mut self) -> usize {
        self.keys += 1;
        self.keys
    }

    pub fn known(&self, key: usize) -> Option<&Conv> {
        self.convs.iter().find(|c| c.key == key)
    }

    pub fn by_key(&mut self, key: usize) -> Option<&mut Conv> {
        self.convs.iter_mut().find(|c| c.key == key)
    }

    fn watch_sessions(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(ids) = this.update(cx, |this, _| {
                    let sessions = this.convs.iter().filter_map(|c| c.session.clone());
                    sessions.collect::<Vec<_>>()
                }) else {
                    break;
                };
                let scan = cx.background_executor().spawn(async move {
                    let titles: Vec<(String, Option<String>)> = ids
                        .into_iter()
                        .map(|id| {
                            let title = live::title(&id);
                            (id, title)
                        })
                        .collect();
                    (crate::live::scan(), titles)
                });
                let (live, titles) = scan.await;
                let there = this.update(cx, |this, cx| {
                    for (id, title) in titles {
                        let changed = match title {
                            Some(title) => {
                                this.titles.insert(id, title.clone()).as_ref() != Some(&title)
                            }
                            None => this.titles.remove(&id).is_some(),
                        };
                        if changed {
                            cx.notify();
                        }
                    }
                    if this.live != live {
                        let moved = |id: &&String| this.live.get(*id) != live.get(*id);
                        let mut moved = this.live.keys().chain(live.keys()).filter(moved);
                        let listed = moved.any(|id| !crate::live::helper(id));
                        this.live = live;
                        if listed {
                            this.refresh_sessions(cx);
                        } else {
                            this.sync(cx);
                        }
                        cx.notify();
                    }
                });
                if there.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    pub fn open_elsewhere(&self, id: &str) -> Option<bool> {
        let mine = self.of_session(id).is_some_and(|c| c.engine.is_some());
        let live = self.live.get(id).copied();
        live.or_else(|| self.machines.working(id)).filter(|_| !mine)
    }

    pub fn working_elsewhere(&self, side: usize) -> bool {
        let session = self.conv_at(side).session.as_ref();
        session.is_some_and(|id| self.open_elsewhere(id) == Some(true))
    }

    pub fn of_session(&self, id: &str) -> Option<&Conv> {
        self.convs.iter().find(|c| c.session.as_deref() == Some(id))
    }

    pub fn side_of(&self, key: usize) -> Option<usize> {
        self.talks.iter().position(|t| t.key == key)
    }

    fn seen(&self, key: usize) -> bool {
        !self.home && self.settings.is_none() && self.side_of(key).is_some()
    }

    pub fn typed_in(&self, side: usize, cx: &App) -> String {
        self.talks[side].composer.read(cx).value().to_string()
    }

    fn focus_composer(&self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.talks[side]
            .composer
            .update(cx, |c, cx| c.focus(window, cx));
    }

    pub fn remember(&mut self, side: usize, cx: &mut Context<Self>) {
        let text = self.typed_in(side, cx);
        let key = self.talks[side].key;
        let Some(slot) = self.known(key).map(Conv::slot) else {
            return;
        };
        self.redraft(slot, text, cx);
    }

    pub(crate) fn redraft(&mut self, slot: String, text: String, cx: &mut Context<Self>) {
        if self.draft(&slot) == text {
            return;
        }
        if text.is_empty() {
            self.drafts.remove(&slot);
        } else {
            self.drafts.insert(slot, json!(text));
        }
        self.keep(cx);
    }

    pub(crate) fn draft(&self, slot: &str) -> &str {
        self.drafts
            .get(slot)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let queued = this.update(cx, |this, _| prefs::queue(unsent(), this.unsent_row()));
            if queued.is_ok() {
                cx.background_executor()
                    .spawn(async { prefs::flush() })
                    .detach();
            }
        }));
    }

    pub(crate) fn keep_now(&self) -> Result<(), String> {
        prefs::queue(unsent(), self.unsent_row());
        prefs::flush()
    }

    fn unsent_row(&self) -> Map<String, Value> {
        let mut row = Map::new();
        row.insert("drafts".into(), Value::Object(self.drafts.clone()));
        row.insert("unread".into(), json!(self.unread));
        let emptied: Map<String, Value> = self
            .convs
            .iter()
            .filter(|c| c.emptied && c.turns.is_empty())
            .filter_map(|c| Some((c.session.clone()?, json!(c.cwd))))
            .collect();
        row.insert("emptied".into(), Value::Object(emptied));
        row
    }

    pub fn inbox(&self) -> Inbox {
        let mut out = Inbox::default();
        let mut convs: Vec<&Conv> = self.convs.iter().collect();
        convs.sort_by_key(|c| std::cmp::Reverse(c.turns.last().map_or(0, |t| t.started)));
        for conv in convs {
            if conv.ask.is_some() {
                out.waiting.push(conv.key);
            } else if conv.running {
                out.working.push(conv.key);
            }
        }
        out.finished = self
            .sessions
            .iter()
            .filter(|s| self.unread.contains(&s.id))
            .filter(|s| self.of_session(&s.id).is_none_or(|c| !c.running))
            .map(|s| s.id.clone())
            .collect();
        out
    }

    pub fn main_at(&self, side: usize) -> bool {
        let conv = self.conv_at(side);
        self.making == Some(conv.key) || conv.session.is_some() && conv.session == self.main
    }

    pub fn title_of(&self, conv: &Conv) -> String {
        if self.making == Some(conv.key) || conv.session.is_some() && conv.session == self.main {
            return "General".into();
        }
        if let Some(sub) = self.subagent(conv) {
            return sub.name.clone();
        }
        let listed = self
            .sessions
            .iter()
            .find(|s| conv.session.as_deref() == Some(&s.id))
            .map(|s| s.title.clone())
            .filter(|t| t != "Untitled");
        listed
            .or_else(|| self.titles.get(conv.session.as_deref()?).cloned())
            .or_else(|| {
                conv.turns
                    .iter()
                    .flat_map(|t| &t.items)
                    .find_map(|i| match &i.kind {
                        Kind::User { text, .. } => Some(text.lines().next()?.to_string()),
                        _ => None,
                    })
            })
            .unwrap_or_else(|| "New chat".into())
    }

    pub fn when(&self, conv: &Conv) -> String {
        let listed = self
            .sessions
            .iter()
            .find(|s| conv.session.as_deref() == Some(&s.id));
        let started = conv.turns.last().map_or(0, |t| t.started);
        clock(listed.map_or(started, |s| s.at.max(started)))
    }

    fn grid_state(&self) -> Vec<Value> {
        self.grid
            .lanes
            .iter()
            .map(|lane| {
                let cells: Vec<Value> = lane
                    .cells
                    .iter()
                    .map(|cell| {
                        let c = self.conv_at(cell.slot);
                        json!({
                            "slot": cell.slot,
                            "share": cell.share,
                            "session": c.session,
                            "folder": c.cwd,
                            "title": self.title_of(c),
                        })
                    })
                    .collect();
                json!({"share": lane.share, "cells": cells})
            })
            .collect()
    }

    pub fn save_window(&self, cx: &App) {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .filter_map(|key| {
                if let Some(leaf) = self.leaf_of(*key) {
                    return Some(json!({"page": leaf.name()?}));
                }
                let c = self.known(*key)?;
                Some(json!({"session": c.session.as_ref()?, "folder": c.cwd}))
            })
            .collect();
        let row = json!({
            "sidebar": self.sidebar,
            "width": self.sidebar_width,
            "pane": self.pane_width,
            "terminal": self.drawer_height,
            "pinned": self.pinned,
            "models": self.recent,
            "archived": self.archived,
            "snoozed": snooze::written(&self.snoozed),
            "tabs": tabs,
            "grid": {"at": self.at, "lanes": self.grid_state()},
            "folder": self.conv_at(0).cwd,
            "session": self.conv_at(0).session,
        });
        if let Value::Object(row) = row {
            prefs::queue(crate::data_dir().join("window.json"), row);
            cx.background_executor()
                .spawn(async { prefs::flush() })
                .detach();
        }
    }

    pub fn repaint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = theme::painted(cx).then(|| theme::ink(cx).page);
        self.paint(window, cx);
        let ripple = before.and_then(|page| Ripple::over(page, window, cx));
        self.ripple = ripple.or(self.ripple);
    }

    pub fn paint(&self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = theme::is_dark(self.prefs.mode(), window);
        let Some(skin) = self.skin(dark) else {
            return;
        };
        let preview = self.preview(cx);
        theme::paint(preview.as_ref().unwrap_or(skin), &self.prefs, window, cx);
        for (name, state) in &self.swatches {
            let color = skin.shade.named(name);
            state.update(cx, |state, cx| {
                if state.value().map(theme::rgb_of) != Some(color) {
                    state.set_value(theme::hex(color), window, cx);
                }
            });
        }
    }

    pub fn skin(&self, dark: bool) -> Option<&Skin> {
        theme::find(&self.skins, &self.prefs.theme(dark), dark)
            .or_else(|| theme::find(&self.skins, "Gray", dark))
    }

    pub fn colors(&self, cx: &App) -> Map<String, Value> {
        let dark = cx.theme().mode.is_dark();
        self.skin(dark)
            .map(|s| self.prefs.colors(dark, &s.id))
            .unwrap_or_default()
    }

    fn recolor(&mut self, colors: Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) {
        let dark = cx.theme().mode.is_dark();
        let Some(id) = self.skin(dark).map(|s| s.id.clone()) else {
            return;
        };
        let group = prefs::colors_key(dark);
        let value = (!colors.is_empty()).then_some(Value::Object(colors));
        self.prefs.put(&[group, &id], value.clone());
        self.skins = theme::skins(&self.prefs, &self.skins).0;
        self.paint(window, cx);
        self.coloring = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.save(&[group, &id], value, window, cx);
            });
        }));
    }

    pub fn renew_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stamps = prefs::stamps();
        let steps = self.prefs.steps();
        let problem = self.prefs.problem.clone();
        match Prefs::load() {
            Ok(prefs) => self.prefs = prefs,
            Err(e) => complain(e, window, cx),
        }
        if let Some(new) = self
            .prefs
            .problem
            .clone()
            .filter(|p| problem.as_ref() != Some(p))
        {
            complain(new, window, cx);
        }
        plugins::refresh_owned();
        self.close_owned(window, cx);
        let broken = icons::reload(cx);
        for name in broken.iter().filter(|b| !self.broken.contains(b)) {
            complain(
                format!("{name} is not a drawing Gray can use, so the built-in icon stays."),
                window,
                cx,
            );
        }
        self.broken = broken;
        (self.skins, self.torn) = theme::skins(&self.prefs, &self.skins);
        self.replug(window, cx);
        self.fill_fields(window, cx);
        for dark in [true, false] {
            let id = self.prefs.theme(dark);
            if theme::find(&self.skins, &id, dark).is_none() {
                let kind = if dark { "dark" } else { "light" };
                complain(format!("There is no {kind} theme called {id}."), window, cx);
            }
        }
        bind_keys(&self.base_keys, &self.prefs, cx);
        self.repaint(window, cx);
        if steps != self.prefs.steps() {
            for turn in self.convs.iter_mut().flat_map(|c| &mut c.turns) {
                turn.open = None;
                for item in &mut turn.items {
                    item.open = None;
                }
            }
        }
        for talk in &self.talks {
            talk.list.remeasure();
        }
        self.side_list.remeasure();
        self.sync(cx);
        cx.refresh_windows();
    }

    fn close_owned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !plugins::owned(Owner::Spend) && self.settings == Some(Tab::Spend) {
            self.settings = None;
        }
        if !plugins::owned(Owner::Themes) {
            self.studio = None;
        }
        if !plugins::owned(Owner::Browser) && self.pane == Some("browser") {
            self.pane = None;
            self.unfollow(true);
        }
        if !self.prefs.limits_shown() {
            self.limits = None;
        }
        if !self.prefs.shows("snooze") {
            self.show_snoozed = false;
        }
        if !self.prefs.shows("inbox") && self.home && !self.boxed {
            self.home = false;
        }
        if !plugins::owned(Owner::Subagents) {
            self.inspector = None;
            if self
                .picker
                .as_ref()
                .is_some_and(|p| p.kind == Kinds::Subagents)
            {
                self.picker = None;
            }
            let sides: Vec<usize> = self
                .grid
                .slots()
                .filter(|s| *s != 0 && self.subagent(self.conv_at(*s)).is_some())
                .collect();
            for side in sides {
                self.close_side(side, window, cx);
            }
        }
        if !self.prefs.shows("machines") {
            let far: Vec<usize> = self
                .grid
                .slots()
                .filter(|s| remote::far(&self.conv_at(*s).cwd))
                .collect();
            for side in far {
                if side == 0 {
                    self.open_blank(0, home(), window, cx);
                } else {
                    self.close_side(side, window, cx);
                }
            }
        }
    }

    fn replug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plugins = plugins::list();
        self.offers = plugins::offers();
        actions::reload(cx);
        pages::reload();
        crate::brands::reload();
        if let Err(e) = self.prefs.meet_pages() {
            complain(e, window, cx);
        }
    }

    fn can_recycle(conv: &Conv) -> bool {
        conv.engine.is_some()
            && !remote::far(&conv.cwd)
            && !conv.running
            && !conv.halting
            && conv.ask.is_none()
            && conv.aside.is_none()
            && conv.outbox.is_empty()
            && conv.pending.is_empty()
            && conv.queued.is_empty()
            && conv.jobs.idle()
            && (!conv.worked || conv.session.is_some())
    }

    fn recycle_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys: Vec<usize> = self
            .convs
            .iter()
            .filter(|c| c.stale && Self::can_recycle(c))
            .map(|c| c.key)
            .collect();
        for key in keys {
            if let Some(conv) = self.by_key(key) {
                if conv.near() {
                    conv.stale = !conv.engine.as_ref().is_some_and(Engine::renew);
                    continue;
                }
                conv.release();
            }
            if self.side_of(key).is_some() {
                self.ensure_engine(key, window, cx);
            }
        }
    }

    fn mark_local_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for conv in &mut self.convs {
            if conv.engine.is_some() && !remote::far(&conv.cwd) {
                conv.stale = true;
            }
        }
        self.replug(window, cx);
        self.load_catalog(cx);
        self.load_commands(cx);
        self.recycle_stale(window, cx);
    }

    fn maybe_auto_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.gui_update_pending
            || std::env::var_os("GRAY_GUI_NO_AUTO_RESTART").is_some()
            || std::env::var_os("GRAY_GUI_STATE").is_some()
            || self.busy.contains("update")
            || self.settings.is_some()
            || self.studio.is_some()
            || self.asking.is_some()
            || self.picker.is_some()
            || self.command_picker.is_some()
            || self.command_panel.is_some()
            || self.undo.is_some()
            || self.recall.is_some()
            || self.losable().is_some()
            || self.convs.iter().any(|c| !c.near() && !c.jobs.idle())
            || self.convs.iter().any(|c| c.near() && !c.carried())
            || self
                .convs
                .iter()
                .any(|c| c.running && !(c.near() && c.carried()))
            || self
                .convs
                .iter()
                .any(|c| c.halting || c.pending_pick.is_some())
            || self.recording.is_some()
            || self.scrolled_up()
            || (window.is_window_active() && self.typed.elapsed() < TYPING)
        {
            return false;
        }
        self.restart(window, cx);
        true
    }

    fn scrolled_up(&self) -> bool {
        self.grid
            .slots()
            .map(|slot| &self.talks[slot].list)
            .any(|list| !list.is_following_tail() && list.is_scrolled_to_end() == Some(false))
    }

    fn losable(&self) -> Option<&'static str> {
        let unsent = |p: &Prompt| match &p.relay {
            Some(Relay::Waiting(_) | Relay::Sent(_)) => false,
            Some(_) => true,
            None => !p.sent,
        };
        if self.convs.iter().any(|c| c.ask.is_some() && !c.near()) {
            return Some("A chat is waiting for your answer. Answer it, then restart.");
        }
        if self.convs.iter().any(|c| c.setup.is_some()) {
            return Some("Gray is still being set up on another machine. Restart when it is done.");
        }
        if self.convs.iter().any(|c| c.queued.iter().any(unsent)) {
            return Some(
                "A queued message has not been sent yet. Send or remove it, then restart.",
            );
        }
        None
    }

    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_window(cx);
        let marked = self.keep_now().and_then(|()| {
            if self.conv_at(0).session.is_none() {
                return Ok(());
            }
            std::fs::write(restarted(), "").map_err(|e| e.to_string())
        });
        if let Err(why) = marked {
            self.told.extend(prefs::unsaved());
            let said = format!("Gray did not restart, because your work was not saved. {why}");
            return complain(said, window, cx);
        }
        self.gui_update_pending = false;
        cx.restart();
    }

    fn tell_rebuilt(
        &mut self,
        programs: update::Stamps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settled = self.rebuilt == programs;
        self.rebuilt = programs;
        if !settled || self.busy.contains("update") {
            return;
        }
        if self.rebuilt.cli.is_some() && self.rebuilt.cli != self.programs.cli {
            self.programs.cli = self.rebuilt.cli;
            self.mark_local_stale(window, cx);
        }
        if self.rebuilt.gui.is_some() && self.rebuilt.gui != self.programs.gui {
            self.programs.gui = self.rebuilt.gui;
            self.gui_update_pending = true;
            if !self.maybe_auto_restart(window, cx) {
                self.offer_restart("Gray was updated.", window, cx);
            }
        }
    }

    fn tell_torn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wrong = self.torn.clone();
        wrong.extend(prefs::unsaved());
        for said in wrong.iter().filter(|said| !self.told.contains(said)) {
            complain(said.clone(), window, cx);
        }
        self.told = wrong;
    }

    fn fill_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        for plugin in self.plugins.iter().filter(|p| p.enabled) {
            for option in plugin.options.iter().filter(|o| o.field != Field::Pick) {
                let text = match &option.value {
                    _ if option.field == Field::Timer => {
                        option.number().map(|n| n.to_string()).unwrap_or_default()
                    }
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                let id = (plugin.name.clone(), option.key.clone());
                if option.off() && self.fields.contains_key(&id) {
                    continue;
                }
                wanted.push((id.0, id.1, option.field, text));
            }
        }
        for (plugin, key, field, text) in wanted {
            let id = (plugin.clone(), key.clone());
            if let Some(input) = self.fields.get(&id).cloned() {
                input.update(cx, |input, cx| {
                    if !input.focus_handle(cx).is_focused(window) && input.value() != text.as_str()
                    {
                        input.set_value(text, window, cx);
                    }
                });
                continue;
            }
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(text, window, cx);
                input
            });
            self.field_subs.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, ev: &InputEvent, window, cx| {
                    if !matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        return;
                    }
                    let text = input.read(cx).value().to_string();
                    this.set_field(&plugin, &key, field, &text, window, cx);
                },
            ));
            self.fields.insert(id, input);
        }
    }

    fn set_field(
        &mut self,
        plugin: &str,
        key: &str,
        field: Field,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let option = self
            .plugins
            .iter()
            .filter(|p| p.name == plugin)
            .flat_map(|p| &p.options)
            .find(|o| o.key == key);
        let value = match field {
            Field::Timer => {
                let Some(option) = option.filter(|o| !o.off()) else {
                    return;
                };
                let value = json!(format!("{} {}", text.trim(), option.unit));
                if plugins::amount(&value, &option.unit).is_none() {
                    complain("Type a whole number from 1 to 9999.".into(), window, cx);
                    return;
                }
                value
            }
            Field::Number => match serde_json::from_str::<Value>(text.trim()) {
                Ok(value) if value.is_number() => value,
                _ => {
                    if !text.trim().is_empty() {
                        complain(format!("{text} is not a number."), window, cx);
                    }
                    return;
                }
            },
            _ => json!(text),
        };
        let now = option.map(|o| &o.value);
        if now == Some(&value) || now == Some(&Value::Null) && text.is_empty() {
            return;
        }
        self.act(Act::Choose(plugin.into(), key.into(), value), window, cx);
    }

    pub(crate) fn save(
        &mut self,
        at: &[&str],
        value: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.prefs.clone().set(at, value) {
            Ok(()) => self.reload(window, cx),
            Err(e) => complain(e, window, cx),
        }
    }

    fn watch_widget(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let front = |this: &mut Self, _: &mut Context<Self>| {
                let conv = this.conv_at(0);
                (conv.cwd.clone(), conv.session.clone())
            };
            while let Ok(at) = this.update(cx, front) {
                let from = at.clone();
                let task = cx
                    .background_executor()
                    .spawn(async move { plugins::widget(&from.0, from.1.as_deref()) });
                let text = task.await;
                let wait = if text.is_some() { 500 } else { 5000 };
                let _ = this.update(cx, |this, cx| {
                    if front(this, cx) == at && this.widget != text {
                        this.widget = text;
                        this.sync(cx);
                    }
                });
                let until = Instant::now() + Duration::from_millis(wait);
                while Instant::now() < until && this.update(cx, front).is_ok_and(|now| now == at) {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                }
            }
        })
        .detach();
    }

    fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Browser> {
        let browser = match &self.browser {
            Some(browser) => browser.clone(),
            None => {
                let browser = cx.new(|cx| Browser::new(window, cx));
                self._browser_heard = Some(cx.subscribe_in(
                    &browser,
                    window,
                    |this, _, said, window, cx| match said {
                        browser::Said::Attach(png, block) => {
                            this.attach_page(png, block, window, cx)
                        }
                    },
                ));
                self.browser = Some(browser.clone());
                browser
            }
        };
        let folder = worktree::project_of(&self.conv().cwd);
        let keys = self.prefs.shortcuts().into_iter();
        let keys = keys.filter(|s| s.id == "browser").find_map(|s| s.keys);
        browser.update(cx, |browser, cx| {
            browser.toggle = keys.map(|keys| prefs::label(&keys));
            browser.open(folder, window, cx)
        });
        browser
    }

    fn attach_page(
        &mut self,
        png: &[u8],
        block: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = crate::data_dir().join("pasted");
        let path = dir.join(format!("page-{}-{}.png", model::now(), png.len()));
        let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, png));
        if let Err(e) = written {
            return complain(format!("The picture could not be saved: {e}"), window, cx);
        }
        self.attach(&[path], window, cx);
        let typed = self.typed_in(self.at, cx);
        let gap = if typed.trim().is_empty() { "" } else { "\n\n" };
        let text = format!("{}{gap}{block}\n\n", typed.trim_end());
        self.fill(&text, window, cx);
        self.sync(cx);
    }

    pub fn refocus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return self.settings_focus.focus(window, cx);
        }
        if self.search_inside() {
            return self.search.update(cx, |s, cx| s.focus(window, cx));
        }
        let key = if self.home && !self.boxed {
            self.inbox().waiting.first().copied()
        } else {
            Some(self.talks[self.at].key)
        };
        let ask = key.and_then(|k| self.known(k)).and_then(|c| c.ask.as_ref());
        match ask {
            Some(ask) if ask.open() => {
                let reply = ask.reply.clone();
                reply.update(cx, |r, cx| r.focus(window, cx));
            }
            Some(ask) => ask.focus.clone().focus(window, cx),
            None if self.home && !self.boxed => self.home_focus.focus(window, cx),
            None => self.focus_composer(self.at, window, cx),
        }
    }

    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prefs.allowed(id) {
            return;
        }
        if let Some(name) = id.strip_prefix('/') {
            self.settings = None;
            return self.act(Act::Slash(name.into()), window, cx);
        }
        if let Some(target) = id.strip_prefix("menu:") {
            return self.ask_link(target, window, cx);
        }
        if let Some((line, path)) = id.strip_prefix("show:").and_then(|s| s.split_once(':')) {
            let path = PathBuf::from(path);
            if let Some(there) = named::app_for(&path) {
                return self.act(Act::Reveal(there), window, cx);
            }
            return match line.parse() {
                Ok(line) if line > 0 => self.act(Act::Line(path, line), window, cx),
                _ => self.act(Act::File(path), window, cx),
            };
        }
        if let Some(path) = id.strip_prefix("enlarge:") {
            return self.act(Act::Enlarge(path.into()), window, cx);
        }
        if let Some(url) = id.strip_prefix("visit:") {
            let outside = !self.prefs.links_here() && !browser::local(url);
            if outside || self.browser.is_none() && browser::find().is_none() {
                return cx.open_url(url);
            }
            return self.act(Act::Visit(url.into()), window, cx);
        }
        let act = match id {
            "search" => Act::Pick(Kinds::Everything),
            "new" => Act::New,
            "close" if self.grid.many() && !self.home && self.settings.is_none() => {
                Act::Leave(self.at)
            }
            "close" => Act::CloseTab(self.front()),
            "next-tab" | "previous-tab" => {
                let tabs = self.tabs_shown();
                let front = self.front();
                let Some(at) = tabs.iter().position(|k| *k == front) else {
                    return;
                };
                let by = if id == "next-tab" { 1 } else { tabs.len() - 1 };
                Act::Show(tabs[(at + by) % tabs.len()])
            }
            _ if id.starts_with("tab-") => {
                let at = id[4..].parse::<usize>().unwrap_or(1) - 1;
                let tabs = self.tabs_shown();
                let last = tabs.len().saturating_sub(1);
                let Some(key) = tabs.get(if at == 8 { last } else { at }) else {
                    return;
                };
                Act::Show(*key)
            }
            "folder" => Act::Pick(Kinds::Folders),
            "editor" => Act::Edit(self.conv().cwd.clone()),
            "model" => Act::Pick(Kinds::Models),
            "effort" if !self.tunes(self.conv()) => {
                let said = match self.cataloguing {
                    true => "Models are still loading.",
                    false => "This model has no effort or speed setting.",
                };
                return window.push_notification(Notification::new().message(said), cx);
            }
            "effort" => Act::Pick(Kinds::Efforts),
            "accounts" => Act::Pick(Kinds::Accounts),
            "spend" => Act::Tab(Tab::Spend),
            "theme" => Act::Pick(Kinds::Themes),
            "start" => return self.start(window, cx),
            "inbox" => Act::Home,
            "main" => Act::Main,
            "split" => Act::Split(Way::Right),
            "split-down" => Act::Split(Way::Down),
            "changes" => Act::Pane("changes"),
            "live" => Act::Pane("live"),
            "browser" => Act::Pane("browser"),
            "jobs" => Act::Pane("jobs"),
            "add-folder" => Act::Pick(Kinds::Extra),
            "move-chat" if !self.home && self.settings.is_none() => Act::Pick(Kinds::Move),
            "setup" => return self.ask_setup(self.conv().cwd.clone(), window, cx),
            "usage" => {
                self.detail = self.conv().usage.known().then_some(self.at);
                return cx.notify();
            }
            "limits" => {
                self.settings = None;
                self.show_limits(self.at, cx);
                return cx.notify();
            }
            "sidebar" => Act::Sidebar,
            "settings" => Act::Settings,
            "next" => return self.step_session(1, window, cx),
            "previous" => return self.step_session(-1, window, cx),
            "stop" if self.conv().running => Act::Stop,
            "stop" if self.stop_subagent(window, cx) => return,
            "subagents" if self.subagent_choices().is_empty() => {
                let said = Notification::new().message("This chat has no subagents.");
                return window.push_notification(said, cx);
            }
            "subagents" => Act::Pick(Kinds::Subagents),
            "background" if !self.home && self.conv().waits() => Act::Background,
            "stop" if self.stoppable_elsewhere(self.at) => Act::Stop,
            "stop" if self.working_elsewhere(self.at) => {
                self.refuse(self.conv().key, "Stop it", window, cx);
                return;
            }
            "steps" if !self.home && self.settings.is_none() => {
                if let Some(row) = self.last_steps() {
                    self.toggle(self.at, row, cx);
                    let talk = &self.talks[self.at];
                    if let Some(ix) = talk.rows.iter().position(|r| *r == row) {
                        talk.list.scroll_to_reveal_item(ix);
                    }
                }
                return;
            }
            "terminal" if self.settings.is_none() => {
                return self.toggle_terminal(window, cx);
            }
            "history" if (!self.home || self.boxed) && self.settings.is_none() => {
                Act::Pick(Kinds::History)
            }
            "stash" if (!self.home || self.boxed) && self.settings.is_none() => {
                return self.stash(window, cx);
            }
            "stashed" if (!self.home || self.boxed) && self.settings.is_none() => {
                Act::Pick(Kinds::Stash)
            }
            "find" if !self.home && self.settings.is_none() => {
                return self.find_open(window, cx);
            }
            "find-next" if !self.home && self.settings.is_none() => {
                return self.find_move(1, window, cx);
            }
            "find-previous" if !self.home && self.settings.is_none() => {
                return self.find_move(-1, window, cx);
            }
            "retry" | "compact" if !self.home && self.settings.is_none() => Act::Slash(id.into()),
            "next-turn" | "previous-turn" if !self.home && self.settings.is_none() => {
                let Some(turn) = self.turn_beside(id == "next-turn", false) else {
                    return;
                };
                Act::Jump(turn)
            }
            "fold-steps" if !self.home && self.settings.is_none() => {
                return self.toggle_all_steps(cx);
            }
            "copy-chat" | "export-chat" | "fork-chat" if !self.home && self.settings.is_none() => {
                let job = match id {
                    "copy-chat" => Errand::Copy,
                    "export-chat" => Errand::Export,
                    _ => Errand::Fork,
                };
                let Some(session) = self.conv().session.clone() else {
                    return complain("There is nothing in this chat yet.".into(), window, cx);
                };
                Act::Aside(job, session)
            }
            "undo" if !self.home && self.settings.is_none() => Act::Pick(Kinds::Undo),
            "project-rules" => return self.open_rules(window, cx),
            "system-prompt" if remote::far(&self.conv().cwd) => {
                return complain(remote::NOT_YET.into(), window, cx);
            }
            "system-prompt" => Act::File(prefs::gray_home().join("AGENTS.md")),
            "zoom-in" => return self.zoom(10., window, cx),
            "zoom-out" => return self.zoom(-10., window, cx),
            "zoom-reset" => Act::Set(vec!["zoom"], None),
            "full-screen" => return window.toggle_fullscreen(),
            "zen" => Act::Zen,
            "reopen" => {
                let known = |id: &String| self.sessions.iter().any(|s| s.id == *id);
                let Some(at) = self.closed.iter().rposition(known) else {
                    return;
                };
                Act::Tabbed(self.closed.remove(at))
            }
            "update" => return self.update_gray(window, cx),
            "restart" => {
                if let Some(said) = self.losable() {
                    return window.push_notification(Notification::new().message(said), cx);
                }
                return self.restart(window, cx);
            }
            "quit" => return cx.quit(),
            _ if id.starts_with("plugin.") => return self.start_job(id, self.at, None, window, cx),
            _ => return,
        };
        self.act(act, window, cx);
    }

    fn zoom(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let to = (self.prefs.zoom() + by).clamp(ZOOM.0, ZOOM.1);
        self.act(Act::Set(vec!["zoom"], Some(prefs::number(to))), window, cx)
    }

    fn last_steps(&self) -> Option<Row> {
        let talk = &self.talks[self.at];
        let turns = &self.conv().turns;
        let last = turns.len().checked_sub(1)?;
        let row = Row::Head(last);
        (turns[last].foldable(self.prefs.steps()) && talk.rows.contains(&row)).then_some(row)
    }

    fn turn_start(&self, t: usize) -> Option<usize> {
        let rows = &self.talks[self.at].rows;
        let first = rows.iter().position(|row| *row == Row::Item(t, 0));
        first.or_else(|| {
            rows.iter().position(|row| match row {
                Row::Head(at) | Row::Foot(at) | Row::Group(at, _) | Row::Item(at, _) => *at == t,
            })
        })
    }

    pub fn scroll_row(&mut self, item_ix: usize) {
        let talk = &mut self.talks[self.at];
        talk.place = None;
        talk.list.pause_following_tail();
        talk.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }

    pub fn turn_beside(&self, next: bool, prompts: bool) -> Option<usize> {
        let top = self.talks[self.at].list.logical_scroll_top();
        let turns = &self.conv().turns;
        let mut starts = (0..turns.len())
            .filter(|t| !prompts || turns[*t].prompt().is_some())
            .filter_map(|t| self.turn_start(t).map(|ix| (t, ix)));
        let found = match next {
            true => starts.find(|(_, ix)| *ix > top.item_ix),
            false => starts.rfind(|(_, ix)| {
                *ix < top.item_ix || *ix == top.item_ix && top.offset_in_item > px(0.)
            }),
        };
        found.map(|(t, _)| t)
    }

    fn toggle_all_steps(&mut self, cx: &mut Context<Self>) {
        let steps = self.prefs.steps();
        let side = self.at;
        let turns = &mut self.conv_mut().turns;
        let open = turns.iter().filter(|t| t.foldable(steps)).any(|turn| {
            let folded = !turn.running && !turn.opened(steps);
            folded || !turn.groups(steps).iter().all(|g| turn.spread(g, steps))
        });
        for turn in turns.iter_mut().filter(|t| t.foldable(steps)) {
            if !turn.running {
                turn.open = Some(open);
                if open && turn.only_thought() {
                    for item in &mut turn.items {
                        item.open = Some(true);
                    }
                }
            }
            for group in turn.groups(steps) {
                turn.items[group[0]].spread = Some(open);
            }
        }
        self.settle(side, cx);
    }

    fn record(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.recording.clone() else {
            return self.stop_picked(key, cx);
        };
        let held = key.modifiers;
        let bare = !held.control && !held.alt && !held.platform;
        let function = key
            .key
            .strip_prefix('f')
            .is_some_and(|n| n.parse::<u8>().is_ok());
        let clears = matches!(key.key.as_str(), "backspace" | "delete");
        if bare && key.key == "escape" {
            self.recording = None;
            self.sync(cx);
        } else if bare && clears {
            self.recording = None;
            let value = (!id.starts_with('/')).then_some(Value::Null);
            self.save(&["keys", &id], value, window, cx);
        } else if !bare || function {
            self.bind(&id, key, window, cx);
        }
        true
    }

    fn bind(&mut self, id: &str, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let same = |keys: &str| {
            prefs::strokes(keys)
                .is_some_and(|s| s[0].key == key.key && s[0].modifiers == key.modifiers)
        };
        let shown = prefs::label(&key.unparse());
        if EDITING.iter().any(|keys| same(keys)) {
            return complain(format!("{shown} is used for editing text."), window, cx);
        }
        let shortcuts = self.prefs.shortcuts();
        let taken = |s: &&Shortcut| s.id != id && s.keys.as_deref().is_some_and(same);
        if let Some(other) = shortcuts.iter().find(taken) {
            let title = &other.title;
            return complain(format!("{shown} is already used by {title}."), window, cx);
        }
        self.recording = None;
        let usual = COMMANDS.iter().any(|c| c.id == id && same(c.keys));
        let value = (!usual).then(|| json!(key.unparse()));
        self.save(&["keys", id], value, window, cx);
    }

    fn update_gray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            let said =
                "The newest Gray is downloading in your browser. Unzip it and replace the app.";
            window.push_notification(Notification::new().message(said), cx);
            return cx.open_url(&update::zip());
        }
        if !self.busy.insert("update".into()) {
            return;
        }
        window.push_notification(Notification::new().message("Updating Gray."), cx);
        cx.notify();
        let before = self.programs.clone();
        let task = cx.background_executor().spawn(async { update::run() });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy.remove("update");
                cx.notify();
                let after = match done {
                    Ok(after) => after,
                    Err(e) => return complain(e, window, cx),
                };
                if after == before {
                    let said = Notification::new().message("Gray is up to date.");
                    return window.push_notification(said, cx);
                }
                let cli_changed = after.cli.is_some() && after.cli != before.cli;
                let gui_changed = after.gui.is_some() && after.gui != before.gui;
                this.programs = after.clone();
                this.rebuilt = after;
                if cli_changed {
                    this.mark_local_stale(window, cx);
                }
                if gui_changed {
                    this.gui_update_pending = true;
                    if !this.maybe_auto_restart(window, cx) {
                        this.offer_restart("Gray was updated.", window, cx);
                    }
                } else {
                    let said = Notification::new().message("Gray was updated.");
                    window.push_notification(said, cx);
                }
            });
        })
        .detach();
    }

    fn offer_restart(&self, said: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let said = Notification::new().message(said).action(move |_, _, _| {
            let me = me.clone();
            Button::new("restart")
                .label("Restart")
                .on_click(move |_, window, cx| {
                    let _ = me.update(cx, |this, cx| this.run("restart", window, cx));
                })
        });
        window.push_notification(said, cx);
    }

    fn change_plugin(
        &mut self,
        verb: &'static str,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(name.clone()) {
            return;
        }
        self.confirm = None;
        cx.notify();
        let target = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { plugins::change(verb, &target) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy.remove(&name);
                let added = done.is_ok() && matches!(verb, "install" | "update");
                match done {
                    Ok(()) => this.renew(window, cx),
                    Err(e) => complain(e, window, cx),
                }
                this.reload(window, cx);
                this.load_parts(&name, window, cx);
                let asks = |p: &plugins::Plugin| p.name == name && !p.asks.is_empty();
                if added && this.plugins.iter().any(asks) {
                    this.confirm = Some(("capabilities", name));
                }
            });
        })
        .detach();
    }

    fn load_parts(&self, of: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((plugin, _)) = of.split_once('/') else {
            return;
        };
        let plugin = plugin.to_string();
        let target = plugin.clone();
        let task = cx
            .background_executor()
            .spawn(async move { plugins::parts(&target) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match said {
                    Ok(parts) => {
                        this.parts.insert(plugin, parts);
                    }
                    Err(e) => complain(e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for conv in &mut self.convs {
            if conv.engine.is_some() && !remote::far(&conv.cwd) {
                conv.stale = true;
            }
        }
        self.recycle_stale(window, cx);
        self.load_catalog(cx);
    }

    pub fn sync(&mut self, cx: &mut Context<Self>) {
        if self.swap_catalog() {
            self.load_catalog(cx);
        }
        let steps = self.prefs.steps();
        for side in 0..self.talks.len() {
            let rows = match self.known(self.talks[side].key) {
                Some(conv) => model::rows(&conv.turns, steps),
                None => Vec::new(),
            };
            let talk = &mut self.talks[side];
            if rows != talk.rows {
                let head = rows
                    .iter()
                    .zip(&talk.rows)
                    .take_while(|(a, b)| a == b)
                    .count();
                let tail = rows[head..]
                    .iter()
                    .rev()
                    .zip(talk.rows[head..].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                let (list, end) = (&talk.list, talk.rows.len() - tail);
                follow::keep_place(list, &talk.rows, &rows, || {
                    list.splice(head..end, rows.len() - tail - head)
                });
                talk.rows = rows;
            }
            if talk.list.is_following_tail()
                || talk.list.is_scrolled_to_end() != Some(false)
                || talk.rows.len() < talk.seen
            {
                talk.seen = talk.rows.len();
            }
            let key = talk.key;
            if self.seen(key)
                && let Some(id) = self.known(key).and_then(|c| c.session.clone())
                && self.unread.remove(&id)
            {
                self.keep(cx);
            }
        }
        self.find_again(cx);
        let empty = self.inbox().is_empty();
        let typed = !self.typed_in(0, cx).trim().is_empty();
        self.boxed = self.pages.open.is_none() && (empty || self.boxed && typed);
        self.home &= !self.boxed || self.conv_at(0).blank();
        self.snapshot(cx);
        cx.notify();
    }

    pub fn leave(&mut self, side: usize) {
        let talk = &self.talks[side];
        let Some(slot) = self.known(talk.key).map(Conv::slot) else {
            return;
        };
        if talk.rows.is_empty() || talk.place.is_some() {
            return;
        }
        let top = talk.list.logical_scroll_top();
        let ended = talk.list.is_following_tail() || talk.list.is_scrolled_to_end() == Some(true);
        match talk.rows.get(top.item_ix).filter(|_| !ended) {
            Some(row) => self.places.insert(slot, (*row, top.offset_in_item)),
            None => self.places.remove(&slot),
        };
    }

    pub fn arrive(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &self.talks[side];
        let key = talk.key;
        let place = self
            .known(key)
            .and_then(|c| self.places.get(&c.slot()))
            .and_then(|(row, offset)| {
                Some(ListOffset {
                    item_ix: talk.rows.iter().position(|r| r == row)?,
                    offset_in_item: *offset,
                })
            });
        let talk = &mut self.talks[side];
        talk.place = place;
        talk.list.reset(talk.rows.len());
        talk.list.set_follow_mode(FollowMode::Tail);
        let Some(place) = place else {
            talk.list.scroll_to_end();
            return;
        };
        talk.list.scroll_to(place);
        cx.spawn(async move |this, cx| {
            let mut steady = 0;
            for _ in 0..24 {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                let held = this.update(cx, |this, cx| {
                    let talk = &this.talks[side];
                    if talk.key != key || talk.place.is_none() {
                        return false;
                    }
                    let top = talk.list.logical_scroll_top();
                    let tall = talk
                        .list
                        .bounds_for_item(place.item_ix)
                        .is_some_and(|b| b.size.height > place.offset_in_item);
                    if top.item_ix != place.item_ix || top.offset_in_item != place.offset_in_item {
                        steady = 0;
                        talk.list.scroll_to(place);
                        cx.notify();
                    } else if tall {
                        steady += 1;
                    }
                    steady < 3
                });
                if !matches!(held, Ok(true)) {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| {
                if this.talks[side].key == key {
                    this.talks[side].place = None;
                }
            });
        })
        .detach();
    }

    pub fn spare(&self, key: usize) -> bool {
        self.known(key).is_some_and(|c| {
            c.blank()
                && c.bare()
                && c.drawer.is_none()
                && self.making != Some(c.key)
                && self.draft(&c.slot()).is_empty()
        })
    }

    pub fn show(&mut self, side: usize, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let staying = std::mem::take(&mut self.staying);
        if side == 0 && !staying && self.regroup(key, window, cx) {
            return;
        }
        self.unpark(key);
        self.keys += 1;
        let used = self.keys;
        self.at = side;
        if side == 0 {
            self.home = false;
            self.keep_note(cx);
            self.changes = None;
            self.stats = (0, 0);
        }
        self.leave(side);
        let before = std::mem::replace(&mut self.talks[side].key, key);
        if before != key && before != 0 {
            self.switched[side] = Some(Instant::now());
        }
        let apart = std::mem::take(&mut self.apart);
        let swap = std::mem::take(&mut self.swap);
        if side == 0 {
            let spare = self.spare(before);
            let at = self.tabs.iter().position(|k| *k == before && before != key);
            match (self.tabs.contains(&key), at) {
                (false, Some(at)) if !apart && (spare || swap) => self.tabs[at] = key,
                (false, _) => self.tabs.push(key),
                (true, Some(at)) if swap && spare => {
                    self.tabs.remove(at);
                }
                _ => {}
            }
        }
        if side == 0 {
            for stray in self.stray_subagents() {
                self.vacate(stray);
            }
            self.at = 0;
        }
        let conv = self.conv_mut();
        conv.used = used;
        let slot = conv.slot();
        let draft = self.draft(&slot).to_string();
        let shown = self.talks.each_ref().map(|t| t.key);
        let drafts = &self.drafts;
        let tabs = &self.tabs;
        let parked = &self.parked;
        self.convs.retain(|c| {
            shown.contains(&c.key)
                || parked.iter().any(|p| p.holds(c.key))
                || tabs.contains(&c.key)
                || c.engine.is_some()
                || !c.bare()
                || !c.queued.is_empty()
                || c.creating
                || c.drawer.is_some()
                || c.session.is_some() && drafts.contains_key(&c.slot())
        });
        self.picker = None;
        self.settings = None;
        self.recording = None;
        let steps = self.prefs.steps();
        let conv = self.conv();
        let rows = model::rows(&conv.turns, steps);
        let talk = &mut self.talks[side];
        talk.rows = rows;
        talk.slack = px(0.);
        self.arrive(side, cx);
        let talk = &mut self.talks[side];
        talk.composer.update(cx, |c, cx| {
            let end = draft.len();
            c.set_value(draft, window, cx);
            c.set_selected_range(end..end, cx);
        });
        self.refocus(window, cx);
        if let Some(id) = self.conv_at(0).session.clone()
            && let Some(title) = live::title(&id)
        {
            self.titles.insert(id, title);
        }
        window.set_window_title(&self.title_of(self.conv_at(0)));
        self.refresh_changes(cx);
        self.settle_code(self.conv().key, window);
        self.save_window(cx);
        self.sync(cx);
    }

    pub fn show_new(
        &mut self,
        side: usize,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keys += 1;
        let key = self.keys;
        let usual = self.usual.get(&remote::machine(&cwd));
        let usual = usual.cloned().unwrap_or_default();
        let mut twin = 0;
        while (self.convs.iter()).any(|c| c.blank() && c.cwd == cwd && c.twin == twin) {
            twin += 1;
        }
        let isolate = self.prefs.flag(&["isolate"], false) && worktree::of(&cwd).is_none();
        let mut usage = Usage::default();
        usage.read(&usual);
        self.convs.push(Conv {
            key,
            cwd,
            model: text_of(&usual, "model"),
            provider: text_of(&usual, "provider_id"),
            limits: text_of(&usual, "limits_key"),
            effort: text_of(&usual, "effort"),
            fast: usual["fast"] == true,
            composite: usual["composite"].clone(),
            usage,
            twin,
            isolate,
            fresh: true,
            ..Conv::default()
        });
        self.show(side, key, window, cx);
        self.reread(key, cx);
    }

    pub fn open_blank(
        &mut self,
        side: usize,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = reading_dir(&worktree::project_of(&cwd));
        let blank = self
            .convs
            .iter()
            .filter(|c| self.making != Some(c.key))
            .find(|c| c.blank() && c.cwd == cwd && self.side_of(c.key).is_none_or(|s| s == side))
            .map(|c| c.key);
        match blank {
            Some(key) => self.show(side, key, window, cx),
            None => self.show_new(side, cwd, window, cx),
        }
    }

    pub fn slot_tab(
        &mut self,
        carried: &Carried,
        before: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.carrying = false;
        let Some(key) = carried.key else {
            if let Some(id) = carried.session.clone() {
                self.act(Act::Tabbed(id), window, cx);
            }
            return;
        };
        let place = |key| self.tabs.iter().position(|k| *k == key);
        if let (Some(from), Some(to)) = (place(key), place(before)) {
            let key = self.tabs.remove(from);
            self.tabs.insert(to, key);
            self.save_window(cx);
            cx.notify();
        }
    }

    fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox().is_empty() {
            return flash::show("Nothing new in Activity", cx);
        }
        self.at = 0;
        self.home = true;
        self.pages.open = None;
        self.settings = None;
        self.boxed = false;
        self.refocus(window, cx);
        window.set_window_title("Gray");
    }

    pub fn show_session(
        &mut self,
        side: usize,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.of_session(id).map(|c| c.key) {
            if let Some(shown) = self.side_of(key).filter(|s| *s != side) {
                self.home = false;
                self.settings = None;
                self.at = shown;
                self.refocus(window, cx);
                return;
            }
            self.show(side, key, window, cx);
            self.reread(key, cx);
            return;
        }
        let Some(cwd) = self
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.cwd.clone())
            .or_else(|| live::folder(id))
        else {
            return;
        };
        self.show_saved(side, id, cwd, window, cx);
    }

    pub fn show_saved(
        &mut self,
        side: usize,
        id: &str,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.of_session(id).is_some() {
            return self.show_session(side, id, window, cx);
        }
        let key = self.token();
        self.convs.push(Conv {
            key,
            cwd,
            session: Some(id.to_string()),
            loading: true,
            ..Conv::default()
        });
        self.show(side, key, window, cx);
        self.reread(key, cx);
    }

    fn came_back(&mut self, away_secs: u64) {
        for key in self.talks.each_ref().map(|t| t.key) {
            if self.known(key).is_some_and(|c| self.subagent(c).is_some()) {
                continue;
            }
            if let Some(conv) = self.by_key(key).filter(|c| c.ready && !c.running) {
                conv.post(
                    "returned",
                    json!({"type": "returned", "away_secs": away_secs}),
                );
            }
        }
    }

    pub fn reread(&mut self, key: usize, cx: &mut Context<Self>) {
        let reading = self.token();
        let began = Instant::now();
        let (far, dir, session, sight, queued_empty) = {
            let Some(conv) = self.by_key(key).filter(|c| c.engine.is_none()) else {
                return;
            };
            if remote::far(&conv.cwd) && conv.session.is_some() {
                return self.join_chat(key, cx);
            }
            conv.reading = reading;
            let dir = reading_dir(&conv.cwd);
            let session = conv.session.clone();
            let sight = session.as_deref().map(live::sight);
            conv.sight = sight.clone();
            (
                remote::far(&conv.cwd),
                dir,
                session,
                sight,
                conv.queued.is_empty(),
            )
        };
        if let Some((id, sight)) = session.as_ref().zip(sight) {
            self.see(id, sight.working, cx);
        }
        let no_sub = self
            .known(key)
            .is_some_and(|conv| self.subagent(conv).is_none());
        let joinable = session.is_some()
            && !far
            && crate::engine::lasting()
            && queued_empty
            && no_sub
            && self.side_of(key).is_some();
        let request = match &session {
            Some(id) => json!({"type": "history", "session": id}),
            None => json!({"type": "status"}),
        };
        let task = cx.background_executor().spawn(async move {
            let held = match joinable {
                true => remote::held(),
                false => Vec::new(),
            };
            (held, query(&dir, &[request]))
        });
        cx.spawn(async move |this, cx| {
            let (held, answer) = task.await;
            let _ = this.update(cx, |this, cx| {
                let side = this.side_of(key);
                let working = session.as_ref().and_then(|id| this.open_elsewhere(id));
                let sub = this.known(key).and_then(|c| this.subagent(c)).cloned();
                let Some(conv) = this.by_key(key).filter(|c| c.reading == reading) else {
                    return;
                };
                conv.reading = 0;
                conv.rest = Some(follow::rest_after(began.elapsed()));
                if conv.engine.is_some() {
                    return;
                }
                let first = std::mem::take(&mut conv.loading);
                if first
                    && conv.session.is_some()
                    && conv.session == session
                    && conv.queued.is_empty()
                    && sub.is_none()
                    && side.is_some()
                    && conv
                        .session
                        .as_ref()
                        .is_some_and(|id| held.iter().any(|(known, _)| known == id))
                {
                    this.join_chat(key, cx);
                    return;
                }
                let mut unconfigured = None;
                let mut usual = None;
                let machine = remote::machine(&conv.cwd);
                let reached = answer.is_ok();
                match answer {
                    Ok((hello, answers)) => {
                        conv.greet(&hello);
                        usual = Some(hello.clone());
                        let here = !remote::far(&conv.cwd);
                        unconfigured = hello["unconfigured"].as_bool().filter(|_| here);
                        if first || std::mem::take(&mut conv.misread) {
                            conv.trouble = None;
                        }
                        if session.is_some() {
                            conv.account = answers[0]["account"].clone();
                            if let Some(model) =
                                answers[0]["model"].as_str().filter(|m| !m.is_empty())
                            {
                                let provider = text_of(&answers[0], "provider_id");
                                let differs = conv.model != model || conv.provider != provider;
                                if answers[0]
                                    .as_object()
                                    .is_some_and(|r| r.contains_key("composite"))
                                {
                                    let composite = answers[0]["composite"].clone();
                                    if composite.is_object() || composite.is_null() {
                                        conv.composite = composite;
                                    }
                                } else if differs {
                                    conv.composite = Value::Null;
                                }
                                conv.model = model.to_string();
                                conv.provider = provider;
                                conv.limits = text_of(&answers[0], "limits_key");
                                conv.effort = text_of(&answers[0], "effort");
                                conv.fast = answers[0]["fast"] == true;
                            }
                            if let Some(sub) = &sub {
                                sub.dress(conv);
                            }
                            match answers[0]["items"].as_array() {
                                Some(items) => {
                                    if let Some(end) =
                                        items.iter().rfind(|i| i["usage"].is_object())
                                    {
                                        conv.usage.look(&end["usage"]);
                                    }
                                    conv.usage.saved(&answers[0]);
                                    let mut turns = model::from_history(items);
                                    crate::limits::restore(conv.session.as_deref(), &mut turns);
                                    crate::edited::restore(conv.session.as_deref(), &mut turns);
                                    conv.bookmarks =
                                        crate::bookmarks::load(conv.session.as_deref());
                                    if working == Some(true) {
                                        follow::resume(&mut turns, items);
                                    }
                                    for (new, old) in turns.iter_mut().zip(&mut conv.turns) {
                                        new.open = old.open;
                                        if old.changed.is_some() {
                                            new.changed = old.changed;
                                            new.edited = std::mem::take(&mut old.edited);
                                        }
                                        for (a, b) in new.items.iter_mut().zip(&old.items) {
                                            a.open = b.open;
                                            a.spread = b.spread;
                                            a.whole = b.whole;
                                        }
                                    }
                                    model::still(&mut turns);
                                    conv.turns = turns;
                                    conv.lane = Some(Lane::of(conv));
                                }
                                None => {
                                    conv.trouble = Some(text_of(&answers[0], "error"));
                                    conv.misread = true;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        conv.trouble = Some(e);
                        conv.misread = true;
                    }
                }
                if let Some(value) = unconfigured {
                    this.unconfigured = value;
                }
                if let Some(hello) = usual {
                    this.usual.insert(machine, hello);
                }
                this.sync(cx);
                if reached && side == Some(this.at) && this.machines.unlisted.is_some() {
                    this.load_catalog(cx);
                }
                if let Some(side) = side.filter(|_| first) {
                    this.arrive(side, cx);
                }
            });
        })
        .detach();
    }

    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        if self.listing {
            self.list_again = true;
            return;
        }
        self.listing = true;
        let task = cx.background_executor().spawn(async move {
            query(
                &home(),
                &[json!({"type": "list_sessions", "all": true, "limit": NEWEST})],
            )
        });
        cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |this, cx| {
                this.listing = false;
                if let Ok((_, answers)) = answer {
                    let newest: Vec<&Value> = answers[0]["sessions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .collect();
                    let at = |s: &Value| s["last_message_at"].as_u64().unwrap_or_default();
                    let oldest = newest.last().map_or(0, |s| at(s));
                    let older = this.older.iter().flatten().filter(|s| at(s) < oldest);
                    this.sessions = newest
                        .iter()
                        .copied()
                        .chain(older)
                        .map(|s| Session {
                            id: text_of(s, "id"),
                            cwd: text_of(s, "cwd").into(),
                            title: ["title", "first_user_text", "last_user_text"]
                                .iter()
                                .filter_map(|k| {
                                    s[*k].as_str()?.lines().find(|l| !l.trim().is_empty())
                                })
                                .map(|l| l.trim().to_string())
                                .next()
                                .unwrap_or_else(|| "Untitled".into()),
                            model: text_of(s, "model"),
                            at: s["last_message_at"].as_u64().unwrap_or_default(),
                            cut: cut_off(s),
                        })
                        .collect();
                    this.merge_machines();
                    let warm: Vec<String> = this
                        .sessions
                        .iter()
                        .take(15)
                        .map(|s| s.id.clone())
                        .collect();
                    this.warm_previews(warm, cx);
                    if let Some(wanted) = &mut this.resume {
                        let known = |id: &String| this.sessions.iter().any(|s| s.id == *id);
                        let newest = this.sessions.first().map(|s| s.id.clone());
                        *wanted = wanted.take().filter(known).or(newest);
                    }
                }
                if std::mem::take(&mut this.list_again) {
                    this.refresh_sessions(cx);
                }
                this.sync(cx);
            });
        })
        .detach();
    }

    pub fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.older.is_some() || self.sessions.len() < NEWEST {
            return;
        }
        self.older = Some(Vec::new());
        let task = cx
            .background_executor()
            .spawn(async move { query(&home(), &[json!({"type": "list_sessions", "all": true})]) });
        cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok((_, answers)) = answer {
                    this.older = answers[0]["sessions"].as_array().cloned();
                    this.refresh_sessions(cx);
                }
            });
        })
        .detach();
    }

    pub fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let live = self.needs_live();
        self.load_catalog_mode(live, cx);
    }

    pub fn load_catalog_live(&mut self, cx: &mut Context<Self>) {
        self.load_catalog_mode(true, cx);
    }

    fn load_catalog_mode(&mut self, live: bool, cx: &mut Context<Self>) {
        self.swap_catalog();
        self.machines.unlisted = None;
        let machine = self.machines.catalog_of.clone();
        let dir = reading_dir(&self.conv().cwd);
        self.cataloguing = true;
        if machine.is_some() && self.machines.own.is_null() {
            self.load_own(cx);
        }
        let signing = self.signing.clone();
        let refresh = self.wanted_lane.clone().or_else(|| signing.clone());
        let live = signing.is_some() || live;
        let place = dir.clone();
        let commands = cx
            .background_executor()
            .spawn(async move { query_with_plugins(&place, &[json!({"type": "list_commands"})]) });
        let models = cx.background_executor().spawn(async move {
            let mut asks = vec![match refresh {
                Some(id) => json!({"type": "list_models", "live": true, "provider": id}),
                None => json!({"type": "list_models", "live": live}),
            }];
            if let Some(id) = signing {
                asks.insert(0, json!({"type": "connect", "provider": id}));
            }
            query(&dir, &asks)
        });
        self.catalog_load = Some(cx.spawn(async move |this, cx| {
            let models = models.await;
            let _ = this.update(cx, |this, cx| {
                if this.machines.catalog_of != machine {
                    return;
                }
                this.machines.unlisted = models.as_ref().err().cloned();
                if let Ok((hello, mut answers)) = models {
                    if answers.len() > 1
                        && answers[0]["ok"] == true
                        && answers[0]["needs"].is_null()
                    {
                        this.signing = None;
                        this.wanted_lane = answers[0]["provider"].as_str().map(str::to_string);
                    }
                    if let Some(answer) = answers.last_mut()
                        && answer["ok"] != true
                    {
                        this.machines.unlisted = Some(plainly(text_of(answer, "error")));
                    } else if let Some(answer) = answers.last_mut() {
                        this.catalog = this.keep_models(answer["catalog"].take());
                        if machine.is_none() {
                            this.machines.own = this.catalog.clone();
                        }
                        this.names.take();
                        this.meet(hello["unconfigured"] == true);
                    }
                    if let Some(lane) = this.wanted_lane.take().map(|id| this.lane_key(&id))
                        && let Some(picker) = &mut this.picker
                    {
                        picker.lane = lane;
                    }
                }
                this.refresh_open_picker(cx);
                this.snapshot(cx);
                cx.notify();
            });
            let commands = commands.await;
            let _ = this.update(cx, |this, cx| {
                this.cataloguing = false;
                if this.machines.catalog_of != machine {
                    return;
                }
                if let Ok((_, answers)) = commands {
                    this.apply_commands(&answers[0]);
                }
                this.refresh_open_picker(cx);
                this.snapshot(cx);
                cx.notify();
            });
        }));
    }

    fn apply_commands(&mut self, answer: &Value) {
        const HIDDEN: [&str; 9] = [
            "new", "sessions", "update", "reload", "agentsmd", "help", "qol", "intro", "hotkeys",
        ];
        let rows = answer["commands"].as_array();
        self.sign_ins = rows
            .into_iter()
            .flatten()
            .filter(|c| c["sign_in"] == true)
            .map(|c| text_of(c, "name"))
            .collect();
        self.commands = rows
            .into_iter()
            .flatten()
            .filter(|c| c["source"] == "plugin" || c["surface"] == "text")
            .map(|c| (text_of(c, "name"), text_of(c, "description")))
            .filter(|(name, _)| !HIDDEN.contains(&name.as_str()))
            .collect();
        const NO_ARGS: [&str; 8] = [
            "btw", "sessions", "resume", "machines", "machine", "remote", "agentsmd", "sys",
        ];
        let mut arg_map: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for c in rows.into_iter().flatten() {
            let name = text_of(c, "name").to_lowercase();
            if name.is_empty() || NO_ARGS.contains(&name.as_str()) {
                continue;
            }
            let args: Vec<(String, String)> = c["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    let arg = a["arg"].as_str()?.trim();
                    (!arg.is_empty()).then(|| (arg.to_string(), text_of(a, "description")))
                })
                .collect();
            if args.is_empty() {
                continue;
            }
            arg_map.insert(name, args.clone());
            for alias in c["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let key = alias.to_lowercase();
                if !key.is_empty() {
                    arg_map.entry(key).or_insert_with(|| args.clone());
                }
            }
        }
        self.command_args = arg_map;
    }

    pub fn refresh_open_picker(&mut self, cx: &mut Context<Self>) {
        if let Some((kind, slash_cmd)) = self.picker.as_ref().map(|p| (p.kind, p.slash_cmd.clone()))
        {
            let all = match kind {
                Kinds::Slash => self.slash_choices(slash_cmd.as_deref()),
                _ => self.choices(kind, cx),
            };
            let mut held = None;
            if let Some(picker) = &mut self.picker {
                picker.all = all;
                held = picker.shown.get(picker.at).map(|c| c.title.clone());
            }
            self.filter(cx);
            if let Some(picker) = &mut self.picker
                && let Some(at) = picker
                    .shown
                    .iter()
                    .position(|c| Some(&c.title) == held.as_ref())
            {
                picker.at = at;
                picker.scroll.scroll_to_item(picker.row());
            }
            return;
        }
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        if let Some((Some(cmd), arg)) = slash::input(&value, cursor)
            && self.dismissed != value
            && self.has_slash_args(&cmd, &arg)
        {
            self.picker = Some(Picker {
                retry_turn: None,
                kind: Kinds::Slash,
                slash_cmd: Some(cmd.clone()),
                all: self.slash_choices(Some(&cmd)),
                shown: Vec::new(),
                at: 0,
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
            self.narrow(&arg, cx);
        }
    }

    fn has_slash_args(&self, cmd: &str, arg: &str) -> bool {
        let Some(args) = self.command_args.get(cmd) else {
            return false;
        };
        if args.is_empty() {
            return false;
        }
        if !arg.contains(char::is_whitespace) {
            return true;
        }
        let lower = arg.to_lowercase();
        args.iter()
            .any(|(a, _)| a.to_lowercase().starts_with(&lower))
    }

    fn load_commands(&mut self, cx: &mut Context<Self>) {
        let machine = self.machines.catalog_of.clone();
        let dir = reading_dir(&self.conv().cwd);
        let task = cx
            .background_executor()
            .spawn(async move { query_with_plugins(&dir, &[json!({"type": "list_commands"})]) });
        cx.spawn(async move |this, cx| {
            let commands = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.machines.catalog_of != machine {
                    return;
                }
                if let Ok((_, answers)) = commands {
                    this.apply_commands(&answers[0]);
                    this.refresh_open_picker(cx);
                    this.snapshot(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn token(&mut self) -> usize {
        self.keys += 1;
        self.keys
    }

    pub fn ensure_engine(
        &mut self,
        key: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut idle: Vec<(usize, usize)> = self
            .convs
            .iter()
            .filter(|c| c.engine.is_some() && !c.running && !c.worked && c.key != key)
            .filter(|c| self.side_of(c.key).is_none())
            .filter(|c| c.ready && !c.near() && Self::can_recycle(c))
            .map(|c| (c.used, c.key))
            .collect();
        idle.sort();
        let excess = (idle.len() + 1).saturating_sub(LIVE_ENGINES);
        for (_, old) in idle.into_iter().take(excess) {
            if let Some(conv) = self.by_key(old) {
                conv.release();
            }
        }
        self.keys += 1;
        let generation = self.keys;
        let Some(conv) = self.by_key(key) else {
            return false;
        };
        if conv.stale && Self::can_recycle(conv) {
            if conv.near() {
                conv.stale = !conv.engine.as_ref().is_some_and(Engine::renew);
                return true;
            }
            conv.release();
        }
        if conv.engine.is_some() {
            return true;
        }
        let (engine, rx) = match Engine::open(&conv.cwd, conv.session.as_deref()) {
            Ok(started) => started,
            Err(e) => {
                conv.trouble = Some(e);
                return false;
            }
        };
        conv.engine = Some(engine);
        conv.ready = false;
        conv.generation = generation;
        conv.trouble = None;
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    for msg in batch {
                        this.receive(key, generation, msg, window, cx);
                    }
                    this.sync(cx);
                    this.seen(key)
                });
                let pause = match alive {
                    Ok(true) => 16,
                    Ok(false) => 200,
                    Err(_) => break,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(pause))
                    .await;
            }
        })
        .detach();
        true
    }

    pub fn send(
        &mut self,
        key: usize,
        kind: &'static str,
        row: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ensure_engine(key, window, cx) {
            return false;
        }
        if let Some(conv) = self.by_key(key) {
            if conv.ready {
                conv.post(kind, row);
            } else {
                conv.outbox.push((kind, row));
            }
        }
        true
    }

    fn receive(
        &mut self,
        key: usize,
        generation: usize,
        msg: EngineMsg,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_of(key);
        let seen = self.seen(key);
        let Some(conv) = self.by_key(key).filter(|c| c.generation == generation) else {
            return;
        };
        let row = match msg {
            EngineMsg::Died(reason) => {
                let reason = match reason.is_empty() {
                    true => "Gray stopped unexpectedly".into(),
                    false => reason,
                };
                return self.lost(key, reason, window, cx);
            }
            EngineMsg::Link(away) => {
                conv.loading &= away.is_none();
                conv.away = away;
                return;
            }
            EngineMsg::Row(row) => row,
        };
        if self.heard_far(key, &row, cx) {
            return;
        }
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let kind = row["type"].as_str().unwrap_or_default().to_string();
        let id = row["session_id"].as_str();
        if kind == "hello" {
            if conv.session.is_some() && conv.session.as_deref() != id {
                let reason = conv
                    .trouble
                    .take()
                    .unwrap_or_else(|| "This chat could not be opened".into());
                return self.lost(key, reason, window, cx);
            }
            conv.greet(&row);
            conv.ready = true;
            conv.trouble = None;
            for (kind, row) in std::mem::take(&mut conv.outbox) {
                conv.post(kind, row);
            }
            self.unconfigured = row["unconfigured"].as_bool().unwrap_or(false);
            return;
        }
        if !conv.ready {
            if kind == "say" {
                conv.trouble = Some(text_of(&row, "text"));
            }
            return;
        }
        if self.overheard(key, &row, window, cx) {
            return;
        }
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let mut relist = false;
        let mut moves = false;
        let mut writes = false;
        if let Some(id) = id
            && conv.session.as_deref() != Some(id)
        {
            let old = conv.slot();
            conv.session = Some(id.to_string());
            let new = conv.slot();
            relist = true;
            if self.making == Some(key) {
                self.making = None;
                self.main = Some(id.to_string());
                prefs::settle(&main_path(), keep_main_chat(id));
            }
            if old != new
                && let Some(text) = self.drafts.remove(&old)
            {
                self.drafts.insert(new, text);
                self.keep(cx);
            }
            self.save_window(cx);
        }
        let tells = self.prefs.shows("cache_misses");
        let modal = self.command_picker.as_ref().is_some_and(|p| p.key == key)
            || self.command_panel.as_ref().is_some_and(|p| p.key == key);
        if matches!(kind.as_str(), "turn_end" | "tool_result" | "statuses")
            && let Some(session) = self.known(key).and_then(|c| c.session.clone())
        {
            let name = row["name"].as_str().unwrap_or_default();
            self.pages.touch(&session, &kind, name);
        }
        let mut clear_unconfigured = false;
        let mut usual_status = None;
        let Some(conv) = self.by_key(key) else {
            return;
        };
        if !matches!(
            kind.as_str(),
            "statuses" | "notice" | "hello" | "usage" | "cache" | "result" | "ghost"
        ) {
            conv.compacting = None;
            if let Some(turn) = conv.turns.last_mut() {
                turn.compacting = false;
            }
        }
        if matches!(
            kind.as_str(),
            "text" | "thinking" | "tool_start" | "tool_call" | "tool_progress"
        ) && let Some(turn) = conv.turns.last_mut()
        {
            turn.items.pop_if(|i| {
                matches!(&i.kind, Kind::Notice { level: Level::Warn, text } if text.starts_with("Retrying (attempt"))
            });
        }
        match kind.as_str() {
            "compacting" => match conv.turns.last_mut().filter(|t| t.running) {
                Some(turn) => turn.compacting = true,
                None => conv.compacting = Some(model::now()),
            },
            "turn_start" => {
                conv.switch_confirmed = None;
                conv.ghost = None;
                conv.begin(&row);
                moves = true;
                if conv.halting {
                    conv.post("interrupt", json!({"type": "interrupt"}));
                } else {
                    conv.pass_all();
                }
                if self.command_picker.as_ref().is_some_and(|p| p.key == key) {
                    self.command_picker = None;
                }
                if self.command_panel.as_ref().is_some_and(|p| p.key == key) {
                    self.command_panel = None;
                }
                relist = true;
            }
            "text" => conv.turn().say(row["delta"].as_str().unwrap_or_default()),
            "thinking" => conv.turn().think(row["delta"].as_str().unwrap_or_default()),
            "tool_start" | "tool_call" => {
                conv.turn().tool(&row);
                conv.time_command();
                writes = conv.began_code();
            }
            "tool_progress" => {
                conv.turn().drafting(&row);
                conv.time_command();
                writes = conv.began_code();
            }
            "tool_output" => {
                conv.turn().printed(&row);
                conv.time_command();
            }
            "tool_result" => {
                conv.turn().tool(&row);
                conv.time_command();
                if row["name"] == "bash" {
                    conv.ask_jobs();
                }
                if side == Some(0) && self.pane == Some("changes") {
                    self.refresh_changes(cx);
                }
            }
            "steered" => {
                let text = text_of(&row, "text");
                let files = conv.unqueue(&text);
                match row["items"].as_array() {
                    Some(items) => items.iter().for_each(|i| conv.turn().ask(i)),
                    None if conv.turn().woke(&text) => {}
                    None => conv.turn().push(Kind::User { text, files }),
                }
            }
            "usage" => {
                conv.turn().seal_text();
                conv.usage.step(&row, &conv.provider, &conv.model);
                if let Some(said) = row["cache_miss"]["notice"].as_str()
                    && tells
                {
                    conv.turn().push(Kind::Notice {
                        level: Level::Warn,
                        text: said.to_string(),
                    });
                }
            }
            "statuses" => {
                conv.statuses = said(&row["statuses"]);
                conv.ask_jobs();
            }
            "ghost" => {
                let text = text_of(&row, "text");
                conv.ghost = (!text.is_empty() && !conv.running).then_some(text);
            }
            "cache" => conv.usage.renew(&row),
            "compacted" => {
                conv.usage.compacted(&row);
                conv.turn().push(Kind::Compacted(Shrunk::read(&row)));
            }
            "picker" => {
                self.open_command_picker(key, &row, window, cx);
                return;
            }
            "panel" => {
                self.open_command_panel(key, &row, window, cx);
                return;
            }
            "say"
                if row["kind"] == "btw"
                    || row["req"].as_u64().and_then(|id| conv.pending.get(&id)) == Some(&"btw") =>
            {
                conv.btw = Some(text_of(&row, "text"));
                return;
            }
            "say" if row["kind"] == "in_turn" => return,
            "say" | "error" => {
                if kind == "say"
                    && !row["card"].is_null()
                    && let Ok(card) =
                        serde_json::from_value::<crate::command_ui::CardSpec>(row["card"].clone())
                {
                    conv.spoke = true;
                    conv.turn().push(Kind::Card(card));
                    return;
                }
                let level = match row["level"].as_str() {
                    Some("info") => Level::Info,
                    Some("warn") => Level::Warn,
                    _ => Level::Error,
                };
                let text = text_of(&row, if kind == "say" { "text" } else { "message" });
                if text.trim_start().starts_with("no provider configured") {
                    self.unconfigured = true;
                    if self.conv().key == key {
                        self.act(Act::Pick(Kinds::Models), window, cx);
                    }
                    return;
                }
                let retry = row["kind"] == "provider_retry";
                let text = match row["details"].as_str() {
                    Some(why) if retry && !why.trim().is_empty() => {
                        let why = retry_reason(why);
                        match text.trim() {
                            "" => why,
                            head => format!("{head} \u{2014} {why}"),
                        }
                    }
                    _ => text,
                };
                conv.notice(level, text, retry, window, cx);
            }
            "ask" => {
                let questions = row["questions"].as_array().cloned().unwrap_or_default();
                if questions.is_empty() {
                    return;
                }
                let reply = cx.new(|cx| InputState::new(window, cx));
                let sub = cx.subscribe_in(
                    &reply,
                    window,
                    move |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::PressEnter { .. } => this.answer(key, None, window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                );
                let mut ask = Ask {
                    id: row["ask_id"].clone(),
                    questions,
                    at: 0,
                    picked: BTreeSet::new(),
                    cursor: 0,
                    scope: Vec::new(),
                    answers: Map::new(),
                    reply,
                    focus: cx.focus_handle(),
                    disturbed: Instant::now(),
                    _sub: sub,
                };
                ask.preselect();
                let question = text_of(ask.question(), "question");
                conv.ask = Some(ask);
                self.prepare_reply(key, window, cx);
                self.tell(key, question, window, cx);
                if self.command_picker.as_ref().is_some_and(|p| p.key == key) {
                    self.command_picker = None;
                }
                if self.command_panel.as_ref().is_some_and(|p| p.key == key) {
                    self.command_panel = None;
                }
                let calm = self.picker.is_none()
                    && self.command_picker.is_none()
                    && self.command_panel.is_none();
                if seen && calm && side == Some(self.at) {
                    self.refocus(window, cx);
                }
            }
            "turn_end" => {
                let ok = row["ok"].as_bool().unwrap_or(false);
                let interrupted = row["interrupted"].as_bool().unwrap_or(false);
                let turn = conv.turn();
                let took = model::now().saturating_sub(turn.started);
                let took = row["duration_ms"].as_u64().unwrap_or(took);
                turn.finish(ok, interrupted, Some(took));
                let broke = turn.broke();
                let mut unsent = Vec::new();
                if row["error"] == "no_provider"
                    && let Some(turn) = conv.turns.pop()
                {
                    unsent.extend(turn.items.into_iter().filter_map(|item| match item.kind {
                        Kind::User { text, files } => Some(Prompt::new(text, files)),
                        _ => None,
                    }));
                }
                conv.running = false;
                let asked = conv.ask.take().is_some();
                conv.post("status", json!({"type": "status"}));
                relist = true;
                let session = conv.session.clone();
                if ok && !broke {
                    let listed = self.sessions.iter_mut();
                    for listed in listed.filter(|s| Some(&s.id) == session.as_ref()) {
                        listed.cut = false;
                    }
                }
                self.count_changes(key, cx);
                if side == Some(0) {
                    self.review.pr.stale = true;
                    self.refresh_changes(cx);
                }
                if !seen {
                    self.unread.extend(session);
                    self.keep(cx);
                } else if side == Some(self.at)
                    && self.picker.is_none()
                    && self.command_picker.is_none()
                    && self.command_panel.is_none()
                    && (asked || self.root_focus.is_focused(window) || window.focused(cx).is_none())
                {
                    self.focus_composer(self.at, window, cx);
                }
                self.put_back(key, unsent, window, cx);
                self.after_turn(key, ok && !interrupted && !broke, window, cx);
                if !interrupted && !self.known(key).is_some_and(|c| c.running) {
                    let done = ok && !broke;
                    let took = self.known(key).and_then(|c| c.turns.last()?.duration);
                    if !done || took.unwrap_or_default() >= self.prefs.notify_after() * 1000 {
                        let said = if done { "Finished" } else { "Failed" };
                        self.tell(key, said.into(), window, cx);
                    }
                }
            }
            "result" => {
                let asked = row["id"].as_u64().and_then(|id| conv.pending.remove(&id));
                let stale_pick = matches!(asked, Some("pick-model" | "retry-model"))
                    && row["id"]
                        .as_u64()
                        .zip(conv.pending_pick_id)
                        .is_some_and(|(id, newest)| id != newest);
                let ok = row["ok"].as_bool().unwrap_or(false);
                if asked == Some("btw") {
                    if !ok {
                        conv.btw = Some(text_of(&row, "error"));
                    }
                    return;
                }
                if asked == Some("unqueue") {
                    return self.taken_back(key, &row, window, cx);
                }
                if !ok && !matches!(asked, Some("prompt" | "jobs")) {
                    window.push_notification(
                        Notification::new()
                            .message(text_of(&row, "error"))
                            .with_type(NotificationType::Error),
                        cx,
                    );
                }
                match asked {
                    Some("undo-find") => return self.undo_found(key, &row, window, cx),
                    Some("undo") => return self.undone(key, &row, window, cx),
                    Some("command") => {
                        conv.compacting = None;
                        let spoke = std::mem::take(&mut conv.spoke);
                        if std::mem::take(&mut conv.rewriting) {
                            conv.post("history", json!({"type": "history"}));
                        } else if ok
                            && !conv.running
                            && !modal
                            && let Some(turn) = conv.turns.last_mut()
                        {
                            slash::close(turn, spoke);
                        }
                        conv.post("status", json!({"type": "status"}));
                        let idle = !conv.running;
                        self.refresh_changes(cx);
                        if idle {
                            self.after_turn(key, true, window, cx);
                        }
                    }
                    Some("command-pick") => {
                        conv.compacting = None;
                        let _ = std::mem::take(&mut conv.spoke);
                        conv.post("status", json!({"type": "status"}));
                        let idle = !conv.running;
                        if self
                            .command_picker
                            .as_ref()
                            .is_some_and(|p| p.key == key && p.busy)
                        {
                            self.command_picker = None;
                            self.refocus(window, cx);
                        }
                        if let Some(panel) = self
                            .command_panel
                            .as_mut()
                            .filter(|p| p.key == key && p.busy)
                        {
                            panel.busy = false;
                        }
                        self.refresh_changes(cx);
                        if idle {
                            self.after_turn(key, true, window, cx);
                        }
                    }
                    Some("set_model" | "pick-model" | "retry-model") if !stale_pick => {
                        let retry = (ok && asked == Some("retry-model") && !conv.running)
                            .then(|| conv.turns.last().filter(|turn| turn.broke()))
                            .flatten()
                            .and_then(|turn| {
                                turn.items
                                    .iter()
                                    .position(|i| matches!(i.kind, Kind::User { .. }))
                            })
                            .map(|i| (conv.turns.len() - 1, i));
                        conv.post("status", json!({"type": "status"}));
                        let picked = matches!(asked, Some("pick-model" | "retry-model"));
                        if ok {
                            if let Some(model) = row["model"].as_str() {
                                conv.model = model.to_string();
                            }
                            if let Some(provider) = row["provider_id"].as_str() {
                                conv.provider = provider.to_string();
                            }
                            if let Some(effort) = row["effort"].as_str() {
                                conv.effort = effort.to_string();
                            }
                            if let Some(fast) = row["fast"].as_bool() {
                                conv.fast = fast;
                            }
                            if row
                                .as_object()
                                .is_some_and(|row| row.contains_key("composite"))
                            {
                                conv.composite = row["composite"].clone();
                            }
                            let limits_key = text_of(&row, "limits_key");
                            if !limits_key.is_empty() {
                                conv.limits = limits_key;
                            }
                            conv.usage.read(&row);
                            conv.trouble = None;
                            clear_unconfigured = true;
                        }
                        if picked {
                            conv.pending_pick = None;
                            if !ok {
                                conv.switch_confirmed = None;
                            }
                        }
                        if let (Some(side), Some(at)) = (side, retry)
                            && side == self.at
                            && self.undo.is_none()
                        {
                            self.undo_to(side, at, window, cx);
                            if let Some(undo) = &mut self.undo {
                                undo.retry = true;
                            }
                        }
                    }
                    Some("history") if ok && !conv.running => {
                        if let Some(items) = row["items"].as_array() {
                            let mut turns = model::from_history(items);
                            crate::limits::restore(conv.session.as_deref(), &mut turns);
                            crate::edited::restore(conv.session.as_deref(), &mut turns);
                            conv.bookmarks = crate::bookmarks::load(conv.session.as_deref());
                            if turns.len() == conv.turns.len() {
                                for (new, old) in turns.iter_mut().zip(&mut conv.turns) {
                                    new.open = old.open;
                                    if old.changed.is_some() {
                                        new.changed = old.changed;
                                        new.edited = std::mem::take(&mut old.edited);
                                    }
                                    for (a, b) in new.items.iter_mut().zip(&old.items) {
                                        a.open = b.open;
                                        a.spread = b.spread;
                                        a.whole = b.whole;
                                    }
                                }
                            }
                            let emptied = conv.emptied;
                            model::still(&mut turns);
                            conv.turns = turns;
                            if emptied {
                                self.keep(cx);
                            }
                        }
                    }
                    Some("context") => {
                        conv.post("status", json!({"type": "status"}));
                    }
                    Some("interrupt") if row["interrupted"] == false => conv.jumping = false,
                    Some("chat_account") if ok => conv.account = row["account"].clone(),
                    Some("status") if ok => {
                        let status = &row["status"];
                        conv.greet(status);
                        conv.ask_jobs();
                        if conv.blank() {
                            let machine = remote::machine(&conv.cwd);
                            usual_status = Some((machine, status.clone()));
                        }
                        let idle = !conv.running
                            && status["turn_in_flight"] != true
                            && status["queued_inputs"].as_u64() == Some(0)
                            && !conv.pending.values().any(|k| *k == "unqueue");
                        if idle && conv.queued.iter().any(|p| p.sent) {
                            conv.halting = false;
                            let mut edits = Vec::new();
                            for mut prompt in std::mem::take(&mut conv.queued) {
                                if !prompt.sent {
                                    conv.queued.push(prompt);
                                    continue;
                                }
                                match prompt.back.take() {
                                    Some(Back::Edit) => edits.push(prompt),
                                    Some(Back::Drop) => {}
                                    Some(Back::Later) => {
                                        prompt.sent = false;
                                        prompt.later = true;
                                        prompt.req = None;
                                        conv.queued.push(prompt);
                                    }
                                    None => {
                                        prompt.sent = false;
                                        prompt.req = None;
                                        conv.queued.push(prompt);
                                    }
                                }
                            }
                            if !edits.is_empty() {
                                self.put_back(key, edits, window, cx);
                            }
                        }
                    }
                    Some("jobs") => self.take_jobs(key, &row, cx),
                    _ => {}
                }
            }
            _ => {}
        }
        if clear_unconfigured {
            self.unconfigured = false;
        }
        if let Some((machine, status)) = usual_status {
            self.usual.insert(machine, status);
        }
        if writes {
            self.settle_code(key, window);
        }
        if moves {
            self.mark_move(key);
        }
        if relist {
            self.refresh_sessions(cx);
        }
    }

    fn count_changes(&self, key: usize, cx: &mut Context<Self>) {
        let Some(conv) = self.known(key) else {
            return;
        };
        let Some((at, before)) = conv
            .turns
            .last()
            .and_then(|t| Some((t.started, t.before.clone()?)))
        else {
            return;
        };
        let (cwd, tree) = (conv.cwd.clone(), conv.tree.clone());
        let task = cx.background_executor().spawn(async move {
            match tree {
                Some(tree) => {
                    let files = crate::edited::counted(&git::diff(&cwd, Some(&tree)));
                    (Some(files.len()), files)
                }
                None if git::top(&cwd).is_none() => (None, Vec::new()),
                None => (Some(git::differing(&before, &git::marks(&cwd))), Vec::new()),
            }
        });
        cx.spawn(async move |this, cx| {
            let (changed, files) = task.await;
            let _ = this.update(cx, |this, cx| {
                let conv = this.by_key(key);
                let turn = conv.and_then(|c| c.turns.iter_mut().find(|t| t.started == at));
                if let Some(turn) = turn {
                    turn.changed = changed;
                    turn.edited.files = files;
                    let session = this.known(key).and_then(|c| c.session.as_deref());
                    let turns = this.known(key).map(|c| c.turns.as_slice());
                    if let Some(turn) = turns.and_then(|t| t.iter().find(|t| t.started == at)) {
                        crate::edited::remember(session, turn);
                    }
                    this.sync(cx);
                }
            });
        })
        .detach();
    }

    fn mark_changes(&self, key: usize, cx: &mut Context<Self>) {
        let Some(cwd) = self.known(key).map(|c| c.cwd.clone()) else {
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { (git::tree(&cwd), git::marks(&cwd)) });
        cx.spawn(async move |this, cx| {
            let (tree, marks) = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(conv) = this.by_key(key) {
                    conv.tree = tree;
                    this.refresh_changes(cx);
                }
                let turn = this.by_key(key).and_then(|c| c.turns.last_mut());
                if let Some(turn) = turn.filter(|t| t.running) {
                    turn.before = Some(marks);
                }
            });
        })
        .detach();
    }

    fn lost(&mut self, key: usize, reason: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.rejoins(key, &reason, cx) {
            return;
        }
        let far = self.known(key).is_some_and(|c| remote::far(&c.cwd));
        let taken = !far && reason.contains(follow::TAKEN);
        let reason = match far && reason.contains(follow::TAKEN) {
            true => "This chat is open in another Gray on that machine. Close it there, then open it here again.".into(),
            false => reason,
        };
        if !taken && !reason.is_empty() && self.known(key).is_some_and(|c| c.running) {
            self.tell(key, "Failed".into(), window, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        conv.release();
        conv.apart_until = Some(Instant::now() + follow::APART);
        conv.running = false;
        conv.loading = false;
        conv.ask = None;
        self.undo.take_if(|u| u.key == key);
        let Some(conv) = self.by_key(key) else { return };
        let mut unsent: Vec<Prompt> = Vec::new();
        if conv.turns.last().is_some_and(|t| t.running && !t.confirmed) {
            let turn = conv.turns.pop().unwrap_or_default();
            for item in turn.items {
                if let Kind::User { text, files } = item.kind {
                    unsent.push(Prompt::new(text, files));
                }
            }
        } else if let Some(turn) = conv.turns.last_mut().filter(|t| t.running) {
            let took = model::now().saturating_sub(turn.started);
            turn.finish(false, false, Some(took));
        }
        unsent.append(&mut conv.queued);
        if taken {
            conv.trouble = None;
            if unsent.is_empty() {
                self.refuse(key, "Do this", window, cx);
            }
            for prompt in unsent {
                self.relay(key, prompt, window, cx);
            }
            return;
        }
        conv.trouble = Some(reason);
        self.put_back(key, unsent, window, cx);
    }

    pub fn reread_after_undo(&mut self, key: usize) {
        if let Some(conv) = self.by_key(key) {
            conv.worked = true;
            conv.emptied = true;
            conv.warned = None;
            conv.post("history", json!({"type": "history"}));
            conv.post("status", json!({"type": "status"}));
        }
    }

    pub fn put_back(
        &mut self,
        key: usize,
        unsent: Vec<Prompt>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_of(key);
        let Some(conv) = self.by_key(key) else { return };
        let slot = conv.slot();
        let typed = match side {
            Some(side) => self.typed_in(side, cx),
            None => self.draft(&slot).to_string(),
        };
        let alone = unsent.len() == 1 && typed.trim().is_empty();
        let (skipped, unsent): (Vec<_>, Vec<_>) =
            unsent.into_iter().partition(|p| p.command && !alone);
        for prompt in skipped {
            let said = format!("{} did not run.", prompt.text);
            window.push_notification(Notification::new().message(said), cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        let mut texts = Vec::new();
        for prompt in unsent {
            texts.push(prompt.text);
            conv.files.extend(prompt.files);
        }
        if texts.is_empty() {
            return;
        }
        texts.push(typed);
        texts.retain(|t| !t.is_empty());
        let text = texts.join("\n\n");
        if let Some(side) = side {
            self.talks[side].composer.update(cx, |c, cx| {
                c.set_value(text.clone(), window, cx);
                c.set_selected_range(text.len()..text.len(), cx);
            });
        }
        self.redraft(slot, text, cx);
    }

    fn typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(self.at, cx);
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        if value.trim().is_empty() && self.conv().files.is_empty() {
            self.conv_mut().warned = None;
        }
        if !value.is_empty() && self.conv().session.is_none() && !self.conv().loading {
            self.ensure_engine(self.talks[self.at].key, window, cx);
        }
        let before = value.get(..cursor).unwrap_or(&value);
        let token = before
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let inline = if let Some((slash_cmd, query)) = slash::input(&value, cursor) {
            if self.commands.is_empty() && !self.cataloguing {
                self.load_catalog(cx);
            }
            match slash_cmd {
                Some(cmd) => self.has_slash_args(&cmd, &query).then_some((
                    Kinds::Slash,
                    Some(cmd),
                    query,
                    value.as_str(),
                )),
                None => Some((Kinds::Slash, None, query, value.as_str())),
            }
        } else {
            token
                .strip_prefix('@')
                .map(|path| (Kinds::Files, None, path.to_string(), token))
        };
        let Some((kind, slash_cmd, query, key)) =
            inline.filter(|(_, _, _, k)| self.dismissed != *k)
        else {
            if self.picker.as_ref().is_some_and(|p| p.kind.inline()) {
                self.picker = None;
            }
            if value.is_empty() || (!value.starts_with('/') && token.is_empty()) {
                self.dismissed.clear();
            }
            self.sync(cx);
            return;
        };
        let _ = key;
        if kind == Kinds::Files {
            self.load_files(cx);
        }
        if self
            .picker
            .as_ref()
            .is_none_or(|p| p.kind != kind || p.slash_cmd != slash_cmd)
        {
            let all = match kind {
                Kinds::Slash => self.slash_choices(slash_cmd.as_deref()),
                _ => self.choices(kind, cx),
            };
            self.picker = Some(Picker {
                retry_turn: None,
                kind,
                slash_cmd,
                all,
                shown: Vec::new(),
                at: 0,
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
        }
        self.narrow(&query, cx);
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        let cwd = self.conv().cwd.clone();
        if self.picker.as_ref().is_some_and(|p| p.kind == Kinds::Files) {
            return;
        }
        let dir = cwd.clone();
        let task = cx
            .background_executor()
            .spawn(async move { git::files(&dir) });
        cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                this.files = Some((cwd, files));
                this.refill(Kinds::Files, cx);
            });
        })
        .detach();
    }

    pub fn branches_loaded(&self) -> bool {
        self.branches.is_some()
    }

    fn load_branches(&mut self, cx: &mut Context<Self>) {
        let cwd = self.conv_at(0).cwd.clone();
        if self.branches.as_ref().is_some_and(|(dir, _)| *dir != cwd) {
            self.branches = None;
        }
        let dir = cwd.clone();
        let task = cx
            .background_executor()
            .spawn(async move { git::branches(&dir) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.conv_at(0).cwd != cwd {
                    return;
                }
                let found = Some((cwd, found));
                if this.branches != found {
                    this.branches = found;
                    this.refill(Kinds::Branches, cx);
                }
            });
        })
        .detach();
    }

    pub fn refill(&mut self, kind: Kinds, cx: &mut Context<Self>) {
        if self.picker.as_ref().is_none_or(|p| p.kind != kind) {
            return;
        }
        let all = self.choices(kind, cx);
        let at = self.picker.as_ref().map_or(0, |p| p.at);
        let mut kept = None;
        if let Some(picker) = &mut self.picker {
            picker.all = all;
            if kind == Kinds::Subagents {
                let held = picker.shown.get(picker.at);
                let held = held.map(|c| (c.title.clone(), c.group));
                kept = Some((held, picker.scroll.offset()));
            }
        }
        self.filter(cx);
        if let Some(picker) = self
            .picker
            .as_mut()
            .filter(|_| matches!(kind, Kinds::Subagents | Kinds::Accounts))
        {
            picker.at = at.min(picker.shown.len().saturating_sub(1));
            if let Some((held, offset)) = kept {
                let same = |c: &Choice| {
                    held.as_ref()
                        .is_some_and(|(title, group)| *title == c.title && *group == c.group)
                };
                if let Some(found) = picker.shown.iter().position(same) {
                    picker.at = found;
                }
                picker.scroll.set_offset(offset);
            }
        }
    }

    pub fn filter(&mut self, cx: &mut Context<Self>) {
        let query = match self.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Slash) => {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                slash::input(&value, composer.cursor())
                    .map(|(_, query)| query)
                    .unwrap_or_default()
            }
            Some(Kinds::Files) => {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                let before = value.get(..composer.cursor()).unwrap_or_default();
                before.rsplit('@').next().unwrap_or_default().to_string()
            }
            Some(_) => self.search.read(cx).value().to_string(),
            None => return,
        };
        self.narrow(&query, cx);
        self.seek(&query, cx);
    }

    pub fn narrow(&mut self, query: &str, cx: &mut Context<Self>) {
        let recents = self.recents();
        let near = self.on_this_computer();
        let mixed = self.mixed();
        let keys: HashMap<String, String> = self
            .providers()
            .chain(self.lent())
            .map(|p| text_of(p, "id"))
            .map(|id| (id.clone(), self.lane_key(&id)))
            .collect();
        let origin = self.origin(self.conv());
        let part_lanes = match self.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Part(at)) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let part_provider: Vec<(usize, String)> = match self.picker.as_ref() {
            Some(picker) if matches!(picker.kind, Kinds::Part(_)) && part_lanes.len() > 1 => picker
                .all
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let lane = match &c.act {
                        Act::Part(Some(provider), _, _) => provider.clone(),
                        Act::Part(None, _, id) => self
                            .provider_for_part(id)
                            .map(|p| text_of(p, "id"))
                            .unwrap_or_else(|| origin.clone()),
                        _ => String::new(),
                    };
                    let lane = keys.get(&lane).cloned().unwrap_or(lane);
                    (i, lane)
                })
                .collect(),
            _ => Vec::new(),
        };
        if let Some(picker) = &mut self.picker {
            picker.at = 0;
            picker.scroll.set_offset(point(px(0.), px(0.)));
            let blend = |provider: &String, id: &String| {
                mixed.iter().any(|(p, m, _)| p == provider && m == id)
            };
            if query.trim().is_empty() && picker.kind == Kinds::Models {
                let lane = |c: &Choice| match &c.act {
                    Act::Model(provider, id) if blend(provider, id) => {
                        format!("{MIXED}{}", c.title)
                    }
                    Act::Model(provider, _) => keys.get(provider).unwrap_or(provider).clone(),
                    Act::RefreshModels(provider) => provider.clone(),
                    Act::Connect(_) => OFFERS.to_string(),
                    _ => String::new(),
                };
                let recent = picker.lane == RECENT && !recents.is_empty();
                if !recent && !picker.all.iter().any(|c| lane(c) == picker.lane) {
                    let used = picker.all.iter().find(|c| c.icon == GIcon::Check);
                    picker.lane = used.or(picker.all.first()).map(lane).unwrap_or_default();
                }
                picker.shown = if recent {
                    let named = |(provider, id): &(String, String)| {
                        let same = |c: &&Choice| matches!(&c.act, Act::Model(p, m) if p == provider && m == id);
                        picker.all.iter().find(same).map(|c| {
                            if blend(provider, id) {
                                Choice {
                                    title: format!("{} · Led by {}", c.title, c.detail),
                                    detail: String::new(),
                                    ..c.clone()
                                }
                            } else {
                                c.clone()
                            }
                        })
                    };
                    recents.iter().filter_map(named).collect()
                } else {
                    let mine = picker.all.iter().filter(|c| lane(c) == picker.lane);
                    let bare = |c: &Choice| Choice {
                        title: match &c.act {
                            Act::Model(provider, id) if blend(provider, id) => {
                                format!("Led by {}", c.detail)
                            }
                            _ => c.title.clone(),
                        },
                        ..c.clone()
                    };
                    mine.map(bare).collect()
                };
                let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                picker.at = used.unwrap_or_default();
                picker.scroll.scroll_to_item(picker.row());
            } else if query.trim().is_empty()
                && matches!(picker.kind, Kinds::Part(_))
                && part_lanes.len() > 1
            {
                let lane_of = |idx: usize| -> &str {
                    part_provider
                        .get(idx)
                        .map(|(_, l)| l.as_str())
                        .unwrap_or("")
                };
                if !part_lanes.iter().any(|(id, _)| id == &picker.lane) {
                    let used = picker
                        .all
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.icon == GIcon::Check)
                        .map(|(i, _)| lane_of(i).to_string());
                    picker.lane = used
                        .filter(|l| !l.is_empty())
                        .unwrap_or_else(|| part_lanes[0].0.clone());
                }
                picker.shown = picker
                    .all
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| lane_of(*i) == picker.lane)
                    .map(|(_, c)| c.clone())
                    .collect();
                let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                picker.at = used.unwrap_or_default();
                picker.scroll.scroll_to_item(picker.row());
            } else if query.trim().is_empty() {
                picker.shown = picker.opening();
                if matches!(picker.kind, Kinds::Part(_)) {
                    let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                    picker.at = used.unwrap_or_default();
                    picker.scroll.scroll_to_item(picker.row());
                }
            } else {
                let prefix = picker.slash_cmd.as_deref().map(|cmd| format!("/{cmd} "));
                let multi_arg = prefix.is_some() && query.contains(char::is_whitespace);
                let query_lower = multi_arg.then(|| query.to_lowercase());
                let mut found: Vec<(usize, &Choice)> = picker
                    .all
                    .iter()
                    .filter_map(|c| {
                        let title = prefix
                            .as_deref()
                            .and_then(|p| c.title.strip_prefix(p))
                            .unwrap_or(&c.title);
                        if let Some(q) = &query_lower {
                            return title
                                .to_lowercase()
                                .starts_with(q)
                                .then_some((title.len(), c));
                        }
                        score(query, title)
                            .or_else(|| {
                                score(query, &format!("{title} {}", c.detail))
                                    .filter(|s| *s < LOOSE)
                                    .map(|s| s + 200_000)
                            })
                            .map(|s| (s, c))
                    })
                    .collect();
                if matches!(
                    picker.kind,
                    Kinds::Everything | Kinds::History | Kinds::Stash
                ) && found.iter().any(|(s, _)| *s < LOOSE)
                {
                    found.retain(|(s, _)| *s < LOOSE);
                }
                let mut groups: Vec<&str> = Vec::new();
                for choice in &picker.all {
                    if !groups.contains(&choice.group) {
                        groups.push(choice.group);
                    }
                }
                found.sort_by_key(|(s, c)| {
                    (
                        matches!(c.act, Act::Connect(_)),
                        groups.iter().position(|g| *g == c.group),
                        *s,
                    )
                });
                picker.shown = found
                    .into_iter()
                    .take(200)
                    .map(|(_, c)| match &c.act {
                        Act::Model(provider, id)
                            if picker.kind == Kinds::Models && blend(provider, id) =>
                        {
                            Choice {
                                title: format!("{} · Led by {}", c.title, c.detail),
                                detail: String::new(),
                                ..c.clone()
                            }
                        }
                        _ => c.clone(),
                    })
                    .collect();
                let kind = picker.kind;
                if (matches!(kind, Kinds::Extra | Kinds::Move) || kind == Kinds::Folders && near)
                    && let Some(path) = typed_folder(query)
                {
                    let detail = path.display().to_string();
                    let same = |c: &Choice| match &c.act {
                        Act::Folder(p) | Act::AddFolder(p) => *p == path,
                        Act::Move(to) => *to == detail,
                        _ => false,
                    };
                    picker.shown.retain(|c| !same(c));
                    picker.shown.insert(
                        0,
                        Choice {
                            icon: GIcon::Folder,
                            title: folder_name(&path),
                            group: "",
                            act: match kind {
                                Kinds::Extra => Act::AddFolder(path),
                                Kinds::Move => Act::Move(detail.clone()),
                                _ => Act::Folder(path),
                            },
                            detail,
                        },
                    );
                }
                let name = query.split_whitespace().collect::<Vec<_>>().join("-");
                if picker.kind == Kinds::Branches
                    && self.branches.is_some()
                    && !picker.all.iter().any(|c| c.title == name)
                {
                    picker.shown.push(Choice {
                        icon: GIcon::Plus,
                        title: format!("Create {name}"),
                        detail: String::new(),
                        group: "",
                        act: Act::Branch(name, true),
                    });
                }
            }
        }
        if query.trim().is_empty() {
            self.start_gallery();
        }
        self.typed_machine(query);
        self.typed_join(query);
        self.sync(cx);
    }

    fn slash_choices(&self, cmd: Option<&str>) -> Vec<Choice> {
        let choice = |icon, title: &str, detail: &str, act| Choice {
            icon,
            title: title.into(),
            detail: detail.into(),
            group: "",
            act,
        };
        if let Some(name) = cmd {
            return self
                .command_args
                .get(name)
                .into_iter()
                .flatten()
                .map(|(arg, about)| {
                    choice(
                        GIcon::SquareTerminal,
                        &format!("/{name} {arg}"),
                        &sentence(about),
                        Act::Slash(format!("{name} {arg}")),
                    )
                })
                .collect();
        }
        let mut out: Vec<Choice> = self
            .commands
            .iter()
            .map(|(name, about)| {
                choice(
                    GIcon::SquareTerminal,
                    &format!("/{name}"),
                    &sentence(about),
                    Act::Slash(name.clone()),
                )
            })
            .collect();
        let extras = [
            choice(
                GIcon::Bot,
                "/models",
                "Change model",
                Act::Pick(Kinds::Models),
            ),
            choice(GIcon::Plus, "/new", "New chat", Act::New),
            choice(
                GIcon::Folder,
                "/cd",
                "Move this chat to another folder",
                Act::Pick(Kinds::Move),
            ),
            choice(
                GIcon::Inbox,
                "/resume",
                "Open a chat",
                Act::Pick(Kinds::Everything),
            ),
            choice(
                GIcon::Plug,
                "/plugins",
                "Manage plugins",
                Act::Tab(Tab::Plugins),
            ),
            choice(
                GIcon::Settings,
                "/settings",
                "Open settings",
                Act::Tab(Tab::General),
            ),
            choice(
                GIcon::Account,
                "/accounts",
                "Manage accounts",
                Act::Tab(Tab::Accounts),
            ),
            choice(
                GIcon::Effort,
                "/effort",
                "Change effort",
                Act::Run("effort"),
            ),
            choice(GIcon::Search, "/find", "Find in chat", Act::Run("find")),
            choice(
                GIcon::Working,
                "/restart",
                "Restart Gray",
                Act::Run("restart"),
            ),
            choice(GIcon::Close, "/quit", "Quit Gray", Act::Run("quit")),
        ];
        let mut extras: Vec<Choice> = extras.into_iter().collect();
        if plugins::owned(Owner::Spend) {
            extras.push(choice(
                GIcon::Chart,
                "/spend",
                "What your chats used",
                Act::Tab(Tab::Spend),
            ));
        }
        if self.prefs.limits_shown() {
            extras.push(choice(
                GIcon::Chart,
                "/limits",
                "Subscription use",
                Act::Run("limits"),
            ));
        }
        if self.prefs.shows("machines") {
            extras.push(choice(
                GIcon::ExternalLink,
                "/machines",
                "Open another machine",
                Act::Pick(Kinds::Machines),
            ));
        }
        for extra in extras {
            if !out.iter().any(|c| c.title == extra.title) {
                out.push(extra);
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out
    }

    pub fn choices(&self, kind: Kinds, cx: &App) -> Vec<Choice> {
        let choice = |icon, title: &str, detail: &str, act| Choice {
            icon,
            title: title.into(),
            detail: detail.into(),
            group: "",
            act,
        };
        let twice =
            |name: &str| kind == Kinds::Everything && prefs::COMMANDS.iter().any(|c| c.id == name);
        let commands = self.commands.iter().filter(|(name, _)| !twice(name));
        let commands = commands.map(|(name, about)| {
            choice(
                GIcon::SquareTerminal,
                &format!("/{name}"),
                &sentence(about),
                Act::Slash(name.clone()),
            )
        });
        match kind {
            Kinds::Slash => self.slash_choices(None),
            Kinds::Files => match &self.files {
                Some((cwd, files)) if *cwd == self.conv().cwd => files
                    .iter()
                    .map(|f| choice(GIcon::File, f, "", Act::Mention(f.clone())))
                    .collect(),
                _ => Vec::new(),
            },
            Kinds::Subagents => self.subagent_choices(),
            Kinds::Machines => self.machine_choices(),
            Kinds::Runs => self.runs_choices(),
            Kinds::Roam => self.roam_choices(),
            Kinds::Password => Vec::new(),
            Kinds::Connect => self.join_choices(),
            Kinds::Folders => {
                let mut out = self.folder_choices();
                out.retain(|c| !matches!(&c.act, Act::Folder(p) if worktree::of(p).is_some()));
                out
            }
            Kinds::Move => {
                let now = &self.conv().cwd;
                self.folder_choices()
                    .into_iter()
                    .filter_map(|c| {
                        let act = match c.act {
                            Act::Folder(p) if !remote::far(&p) && p != *now => {
                                Act::Move(p.display().to_string())
                            }
                            Act::Browse | Act::Machine(_) => Act::BrowseMove,
                            _ => return None,
                        };
                        Some(Choice { act, ..c })
                    })
                    .collect()
            }
            Kinds::Extra => {
                let project = worktree::project_of(&self.conv_at(0).cwd);
                let added = crate::projects::extras(&project);
                let fresh =
                    |p: &PathBuf| *p != project && !added.contains(p) && worktree::of(p).is_none();
                self.folder_choices()
                    .into_iter()
                    .filter_map(|c| {
                        let act = match c.act {
                            Act::Folder(p) if !remote::far(&p) && fresh(&p) => Act::AddFolder(p),
                            Act::Browse | Act::Machine(_) => Act::BrowseExtra,
                            _ => return None,
                        };
                        Some(Choice { act, ..c })
                    })
                    .collect()
            }
            Kinds::Branches => {
                let now = self.branch.as_deref();
                let cwd = &self.conv_at(0).cwd;
                let found = self.branches.iter().filter(|(dir, _)| dir == cwd);
                let mut out: Vec<Choice> = found
                    .flat_map(|(_, branches)| branches.iter().cloned())
                    .map(|(name, place)| match place {
                        _ if now == Some(&name) => {
                            choice(GIcon::Check, &name, "", Act::Branch(name.clone(), false))
                        }
                        Some(place) => {
                            let detail = place.display().to_string();
                            choice(GIcon::Folder, &name, &detail, Act::Folder(place))
                        }
                        None => choice(GIcon::Branch, &name, "", Act::Branch(name.clone(), false)),
                    })
                    .collect();
                out.sort_by_key(|c| c.icon != GIcon::Check);
                let conv = self.conv_at(0);
                if conv.blank() && worktree::of(&conv.cwd).is_none() {
                    let icon = if conv.isolate {
                        GIcon::Check
                    } else {
                        GIcon::Plus
                    };
                    let about = "Without your edits";
                    out.push(choice(icon, "New worktree", about, Act::Isolate));
                }
                out
            }
            Kinds::Models => {
                let model = self.conv().model.as_str();
                let from = self.origin(self.conv());
                self.providers()
                    .chain(self.lent())
                    .flat_map(|p| {
                        let provider = text_of(p, "id");
                        let name = lane_name(p);
                        let tail = format!(" ({name})");
                        let from = &from;
                        let mates = self.lane_mates(&provider);
                        let full = text_of(p, "name");
                        let way = full
                            .split_once(" (")
                            .map(|(_, way)| way.trim_end_matches(')').to_string());
                        p["models"].as_array().into_iter().flatten().map(move |m| {
                            let id = text_of(m, "id");
                            let twice = mates.iter().any(|q| {
                                q["id"] != provider.as_str()
                                    && q["models"]
                                        .as_array()
                                        .is_some_and(|ms| ms.iter().any(|n| n["id"] == m["id"]))
                            });
                            let title = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id);
                            let title = title.strip_suffix(&tail).unwrap_or(title);
                            let title = Self::fusion_label(&id, &provider).unwrap_or(title);
                            let icon = match id == model && provider == *from {
                                true => GIcon::Check,
                                false => GIcon::Bot,
                            };
                            let title = match way.as_ref().filter(|_| twice) {
                                Some(way) => format!("{title} \u{b7} {way}"),
                                None => title.to_string(),
                            };
                            choice(
                                icon,
                                &title,
                                &name,
                                Act::Model(provider.clone(), id.clone()),
                            )
                        })
                    })
                    .chain(self.providers().filter_map(|p| {
                        let id = text_of(p, "id");
                        if !p["models"].as_array().is_some_and(Vec::is_empty)
                            || self.lent().any(|q| q["id"] == p["id"])
                        {
                            return None;
                        }
                        Some(choice(
                            GIcon::Refresh,
                            "Retry loading models",
                            &lane_name(p),
                            Act::RefreshModels(id),
                        ))
                    }))
                    .chain(self.offer_choices())
                    .collect()
            }
            Kinds::Part(at) => {
                let conv = self.conv();
                let Some(slot) = self.slots(conv).get(at) else {
                    return Vec::new();
                };
                let key = text_of(slot, "key");
                if at == 0 && self.is_shared_composite(conv) {
                    let origin = self.origin(conv);
                    let model = conv.model.as_str();
                    let cur = slot["value"].as_str().unwrap_or_default();
                    let mut out = Vec::new();
                    for p in self.providers() {
                        let provider = text_of(p, "id");
                        let models = p["models"].as_array();
                        let offers = models.is_some_and(|ms| ms.iter().any(|m| m["id"] == model));
                        if !offers {
                            continue;
                        }
                        let name = lane_name(p);
                        let tail = format!(" ({name})");
                        if provider == origin {
                            for option in slot["options"].as_array().into_iter().flatten() {
                                let id = text_of(option, "id");
                                let title = option["name"]
                                    .as_str()
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or(&id);
                                let title = title.strip_suffix(&tail).unwrap_or(title);
                                let icon = match cur == id.as_str() {
                                    true => GIcon::Check,
                                    false => GIcon::Bot,
                                };
                                out.push(choice(
                                    icon,
                                    title,
                                    &name,
                                    Act::Part(None, key.clone(), id.clone()),
                                ));
                            }
                        } else {
                            for m in models.into_iter().flatten() {
                                if m["group"] == "composite" {
                                    continue;
                                }
                                let id = text_of(m, "id");
                                let title =
                                    m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id);
                                let title = title.strip_suffix(&tail).unwrap_or(title);
                                out.push(choice(
                                    GIcon::Bot,
                                    title,
                                    &name,
                                    Act::Part(Some(provider.clone()), key.clone(), id.clone()),
                                ));
                            }
                        }
                    }
                    return out;
                }
                let options = slot["options"].as_array().into_iter().flatten();
                options
                    .map(|option| {
                        let id = text_of(option, "id");
                        let title = option["name"].as_str().filter(|n| !n.is_empty());
                        let icon = match slot["value"] == id.as_str() {
                            true => GIcon::Check,
                            false => GIcon::Bot,
                        };
                        let from = self.part_origin(&id);
                        let act = Act::Part(None, key.clone(), id.clone());
                        choice(icon, title.unwrap_or(&id), &from, act)
                    })
                    .collect()
            }
            Kinds::Efforts => self
                .efforts()
                .iter()
                .map(|e| choice(GIcon::Effort, &effort_name(e), "", Act::Effort(e.clone())))
                .collect(),
            Kinds::TextFonts | Kinds::CodeFonts => {
                let code = kind == Kinds::CodeFonts;
                let (key, own) = match code {
                    true => ("code_font", prefs::CODE_FONT),
                    false => ("text_font", prefs::TEXT_FONT),
                };
                let mono = |name: &str| {
                    let name = name.to_lowercase();
                    ["mono", "code", "courier", "consol"]
                        .iter()
                        .any(|w| name.contains(w))
                };
                let mut names = cx.text_system().all_font_names();
                names.retain(|n| {
                    !n.starts_with('.')
                        && n != own
                        && !["D050000L", "Standard Symbols PS"].contains(&n.as_str())
                });
                names.sort_by_key(|n| (code && !mono(n), n != prefs::SERIF_FONT, n.to_lowercase()));
                names.dedup();
                std::iter::once((own.to_string(), None))
                    .chain(names.into_iter().map(|n| (n.clone(), Some(json!(n)))))
                    .map(|(name, value)| {
                        choice(GIcon::FileText, &name, "", Act::Set(vec![key], value))
                    })
                    .collect()
            }
            Kinds::Accounts => self.account_choices(),
            Kinds::Fallbacks => self.fallback_choices(cx),
            Kinds::Undo => self.undo_choices(),
            Kinds::History => self.recall_choices(),
            Kinds::Stash => self.stash_choices(),
            Kinds::Themes => self.theme_choices(cx),
            Kinds::Bindable => self
                .commands
                .iter()
                .map(|(name, about)| {
                    let id = format!("/{name}");
                    choice(GIcon::SquareTerminal, &id, about, Act::Record(id.clone()))
                })
                .collect(),
            Kinds::Placeable => {
                let items = self.prefs.items();
                self.commands
                    .iter()
                    .map(|(name, about)| (format!("/{name}"), about))
                    .filter(|(id, _)| !items.contains(id))
                    .map(|(id, about)| {
                        let mut items = items.clone();
                        items.push(id.clone());
                        let act = Act::Set(vec!["sidebar", "items"], Some(json!(items)));
                        choice(GIcon::SquareTerminal, &id, about, act)
                    })
                    .collect()
            }
            Kinds::Looks => {
                let worn = self.prefs.look().map(str::to_string);
                let icon = |name: Option<&String>| match name == worn.as_ref() {
                    true => GIcon::Check,
                    false => GIcon::Theme,
                };
                let own = [choice(icon(None), "No look", "", Act::Look(None))];
                let saved = prefs::looks();
                own.into_iter()
                    .chain(
                        saved
                            .into_iter()
                            .map(|n| choice(icon(Some(&n)), &n, "", Act::Look(Some(n.clone())))),
                    )
                    .collect()
            }
            Kinds::Split => {
                let mut out = vec![choice(GIcon::Plus, "New chat", "", Act::BesideNew)];
                let grouped = |group, mut c: Choice| {
                    c.group = group;
                    c
                };
                out.extend(
                    views::at(Place::Pane)
                        .filter(|v| v.id != "widget" || self.widget.is_some())
                        .filter(|v| v.id != "browser" || plugins::owned(Owner::Browser))
                        .map(|v| {
                            let plugin = plugins::widget_name().filter(|_| v.id == "widget");
                            let detail = plugin.unwrap_or_default();
                            grouped("Panels", choice(v.icon, v.title, &detail, v.open()))
                        }),
                );
                let beside = self
                    .sessions
                    .iter()
                    .filter(|s| self.session_side(&s.id).is_none());
                out.extend(beside.map(|s| {
                    let act = Act::Beside(s.id.clone());
                    let project = folder_name(&s.cwd);
                    grouped("Chats", choice(GIcon::FileText, &s.title, &project, act))
                }));
                out
            }
            Kinds::Everything => {
                let shortcuts = self.prefs.shortcuts();
                let grouped = |group, mut c: Choice| {
                    c.group = group;
                    c
                };
                let chats = self.sessions.iter().map(|s| {
                    choice(
                        GIcon::Message,
                        &s.title,
                        &folder_name(&s.cwd),
                        Act::Open(s.id.clone()),
                    )
                });
                let mut out: Vec<Choice> = chats.map(|c| grouped("Chats", c)).collect();
                out.extend(pages::all().into_iter().map(|p| {
                    let page = choice(p.icon, &p.title, &p.about, Act::Page(p.id));
                    grouped("Pages", page)
                }));
                out.extend(self.parts("pane").into_iter().map(|p| {
                    let page = choice(p.icon, &p.title, &p.about, Act::PagePane(p.id));
                    grouped("Pages", page)
                }));
                let own = COMMANDS
                    .iter()
                    .filter_map(|c| Some((c, shortcuts.iter().find(|s| s.id == c.id)?)))
                    .filter(|(c, _)| match c.id {
                        "search" | "next" | "previous" => false,
                        "effort" => self.tunes(self.conv()),
                        "stop" => {
                            self.conv().running
                                || self.stoppable_elsewhere(self.at)
                                || self.subagent(self.conv()).is_some_and(|s| s.running)
                        }
                        "background" => !self.home && self.conv().waits(),
                        "subagents" => !self.subagent_choices().is_empty(),
                        "usage" => self.conv().usage.known() && !self.home,
                        "limits" => self.metered(self.at),
                        "steps" => self.last_steps().is_some(),
                        _ => true,
                    })
                    .map(|(c, s)| {
                        let keys = s.keys.as_deref().map(prefs::label).unwrap_or_default();
                        choice(c.icon, c.title, &keys, Act::Run(c.id))
                    });
                let plugins = choice(GIcon::Plug, "Plugins", "", Act::Tab(Tab::Plugins));
                let chatting = !self.home && self.settings.is_none();
                let turns = &self.conv().turns;
                let said = chatting && !turns.is_empty();
                let idle = said && !self.conv().running;
                let run = |shown: bool, icon, title, id| {
                    shown.then(|| choice(icon, title, "", Act::Run(id)))
                };
                let others = (self.tabs.len() > 1).then(|| {
                    let act = Act::CloseOtherTabs(self.front());
                    choice(GIcon::Close, "Close other tabs", "", act)
                });
                let open = self.settings.is_none() && (!self.home || self.boxed);
                let added = self.actions_at("command").into_iter().filter(|_| open);
                let added = added.map(|a| {
                    let keys = a.keys.as_deref().map(prefs::label).unwrap_or_default();
                    let title = a.title.unwrap_or_default();
                    choice(GIcon::Plug, &title, &keys, Act::Job(a.id, self.at, None))
                });
                let more = [
                    run(idle, GIcon::Undo, "Retry last message", "retry"),
                    run(idle, GIcon::Rows, "Compact chat", "compact"),
                    run(
                        !self.home,
                        GIcon::FileText,
                        "Open project rules",
                        "project-rules",
                    ),
                    run(said, GIcon::ArrowDown, "Find next", "find-next"),
                    run(said, GIcon::ArrowUp, "Find previous", "find-previous"),
                    run(said, GIcon::ChevronRight, "Next turn", "next-turn"),
                    run(said, GIcon::ChevronLeft, "Previous turn", "previous-turn"),
                    others,
                ];
                out.extend(
                    own.chain(more.into_iter().flatten())
                        .chain([plugins])
                        .chain(added)
                        .chain(commands)
                        .map(|c| grouped("Commands", c)),
                );
                out
            }
        }
    }

    pub fn providers(&self) -> impl Iterator<Item = &Value> {
        self.catalog["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| {
                let some = p["models"].as_array().is_some_and(|m| !m.is_empty());
                p["connected"] == true || (p["kind"] == "free" && some)
            })
    }

    fn needs_live(&self) -> bool {
        !self.catalog.is_object()
            || self
                .providers()
                .any(|p| p["models"].as_array().is_none_or(|m| m.is_empty()))
    }

    fn keep_models(&self, mut fresh: Value) -> Value {
        let Some(providers) = fresh["providers"].as_array_mut() else {
            return fresh;
        };
        for p in providers.iter_mut() {
            let empty = p["models"].as_array().is_none_or(|m| m.is_empty());
            if !empty || p["connected"] != true {
                continue;
            }
            let id = text_of(p, "id");
            let held = self.catalog["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|q| q["id"] == id.as_str())
                .map(|q| q["models"].clone());
            if let Some(models) = held.filter(|m| m.as_array().is_some_and(|a| !a.is_empty())) {
                p["models"] = models;
            }
        }
        fresh
    }

    fn origin(&self, conv: &Conv) -> String {
        if !conv.provider.is_empty() {
            return conv.provider.clone();
        }
        let has = |p: &&Value| {
            let mut models = p["models"].as_array().into_iter().flatten();
            models.any(|m| m["id"] == conv.model.as_str())
        };
        self.providers()
            .filter(has)
            .max_by_key(|p| p["active"] == true)
            .map(|p| text_of(p, "id"))
            .unwrap_or_default()
    }

    pub fn lane_mates(&self, id: &str) -> Vec<&Value> {
        let maker = |id: &str| id.split_once(':').map(|(plugin, _)| plugin.to_string());
        let full = |p: &&Value| p["models"].as_array().is_some_and(|m| !m.is_empty());
        let all = || self.providers().chain(self.lent()).filter(full);
        let Some(own) = all().find(|p| p["id"] == id) else {
            return self.providers().filter(|p| p["id"] == id).collect();
        };
        let name = lane_name(own);
        all()
            .filter(|p| {
                p["id"] == id
                    || maker(id).is_some()
                        && maker(&text_of(p, "id")) == maker(id)
                        && lane_name(p) == name
            })
            .collect()
    }

    fn lane_key(&self, id: &str) -> String {
        let mates = self.lane_mates(id);
        mates
            .first()
            .map_or_else(|| id.to_string(), |p| text_of(p, "id"))
    }

    fn joined_lanes(&self, lanes: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        lanes
            .into_iter()
            .map(|(id, name)| (self.lane_key(&id), name))
            .filter(|(id, _)| seen.insert(id.clone()))
            .collect()
    }

    pub fn lanes(&self) -> Vec<(String, String)> {
        let recent = !self.recents().is_empty();
        let recent = recent.then(|| (RECENT.to_string(), "Recent".to_string()));
        let named = self
            .providers()
            .chain(self.lent())
            .filter(|p| self.lane_key(&text_of(p, "id")) == text_of(p, "id"))
            .map(|p| (text_of(p, "id"), lane_name(p)));
        let mut mixed: Vec<(String, String)> = Vec::new();
        for (_, _, name) in self.mixed() {
            let lane = format!("{MIXED}{name}");
            if !mixed.iter().any(|(known, _)| *known == lane) {
                mixed.push((lane, name));
            }
        }
        let offers = self.has_offers();
        let offers = offers.then(|| (OFFERS.to_string(), "Add provider".to_string()));
        recent
            .into_iter()
            .chain(mixed)
            .chain(self.joined_lanes(named.collect()))
            .chain(offers)
            .collect()
    }

    fn mixed(&self) -> Vec<(String, String, String)> {
        let of = |p: &Value| {
            let provider = text_of(p, "id");
            let models = p["models"].as_array().into_iter().flatten();
            models
                .filter(|m| {
                    m["group"] == "composite"
                        && m["shared"]
                            .as_bool()
                            .unwrap_or_else(|| text_of(m, "id") == "gray-fusion")
                })
                .map(|m| {
                    let id = text_of(m, "id");
                    let name = Self::fusion_label(&id, &provider)
                        .map(str::to_string)
                        .unwrap_or_else(|| text_of(m, "name"));
                    (provider.clone(), id, name)
                })
                .collect::<Vec<_>>()
        };
        self.providers().chain(self.lent()).flat_map(of).collect()
    }

    pub fn is_shared_composite(&self, conv: &Conv) -> bool {
        let origin = self.origin(conv);
        self.mixed()
            .iter()
            .any(|(p, m, _)| p == &origin && m == &conv.model)
    }

    pub fn part_lanes(&self, at: usize) -> Vec<(String, String)> {
        let conv = self.conv();
        let Some(slot) = self.slots(conv).get(at) else {
            return Vec::new();
        };
        if at == 0 && self.is_shared_composite(conv) {
            let model = conv.model.as_str();
            let lanes: Vec<(String, String)> = self
                .providers()
                .filter(|p| {
                    p["models"].as_array().is_some_and(|ms| {
                        ms.iter().any(|m| m["id"] == model)
                            && ms.iter().any(|m| m["group"] != "composite")
                    })
                })
                .map(|p| (text_of(p, "id"), lane_name(p)))
                .collect();
            let lanes = self.joined_lanes(lanes);
            return if lanes.len() > 1 { lanes } else { Vec::new() };
        }
        let mut seen = std::collections::HashSet::new();
        for option in slot["options"].as_array().into_iter().flatten() {
            let id = text_of(option, "id");
            if let Some(p) = self.provider_for_part(&id) {
                seen.insert(text_of(p, "id"));
            }
        }
        if seen.len() <= 1 {
            return Vec::new();
        }
        let lanes = self
            .providers()
            .chain(self.lent())
            .filter(|p| seen.contains(&text_of(p, "id")))
            .map(|p| (text_of(p, "id"), lane_name(p)))
            .collect();
        self.joined_lanes(lanes)
    }

    fn recents(&self) -> Vec<(String, String)> {
        let offered = |(provider, id): &&(String, String)| {
            self.providers()
                .chain(self.lent())
                .filter(|p| p["id"] == provider.as_str())
                .flat_map(|p| p["models"].as_array().into_iter().flatten())
                .any(|m| m["id"] == id.as_str())
        };
        self.recent.iter().filter(offered).cloned().collect()
    }

    pub fn show_lane(&mut self, lane: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.picker {
            picker.lane = lane;
        }
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.narrow("", cx);
    }

    pub fn step_lane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.command_panel_step_tab(by, cx) {
            return true;
        }
        if self.step_gallery(by, 0, cx) {
            return true;
        }
        if let Some(kind) = self.picker.as_ref().map(|p| p.kind)
            && Self::place_kind(kind)
        {
            let free = kind != Kinds::Password && self.search.read(cx).value().is_empty();
            if free {
                self.step_place(kind, by, window, cx);
            }
            return free;
        }
        let lanes = match self.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Models) => self.lanes(),
            Some(Kinds::Part(at)) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let lane = match &self.picker {
            Some(p) if !lanes.is_empty() => &p.lane,
            _ => return false,
        };
        if !self.search.read(cx).value().is_empty() {
            return false;
        }
        let at = lanes.iter().position(|(id, _)| id == lane).unwrap_or(0) as isize;
        let next = (at + by).rem_euclid(lanes.len() as isize) as usize;
        self.show_lane(lanes[next].0.clone(), window, cx);
        true
    }

    fn efforts(&self) -> Vec<String> {
        self.efforts_of(self.conv())
    }

    fn known_model(&self, conv: &Conv) -> Option<Value> {
        if conv.model.is_empty() {
            return None;
        }
        let matching = |p: &&Value| conv.provider.is_empty() || p["id"] == conv.provider.as_str();
        let found = self
            .providers()
            .filter(matching)
            .chain(self.providers())
            .flat_map(|p| p["models"].as_array().into_iter().flatten())
            .find(|m| m["id"] == conv.model.as_str())
            .cloned();
        match found {
            Some(model) => {
                self.seen_models
                    .borrow_mut()
                    .insert(conv.model.clone(), model.clone());
                Some(model)
            }
            None => self.seen_models.borrow().get(&conv.model).cloned(),
        }
    }

    pub fn has_fast(&self, conv: &Conv) -> bool {
        if self.subagent(conv).is_some() {
            return false;
        }
        match conv.composite["fast"].as_bool() {
            Some(fast) => fast,
            None => self.known_model(conv).is_some_and(|m| m["fast"] == true),
        }
    }

    pub fn tunes(&self, conv: &Conv) -> bool {
        self.has_fast(conv) || !self.efforts_of(conv).is_empty()
    }

    pub fn efforts_of(&self, conv: &Conv) -> Vec<String> {
        let paired = conv.composite["efforts"]
            .as_array()
            .filter(|_| self.subagent(conv).is_none())
            .cloned();
        let held = match paired {
            Some(efforts) => Some(efforts),
            None => self
                .known_model(conv)
                .and_then(|model| model["efforts"].as_array().cloned()),
        };
        held.into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect()
    }

    pub fn slots<'a>(&self, conv: &'a Conv) -> &'a [Value] {
        match self.subagent(conv) {
            Some(_) => &[],
            None => conv.composite["slots"]
                .as_array()
                .map_or(&[], Vec::as_slice),
        }
    }

    pub fn provider_for_part<'a>(&'a self, id: &str) -> Option<&'a Value> {
        let (token, _) = id.split_once(':')?;
        let plugin_id = token.replacen('/', ":", 1);
        self.providers().chain(self.lent()).find(|p| {
            let known = p["id"].as_str().unwrap_or_default();
            let stripped = known.strip_prefix("plugin:").unwrap_or(known);
            stripped == plugin_id
                || stripped == token
                || known.replace(|c: char| !(c.is_ascii_alphanumeric() || c == '-'), "-") == token
        })
    }

    fn part_origin(&self, id: &str) -> String {
        self.provider_for_part(id)
            .map(lane_name)
            .unwrap_or_default()
    }

    pub fn slot_provider(&self, conv: &Conv, at: usize, id: &str) -> String {
        if let Some(p) = self.provider_for_part(id) {
            return lane_name(p);
        }
        if at == 0 && self.is_shared_composite(conv) {
            let origin = self.origin(conv);
            return self
                .providers()
                .chain(self.lent())
                .find(|p| p["id"] == origin.as_str())
                .map(lane_name)
                .unwrap_or_default();
        }
        String::new()
    }

    fn same_pick(&self, conv: &Conv, act: &Act) -> bool {
        let provider_same =
            |picked: &str| picked.is_empty() || conv.provider.is_empty() || conv.provider == picked;
        match act {
            Act::Model(provider, model) => conv.model == *model && provider_same(provider),
            Act::Part(provider, key, option) => {
                let current = self
                    .slots(conv)
                    .iter()
                    .find(|slot| slot["key"].as_str() == Some(key.as_str()))
                    .and_then(|slot| slot["value"].as_str());
                current == Some(option.as_str())
                    && provider
                        .as_ref()
                        .is_none_or(|provider| provider_same(provider))
            }
            _ => false,
        }
    }

    fn pick_label(&self, conv: &Conv, act: &Act) -> String {
        match act {
            Act::Model(provider, model) => self.model_called(model, provider),
            Act::Part(_, key, option) => {
                let Some(slot) = self
                    .slots(conv)
                    .iter()
                    .find(|slot| slot["key"].as_str() == Some(key.as_str()))
                else {
                    return option.clone();
                };
                let mut picked = slot.clone();
                picked["value"] = json!(option);
                Self::slot_name(&picked).1
            }
            _ => String::new(),
        }
    }

    fn choose_model_part(
        &mut self,
        key: usize,
        act: Act,
        retry_turn: Option<(usize, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.known(key) else { return };
        if self.same_pick(conv, &act) {
            if retry_turn.is_some() {
                return self.apply_model_part(key, act, retry_turn, window, cx);
            }
            if conv.pending_pick.is_some() {
                return self.cancel_pick(key, &act, window, cx);
            }
            return;
        }
        let original = Lane::of(conv);
        let chat = conv.slot();
        let amount = conv.usage.used();
        let nonempty = conv.turns.iter().any(|turn| !turn.items.is_empty());
        let running = conv.running;
        let warn = nonempty
            && amount > 0.
            && self.prefs.flag(&["warn_cold"], true)
            && self.subagent(conv).is_none()
            && !self.held_elsewhere(key);
        if !warn {
            return self.apply_model_part(key, act, retry_turn, window, cx);
        }
        let me = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, act, original, chat) =
                (me.clone(), act.clone(), original.clone(), chat.clone());
            let mut about = format!(
                "Switching may resend up to {} tokens from this chat.",
                tokens(amount)
            );
            if running {
                about.push_str(" The switch takes effect at the next step.");
            }
            alert
                .confirm()
                .title("Switch model?")
                .description(about)
                .ok_text("Switch model")
                .on_ok(move |_, window, cx| {
                    let act = act.clone();
                    let _ = me.update(cx, |this, cx| {
                        let stale = this
                            .known(key)
                            .is_none_or(|conv| conv.slot() != chat || Lane::of(conv) != original);
                        if stale {
                            return;
                        }
                        if let Some(conv) = this.by_key(key) {
                            let lapsed = conv.usage.cache_lapsed();
                            conv.switch_confirmed = Some(lapsed);
                        }
                        this.apply_model_part(key, act, retry_turn, window, cx);
                    });
                    true
                })
        });
    }

    fn apply_model_part(
        &mut self,
        key: usize,
        act: Act,
        retry_turn: Option<(usize, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.known(key) else { return };
        let label = self.pick_label(conv, &act);
        let (kind, row) = match act {
            Act::Model(provider, model) => {
                let (old, retry) = {
                    let conv = self.known(key).expect("checked above");
                    let old = (conv.provider.clone(), conv.model.clone());
                    let retry = retry_turn.is_some_and(|(target, started)| {
                        target == key
                            && conv
                                .turns
                                .last()
                                .is_some_and(|t| t.started == started && t.broke())
                    });
                    (old, retry)
                };
                for used in [old, (provider.clone(), model.clone())] {
                    self.recent.retain(|m| *m != used);
                    if !used.0.is_empty() && !used.1.is_empty() {
                        self.recent.insert(0, used);
                    }
                }
                self.recent.truncate(6);
                self.save_window(cx);
                let row = json!({"type": "set_model", "provider": provider, "model": model});
                (if retry { "retry-model" } else { "pick-model" }, row)
            }
            Act::Part(provider, slot, option) => {
                let row = match provider {
                    Some(provider) => {
                        let (model, mut parts) = {
                            let conv = self.known(key).expect("checked above");
                            let mut parts = serde_json::Map::new();
                            for s in self.slots(conv) {
                                let k = text_of(s, "key");
                                if let Some(v) = s["value"].as_str() {
                                    parts.insert(k, json!(v));
                                }
                            }
                            (conv.model.clone(), parts)
                        };
                        parts.insert(slot, json!(option));
                        json!({
                            "type": "set_model",
                            "provider": provider,
                            "model": model,
                            "parts": parts,
                        })
                    }
                    None => json!({"type": "set_model", "parts": {slot: option}}),
                };
                ("pick-model", row)
            }
            _ => return,
        };
        if !self.ensure_engine(key, window, cx) {
            if let Some(conv) = self.by_key(key) {
                conv.pending_pick = None;
                conv.pending_pick_id = None;
                conv.switch_confirmed = None;
            }
            return;
        }
        let id = match self.by_key(key) {
            Some(conv) if conv.ready => conv.post(kind, row),
            Some(conv) => {
                conv.outbox.push((kind, row));
                None
            }
            None => None,
        };
        if let Some(conv) = self.by_key(key) {
            conv.pending_pick = Some(label);
            conv.pending_pick_id = id;
        }
    }

    fn cancel_pick(&mut self, key: usize, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conv) = self.known(key) else { return };
        let row = match act {
            Act::Model(provider, _) => {
                json!({"type": "set_model", "provider": provider, "model": conv.model})
            }
            Act::Part(provider, ..) => {
                let mut parts = serde_json::Map::new();
                for slot in self.slots(conv) {
                    let k = text_of(slot, "key");
                    if let Some(v) = slot["value"].as_str() {
                        parts.insert(k, json!(v));
                    }
                }
                match provider {
                    Some(provider) => json!({
                        "type": "set_model",
                        "provider": provider,
                        "model": conv.model,
                        "parts": parts,
                    }),
                    None => json!({"type": "set_model", "parts": parts}),
                }
            }
            _ => return,
        };
        if !self.ensure_engine(key, window, cx) {
            return;
        }
        let id = match self.by_key(key) {
            Some(conv) if conv.ready => conv.post("pick-model", row),
            Some(conv) => {
                conv.outbox.push(("pick-model", row));
                None
            }
            None => None,
        };
        if let Some(conv) = self.by_key(key) {
            conv.pending_pick = None;
            conv.pending_pick_id = id;
        }
    }

    fn fusion_label(model: &str, provider: &str) -> Option<&'static str> {
        if model == "gray-fusion" {
            return Some("Fusion");
        }
        let unprefixed = provider.strip_prefix("devin-sub:").unwrap_or(provider);
        if model == "fusion" && unprefixed == "devin-subscription" {
            return Some("Devin Fusion");
        }
        None
    }

    fn lane_called(&self, lane: &Lane) -> (String, String) {
        if !lane.parts.is_empty() {
            let names: Vec<String> = lane
                .parts
                .iter()
                .map(|slot| {
                    let (_, name) = Self::slot_name(slot);
                    name.strip_prefix("Claude ").unwrap_or(&name).to_string()
                })
                .collect();
            let fusion = Self::fusion_label(&lane.model, &lane.provider).unwrap_or("Fusion");
            return (format!("{fusion} ({})", names.join(" · ")), String::new());
        }
        let provider = self.providers().find(|p| p["id"] == lane.provider.as_str());
        let provider = provider.map(|p| text_of(p, "name")).unwrap_or_default();
        (self.model_called(&lane.model, &lane.provider), provider)
    }

    fn mark_move(&mut self, key: usize) {
        let Some(conv) = self.known(key) else {
            return;
        };
        if self.subagent(conv).is_some() {
            return;
        }
        let now = Lane::of(conv);
        let was = conv.lane.clone().filter(|was| !was.same(&now));
        let earlier = conv.turns.len() > 1;
        let taken = conv.turns.last().is_none_or(|t| {
            t.moved.is_some()
                || matches!(t.items.first().map(|i| &i.kind), Some(Kind::Notice { text, .. })
                    if text.starts_with(model::SWITCHED))
        });
        let moved = was.filter(|_| earlier && !taken).map(|was| {
            let ((from, old), (to, new)) = (self.lane_called(&was), self.lane_called(&now));
            let on = |model: String, provider: String| match old == new || provider.is_empty() {
                true => model,
                false => format!("{model} on {provider}"),
            };
            let stop = |lane: &Lane, name| model::Stop {
                provider: lane.provider.clone(),
                model: lane.model.clone(),
                name,
                level: lane.level(),
            };
            let from = stop(&was, on(from, old.clone()));
            let to = stop(&now, on(to, new.clone()));
            let tuned = from.tuned(&to);
            let said = match tuned {
                true => format!("{} changed from {} to {}", to.name, from.pace(), to.pace()),
                false => format!("Switched from {} to {}", from.name, to.name),
            };
            let before = conv.turns.iter().rev().find_map(|t| t.moved.as_ref());
            let mut path = before.map(|m| m.path.clone()).unwrap_or_default();
            path.retain(|s| {
                [&from, &to]
                    .iter()
                    .all(|e| (&e.provider, &e.model) != (&s.provider, &s.model))
            });
            path.extend([from, to]);
            model::Moved {
                said,
                cold: if tuned { 0. } else { conv.usage.carried() },
                path,
            }
        });
        if let Some(conv) = self.by_key(key) {
            conv.lane = Some(now);
            if moved.is_some()
                && let Some(turn) = conv.turns.last_mut()
            {
                turn.moved = moved;
                crate::limits::moved(conv.session.as_deref(), turn);
            }
        }
    }

    pub fn model_name(&self, conv: &Conv) -> String {
        self.model_called(&conv.model, &conv.provider)
    }

    pub fn model_called(&self, model: &str, provider: &str) -> String {
        if let Some(name) = Self::fusion_label(model, provider) {
            return name.into();
        }
        let of = (model.to_string(), provider.to_string());
        if let Some(name) = self.names.borrow().get(&of) {
            return name.clone();
        }
        let matching = |p: &&Value| provider.is_empty() || p["id"] == provider;
        let known: Vec<&Value> = self
            .providers()
            .filter(matching)
            .chain(self.providers())
            .flat_map(|p| p["models"].as_array().into_iter().flatten())
            .collect();
        let name = names::called(model, &known);
        self.names.borrow_mut().insert(of, name.clone());
        name
    }

    pub fn move_pick(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.command_picker_move(by, cx) {
            return true;
        }
        if self.step_gallery(0, by, cx) {
            return true;
        }
        let Some(picker) = self.picker.as_mut().filter(|p| !p.shown.is_empty()) else {
            return false;
        };
        let n = picker.shown.len() as isize;
        picker.at = (picker.at as isize + by).rem_euclid(n) as usize;
        picker.scroll.scroll_to_item(picker.row());
        self.sync(cx);
        true
    }

    pub(crate) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let act = self
            .picker
            .as_ref()
            .and_then(|p| p.shown.get(p.at))
            .map(|c| c.act.clone());
        match act {
            Some(act) => {
                self.act(act, window, cx);
                true
            }
            None => false,
        }
    }

    pub fn settle_ghosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..self.talks.len() {
            let ghost = self
                .known(self.talks[side].key)
                .and_then(|c| c.ghost.clone());
            let talk = &mut self.talks[side];
            if talk.offered == ghost {
                continue;
            }
            let hint = match &ghost {
                Some(text) => format!("{text}  (Tab)"),
                None => ASK.to_string(),
            };
            talk.offered = ghost;
            talk.composer.clone().update(cx, |c, cx| {
                c.set_placeholder(hint, window, cx);
            });
        }
    }

    pub fn take_ghost(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let talk = &self.talks[self.at];
        let composer = talk.composer.read(cx);
        if !composer.value().is_empty() || !composer.focus_handle(cx).is_focused(window) {
            return false;
        }
        let key = talk.key;
        let Some(text) = self.by_key(key).and_then(|c| c.ghost.take()) else {
            return false;
        };
        self.fill(&text, window, cx);
        cx.notify();
        true
    }

    pub fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slash = self
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Slash)
            .and_then(|p| p.shown.get(p.at))
            .filter(|c| {
                matches!(c.act, Act::Slash(_))
                    || c.title
                        .strip_prefix('/')
                        .is_some_and(|n| self.command_args.contains_key(&n.to_lowercase()))
            })
            .map(|c| c.title.clone());
        match slash {
            Some(title) => {
                self.picker = None;
                self.fill(&format!("{title} "), window, cx);
                self.typed(window, cx);
            }
            None => {
                self.accept(window, cx);
            }
        }
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_lens_menu(cx) || self.put_down(window, cx) {
            return;
        }
        if self.command_modal_dismiss(window, cx) {
            return;
        }
        if self.undo_dismiss(window, cx) {
            return;
        }
        if self.settings.is_some() && self.picker.is_none() && self.confirm.is_some() {
            self.act(Act::Confirm(None), window, cx);
            return;
        }
        if self.picker.is_none() && self.renaming.is_none() && self.find_close(window, cx) {
            return;
        }
        use crate::float::Showing;
        let shown = [Showing::Subagent, Showing::Pictures, Showing::Job];
        if let Some(what) = shown.into_iter().find(|what| self.in_front(*what)) {
            self.close_float(what, cx);
            self.refocus(window, cx);
            cx.notify();
            return;
        }
        if self.job.take().is_some() {
            self.sync(cx);
        } else if self.renaming.take().is_some()
            || self.detail.take().is_some()
            || self.limits.take().is_some()
        {
            self.refocus(window, cx);
            cx.notify();
        } else if self.review.open() && self.picker.is_none() {
            self.close_note(window, cx);
        } else if self.search_inside() {
            self.shut(window, cx);
        } else if let Some(picker) = self.picker.take() {
            if picker.kind.inline() {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                self.dismissed = if picker.kind == Kinds::Slash {
                    value.to_string()
                } else {
                    let before = value.get(..composer.cursor()).unwrap_or_default();
                    before
                        .rsplit(char::is_whitespace)
                        .next()
                        .unwrap_or_default()
                        .into()
                };
            }
            self.refocus(window, cx);
            self.sync(cx);
        } else if let Some((studio, _)) = self
            .studio
            .as_ref()
            .filter(|s| s.0.read(cx).holds_focus(window, cx))
        {
            studio
                .clone()
                .update(cx, |studio, cx| studio.escape(window, cx));
        } else if let Some(open) = self
            .swatches
            .iter()
            .map(|s| &s.1)
            .find(|s| s.read(cx).is_open())
        {
            open.update(cx, |state, cx| state.set_open(false, cx));
            self.refocus(window, cx);
        } else if let Some(browser) = &self.browser
            && self.pane == Some("browser")
            && !self.home
            && self.settings.is_none()
            && browser.update(cx, |browser, cx| browser.escape(window, cx))
        {
        } else if self.settings.is_some() {
            self.act(Act::Shut, window, cx);
        } else if !self.home && self.conv().warned.is_some() && self.cold(self.at).is_some() {
            self.conv_mut().warned = None;
            cx.notify();
        } else if self.conv().running && !self.home {
            self.act(Act::Stop, window, cx);
        } else if self.drawer {
            self.drawer = false;
            cx.notify();
        } else if self.pane.is_some() && !self.home {
            self.act(Act::Unpane, window, cx);
        } else if self.zen {
            self.zen = false;
            cx.notify();
        }
    }

    pub fn turn_dial(&mut self, at: usize, cx: &mut Context<Self>) {
        let last = self.efforts().len().saturating_sub(1);
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        match picker.kind {
            Kinds::Efforts => picker.at = at.min(last),
            Kinds::Part(_) => picker.level = at.min(last),
            _ => return,
        }
        cx.notify();
    }

    pub fn set_dial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = match &self.picker {
            Some(picker) if picker.kind == Kinds::Efforts => picker.at,
            Some(picker) if matches!(picker.kind, Kinds::Part(_)) => picker.level,
            _ => return,
        };
        if let Some(effort) = self.efforts().get(at)
            && *effort != self.conv().effort
        {
            let (key, effort) = (self.conv().key, effort.clone());
            if self.tune(key, None, Some(&effort), window, cx)
                || self.refuse(key, "Change the effort", window, cx)
            {
                return;
            }
            self.set_effort(key, effort, window, cx);
        }
    }

    fn set_effort(
        &mut self,
        key: usize,
        effort: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = json!({"type": "set_model", "effort": effort});
        if self.send(key, "set_model", row, window, cx)
            && let Some(conv) = self.by_key(key)
        {
            conv.effort = effort;
            cx.notify();
        }
    }

    pub fn open_picker(&mut self, kind: Kinds, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            Kinds::Subagents if !plugins::owned(Owner::Subagents) => return,
            Kinds::Machines | Kinds::Roam if !self.prefs.shows("machines") => return,
            _ => {}
        }
        if self.picker.as_ref().is_some_and(|p| p.kind == kind) {
            return self.dismiss(window, cx);
        }
        if kind == Kinds::Split {
            self.home = false;
            self.settings = None;
        }
        self.drawer = false;
        self.near = false;
        if matches!(kind, Kinds::Efforts | Kinds::Part(_)) {
            self.settings = None;
        }
        if matches!(kind, Kinds::Efforts | Kinds::Models | Kinds::Part(_)) {
            self.home = self.home && self.boxed;
        }
        if kind == Kinds::Efforts {
            if !self.tunes(self.conv()) {
                return self.sync(cx);
            }
            let at = self.efforts().iter().position(|e| *e == self.conv().effort);
            self.picker = Some(Picker {
                retry_turn: None,
                kind,
                slash_cmd: None,
                all: Vec::new(),
                shown: Vec::new(),
                at: at.unwrap_or(usize::MAX),
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
            self.dial_focus.focus(window, cx);
            return self.sync(cx);
        }
        if kind == Kinds::Everything {
            self.load_older(cx);
        }
        if kind == Kinds::Folders && self.picker.is_none() {
            self.settle_place();
        }
        if kind == Kinds::Branches {
            self.load_branches(cx);
        }
        let all = self.choices(kind, cx);
        let level = self.efforts().iter().position(|e| *e == self.conv().effort);
        self.picker = Some(Picker {
            retry_turn: None,
            kind,
            slash_cmd: None,
            shown: Vec::new(),
            all,
            at: 0,
            scroll: ScrollHandle::new(),
            seek: None,
            lane: String::new(),
            level: level.unwrap_or(usize::MAX),
        });
        if let Some(picker) = &mut self.picker {
            picker.shown = picker.opening();
        }
        if kind == Kinds::Models {
            self.load_catalog_live(cx);
        } else if matches!(kind, Kinds::Everything | Kinds::Fallbacks) {
            self.load_catalog(cx);
        }
        if kind == Kinds::Accounts {
            self.load_accounts(cx);
            self.load_catalog(cx);
            self.refill(kind, cx);
        }
        let secret = kind == Kinds::Connect && self.join_secret();
        self.search.update(cx, |s, cx| {
            let hint = match kind {
                Kinds::Connect => self.join_hint(),
                Kinds::Models => "Search models and providers",
                Kinds::Fallbacks | Kinds::Part(_) => "Search models",
                Kinds::Accounts => "Account",
                Kinds::Efforts => "Effort",
                Kinds::Folders => "Folder",
                Kinds::Extra => "Folder to add",
                Kinds::Move => "Move this chat to",
                Kinds::Branches => "Branch",
                Kinds::Machines => "user@host",
                Kinds::Runs => "Runs on",
                Kinds::Roam => "Folder on the machine",
                Kinds::Password => "Password",
                Kinds::TextFonts | Kinds::CodeFonts => "Font",
                Kinds::Themes => "Theme",
                Kinds::Bindable | Kinds::Placeable => "Command",
                Kinds::Looks => "Look",
                Kinds::Split => "Chat or panel",
                Kinds::Subagents => "Search subagents",
                Kinds::Undo => "Undo to",
                Kinds::History => "Earlier messages",
                Kinds::Stash => "Stashed messages",
                Kinds::Everything => "Search chats and commands",
                _ => "Search",
            };
            s.set_placeholder(hint.to_string(), window, cx);
            s.set_value("", window, cx);
            s.set_masked(kind == Kinds::Password || secret, window, cx);
            s.focus(window, cx);
        });
        match kind {
            Kinds::Models | Kinds::Themes | Kinds::Part(_) => self.narrow("", cx),
            _ => self.sync(cx),
        }
    }

    pub fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        if let Act::StopSubagents(runs) = act {
            return self.stop_subagents(runs, cx);
        }
        let mut split = self.split.take();
        let retry_turn = self.picker.as_ref().and_then(|p| p.retry_turn);
        let picked = self.picker.as_ref().map(|p| p.kind);
        if let Some(picker) = self.picker.take() {
            if picker.kind == Kinds::Slash {
                self.fill("", window, cx);
            }
            split = split.filter(|_| picker.kind == Kinds::Split);
            self.refocus(window, cx);
        }
        self.recording = None;
        if self.guarded(&act) {
            let said = "Save or cancel the theme you are editing first.";
            return complain(said.into(), window, cx);
        }
        self.undo.take_if(|u| u.asking());
        if !matches!(
            act,
            Act::Sidebar
                | Act::Pin(_)
                | Act::Pick(_)
                | Act::Rename(_)
                | Act::Renamed
                | Act::Archive(_)
                | Act::Archived
                | Act::Place(_)
        ) {
            self.drawer = false;
        }
        let key = self.talks[self.at].key;
        match act {
            Act::Home if self.prefs.shows("inbox") => self.go_home(window, cx),
            Act::Home => {}
            Act::Show(key) => match self.known(key).map(|c| c.session.clone()) {
                Some(Some(id)) => return self.act(Act::Open(id), window, cx),
                Some(None) => match self.side_of(key) {
                    Some(side) => {
                        self.home = false;
                        self.settings = None;
                        self.at = side;
                        self.refocus(window, cx);
                    }
                    None => self.show(0, key, window, cx),
                },
                None => {
                    if let Some(leaf) = self.leaf_of(key).cloned() {
                        return self.show_leaf(leaf, window, cx);
                    }
                }
            },
            Act::Pane(id) => {
                if id == "browser" && !plugins::owned(Owner::Browser) {
                    return;
                }
                let mut open = !self.home && self.settings.is_none() && self.pane == Some(id);
                if id == "jobs" {
                    open &= self.jobs_side == self.at;
                    self.jobs_side = self.at;
                }
                self.home = false;
                self.settings = None;
                self.pane = (!open).then_some(id);
                self.unfollow(open);
                self.review.pr.stale = true;
                self.review.reading = None;
                self.refresh_changes(cx);
                self.refocus(window, cx);
                if id == "browser" && !open {
                    self.open_browser(window, cx);
                }
            }
            Act::Visit(url) => {
                if !plugins::owned(Owner::Browser) {
                    return cx.open_url(&url);
                }
                self.home = false;
                self.settings = None;
                self.pane = Some("browser");
                self.refocus(window, cx);
                let browser = self.open_browser(window, cx);
                browser.update(cx, |browser, cx| browser.visit(url, window, cx));
            }
            Act::Page(id) => self.show_page(id, window, cx),
            Act::PagePane(id) => {
                self.pages.pane = Some(id);
                self.pane = None;
                self.act(Act::Pane("plugin"), window, cx);
            }
            Act::PageJump(n) => self.page_jump(n, cx),
            Act::Job(id, side, text) => self.start_job(&id, side, text, window, cx),
            Act::Shown(id, on) => {
                let off = (!on).then(|| json!(false));
                self.save(&["show", &id], off, window, cx)
            }
            Act::PageDo(id, argv, sure) => self.page_do(id, argv, sure, window, cx),
            Act::PageEdit(id, argv, text, hint) => self.page_edit(id, argv, text, hint, window, cx),
            Act::PageTerminal(line) => self.type_in_terminal(format!("{line}\r"), window, cx),
            Act::PageSub(id, argv) => self.page_sub(id, argv, window, cx),
            Act::PagePick(id, argv, folder) => self.page_pick(id, argv, folder, window, cx),
            Act::PageRun(chat, line) => self.page_run_in(chat, line, window, cx),
            Act::PageFold(id) => self.page_fold(id, cx),
            Act::PageAgain(id) => self.page_again(id, cx),
            Act::Draft(text) => {
                self.act(Act::New, window, cx);
                self.fill(&text, window, cx);
                self.typed(window, cx);
            }
            Act::Unfold(path) => self.unfold(path, cx),
            Act::Enlarge(path) => {
                let shown = crate::lens::sized(&[path]);
                if !shown.is_empty() {
                    self.magnify(shown, 0, window, cx);
                }
            }
            Act::Keep(path) => self.keep_picture(path, cx),
            Act::Play(path) => self.play(path, window, cx),
            Act::File(path) => {
                let path = remote::placed(&self.conv().cwd, path);
                if stage::plays(&path) {
                    return self.play(path, window, cx);
                }
                self.home = false;
                self.settings = None;
                self.pane = Some("file");
                self.view_file(path, cx);
                self.refocus(window, cx);
            }
            Act::Line(path, line) => {
                self.act(Act::File(path), window, cx);
                self.goto = Some(line);
            }
            Act::Reveal(path) if remote::far(&path) => {
                complain(remote::NOT_YET.into(), window, cx);
            }
            Act::Reveal(path) => cx.open_with_system(&path),
            Act::Edit(path) => self.edit(&path, window, cx),
            Act::Add(path) => {
                self.at = 0;
                self.attach(&[path], window, cx);
            }
            Act::Placeable => self.open_picker(Kinds::Placeable, window, cx),
            Act::Unpane => {
                self.pane = None;
                self.unfollow(true);
                self.refocus(window, cx);
            }
            Act::Beside(_) | Act::Below(_) | Act::BesideNew => {
                let (from, way) = split.unwrap_or(match act {
                    Act::Below(_) => (self.at, Way::Down),
                    _ => (self.at, Way::Right),
                });
                self.home = false;
                self.settings = None;
                let id = match act {
                    Act::Beside(id) | Act::Below(id) => Some(id),
                    _ => None,
                };
                if let Some(side) = id.as_ref().and_then(|id| self.session_side(id)) {
                    self.at = side;
                    self.refocus(window, cx);
                } else if let Some(side) = self.widen(from, way, window, cx) {
                    let cwd = self.conv_at(from).cwd.clone();
                    match id {
                        Some(id) => self.show_session(side, &id, window, cx),
                        None => self.open_blank(side, cwd, window, cx),
                    }
                    if self.talks[side].key == 0 {
                        self.vacate(side);
                    }
                }
            }
            Act::Split(way) => {
                self.split = Some((self.at, way));
                if self.pane.take().is_some() {
                    self.unfollow(true);
                }
                return self.open_picker(Kinds::Split, window, cx);
            }
            Act::Leave(side) => self.close_side(side, window, cx),
            Act::Subagent(_) if !plugins::owned(Owner::Subagents) => {}
            Act::Subagent(run)
                if picked == Some(Kinds::Subagents)
                    && self.subagents.iter().any(|s| s.running && s.run == run) =>
            {
                self.inspect_subagent(&run, window, cx)
            }
            Act::Subagent(run) => self.open_subagent(&run, window, cx),
            Act::Main => {
                if let Some(id) = self
                    .main
                    .clone()
                    .filter(|id| self.of_session(id).is_some() || kept(id))
                {
                    return self.act(Act::Open(id), window, cx);
                }
                if let Some(key) = self.making.filter(|key| self.known(*key).is_some()) {
                    return self.act(Act::Show(key), window, cx);
                }
                self.apart = true;
                let cwd = reading_dir(&home());
                self.show_new(0, cwd, window, cx);
                self.making = Some(self.talks[0].key);
            }
            Act::New => {
                self.apart = true;
                let cwd = reading_dir(&worktree::project_of(&self.conv_at(0).cwd));
                let cwd = self.new_folder(cwd);
                self.show_new(0, cwd, window, cx);
                self.find_folder(window, cx);
            }
            Act::Open(id) => {
                self.trail.truncate(self.place + 1);
                for next in self
                    .conv_at(0)
                    .session
                    .clone()
                    .into_iter()
                    .chain([id.clone()])
                {
                    if self.trail.last() != Some(&next) {
                        self.trail.push(next);
                    }
                }
                self.place = self.trail.len() - 1;
                self.show_session(0, &id, window, cx)
            }
            Act::Go(by) => {
                if let Some(to) = self.onward(by) {
                    if let Some(here) = self.conv_at(0).session.clone()
                        && self.trail.get(self.place) != Some(&here)
                    {
                        self.trail.truncate(self.place + 1);
                        self.trail.push(here);
                    }
                    self.place = to;
                    let id = self.trail[to].clone();
                    self.show_session(0, &id, window, cx)
                }
            }
            Act::Isolate => {
                let key = self.talks[0].key;
                if let Some(conv) = self.by_key(key) {
                    conv.isolate = !conv.isolate;
                }
                cx.notify();
            }
            Act::Branch(name, create) => {
                if self.branch.as_ref() == Some(&name) {
                    return;
                }
                let cwd = self.conv_at(0).cwd.clone();
                if self.convs.iter().any(|c| c.running && c.cwd == cwd) {
                    window.push_notification(
                        Notification::new()
                            .message("A chat is working in this folder. Switch when it is done.")
                            .with_type(NotificationType::Warning),
                        cx,
                    );
                    return;
                }
                let task = cx
                    .background_executor()
                    .spawn(async move { git::switch(&cwd, &name, create) });
                cx.spawn_in(window, async move |this, cx| {
                    let done = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Err(e) = done {
                            window.push_notification(
                                Notification::new()
                                    .message(e)
                                    .with_type(NotificationType::Error),
                                cx,
                            );
                        }
                        this.refresh_changes(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            Act::Folder(cwd) => {
                self.moved_to(&cwd);
                if !self.conv().blank() {
                    self.open_blank(self.at, cwd, window, cx);
                    return self.sync(cx);
                }
                let side = self.at;
                let conv = self.conv_mut();
                let old = conv.slot();
                conv.release();
                conv.session = None;
                if remote::machine(&conv.cwd) != remote::machine(&cwd) {
                    conv.model.clear();
                    conv.provider.clear();
                    conv.effort.clear();
                    conv.account = Value::Null;
                }
                conv.cwd = cwd;
                conv.trouble = None;
                self.redraft(old, String::new(), cx);
                self.remember(side, cx);
                self.refresh_changes(cx);
                self.save_window(cx);
                self.reread(key, cx);
            }
            Act::Browse => self.browse(true, window, cx),
            Act::BrowseExtra => self.browse_extra(false, window, cx),
            Act::BrowseMove => self.browse_extra(true, window, cx),
            Act::Move(to) => return self.move_chat(&to, window, cx),
            Act::Repo(top) => self.repo_picked(top, cx),
            Act::AddFolder(folder) => self.set_folder(folder, true, window, cx),
            Act::DropFolder(folder) => self.set_folder(folder, false, window, cx),
            Act::Machine(_) | Act::RunOn(_) | Act::Roam(..) | Act::Mend(..)
                if !self.prefs.shows("machines") => {}
            Act::Machine(name) => return self.roam(name, String::new(), window, cx),
            Act::RunOn(place) => return self.run_on(place, window, cx),
            Act::Roam(name, path) => return self.roam(name, path, window, cx),
            Act::Mend(name, cure) => return self.mend(name, cure, window, cx),
            Act::Connect(id) => return self.connect(id, window, cx),
            Act::RefreshModels(id) => {
                self.wanted_lane = Some(id.clone());
                self.open_picker(Kinds::Models, window, cx);
                return self.show_lane(id, window, cx);
            }
            Act::Join(typed) => return self.join(typed, window, cx),
            Act::CopyKey => return self.copy_key(window, cx),
            Act::Disconnect(id) => return self.disconnect(id, window, cx),
            Act::Link(url) => cx.open_url(&url),
            Act::Attach => self.browse(false, window, cx),
            Act::Model(ref provider, ref model)
                if self.tune(key, Some((provider, model)), None, window, cx) => {}
            Act::Effort(ref effort) if self.tune(key, None, Some(effort), window, cx) => {}
            Act::Model(..) if self.refuse(key, "Change the model", window, cx) => {}
            Act::Effort(_) if self.refuse(key, "Change the effort", window, cx) => {}
            Act::Fast(_) if self.refuse(key, "Change the speed", window, cx) => {}
            Act::Part(..) if self.refuse(key, "Change the model", window, cx) => {}
            Act::Model(provider, model) if self.lent().any(|p| p["id"] == provider.as_str()) => {
                return self.bring_model(provider, model, window, cx);
            }
            Act::Model(provider, model) => {
                self.choose_model_part(key, Act::Model(provider, model), retry_turn, window, cx)
            }
            Act::Effort(effort) => self.set_effort(key, effort, window, cx),
            Act::Part(provider, slot, option) => self.choose_model_part(
                key,
                Act::Part(provider, slot, option),
                retry_turn,
                window,
                cx,
            ),
            Act::Fast(on) => {
                let row = json!({"type": "set_model", "fast": on});
                if self.send(key, "set_model", row, window, cx)
                    && let Some(conv) = self.by_key(key)
                {
                    conv.fast = on;
                }
            }
            Act::Pick(kind) => return self.open_picker(kind, window, cx),
            Act::Sidebar => {
                if window.viewport_size().width < px(NARROW) {
                    self.drawer = !self.drawer;
                } else {
                    self.sidebar = !self.sidebar;
                    self.save_window(cx);
                }
            }
            Act::Zen => {
                self.zen = !self.zen;
                cx.notify();
            }
            Act::Tabbed(id) => {
                self.apart = true;
                return self.act(Act::Open(id), window, cx);
            }
            Act::CloseTab(key) => {
                let Some(at) = self.tabs.iter().position(|k| *k == key) else {
                    return;
                };
                let front = self.front();
                self.tabs.remove(at);
                self.unpark(key);
                let near = self.tabs.get(at).or(self.tabs.last()).copied();
                if let Some(leaf) = self.leaf_of(key).cloned() {
                    self.drop_leaf(&leaf);
                    if let Some(near) = near.filter(|_| front == key) {
                        self.act(Act::Show(near), window, cx);
                    }
                    return self.save_window(cx);
                }
                let session = self.by_key(key).and_then(|conv| {
                    conv.drawer = None;
                    conv.session.clone()
                });
                if let Some(id) = session {
                    self.closed.retain(|c| *c != id);
                    self.closed.push(id);
                }
                if let Some(side) = self.side_of(key).filter(|_| self.grid.many()) {
                    self.close_side(side, window, cx);
                    if front == key {
                        return self.save_window(cx);
                    }
                } else if self.talks[0].key == key {
                    let (left, right) = self.tabs.split_at(at);
                    let next = (right.iter().chain(left.iter().rev()).copied())
                        .find(|k| self.known(*k).is_some());
                    self.at = 0;
                    match next {
                        Some(next) => self.act(Act::Show(next), window, cx),
                        None => {
                            self.apart = true;
                            let cwd = self.conv_at(0).cwd.clone();
                            self.show_new(0, cwd, window, cx);
                        }
                    }
                }
                let then = if front == key { near } else { Some(front) };
                if let Some(then) = then.filter(|k| self.leaf_of(*k).is_some()) {
                    self.act(Act::Show(then), window, cx);
                }
                self.save_window(cx);
            }
            Act::CloseOtherTabs(keep) => {
                if !self.tabs.contains(&keep) {
                    return;
                }
                let others: Vec<usize> = self.tabs.iter().copied().filter(|k| *k != keep).collect();
                for other in others {
                    let session = self.by_key(other).and_then(|conv| {
                        conv.drawer = None;
                        conv.session.clone()
                    });
                    if let Some(id) = session {
                        self.closed.retain(|c| *c != id);
                        self.closed.push(id);
                    }
                }
                self.tabs.retain(|k| *k == keep);
                self.parked.clear();
                self.leaves.retain(|l| l.0 == keep);
                if self.front() != keep || self.talks[0].key != keep {
                    if let Some(side) = self.side_of(keep) {
                        self.close_side(side, window, cx);
                    }
                    self.at = 0;
                    self.act(Act::Show(keep), window, cx);
                }
                self.save_window(cx);
            }
            Act::Jump(turn) => {
                if let Some(item_ix) = self.turn_start(turn) {
                    self.scroll_row(item_ix);
                }
            }
            Act::Rename(id) => {
                let title = self.sessions.iter().find(|s| s.id == id);
                let title = title.map(|s| s.title.clone()).unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
                let heard = cx.subscribe_in(
                    &input,
                    window,
                    |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::PressEnter { .. } => this.act(Act::Renamed, window, cx),
                        InputEvent::Blur => this.act(Act::Renamed, window, cx),
                        _ => {}
                    },
                );
                self.renaming = Some((id, input.clone(), heard));
                cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                    let _ = cx.update(|window, cx| {
                        input.update(cx, |input, cx| {
                            input.focus(window, cx);
                            let end = input.value().len();
                            input.set_selected_range(0..end, cx);
                        })
                    });
                })
                .detach();
            }
            Act::Renamed => {
                if let Some((id, input, _)) = self.renaming.take() {
                    let said = input.read(cx).value().to_string();
                    if !self.rename_far(&id, &said, window, cx) {
                        self.rename(&id, &said, window, cx);
                    }
                    self.refocus(window, cx);
                }
            }
            Act::Aside(job, id) => return self.aside(id, job, window, cx),
            Act::Archive(id) => {
                let back = self.archived.remove(&id);
                if !back {
                    self.snoozed.remove(&id);
                    self.archived.insert(id);
                }
                flash::show(if back { "Restored" } else { "Archived" }, cx);
                self.save_window(cx);
            }
            Act::RemoveWorktree(id) => self.remove_worktree(&id, window, cx),
            Act::Archived => {
                self.show_archived = !self.show_archived;
                self.show_snoozed = false;
            }
            Act::Snooze(id, until) if self.prefs.shows("snooze") => self.snooze(id, until, cx),
            Act::Snooze(..) => {}
            Act::Snoozed => {
                self.show_snoozed = !self.show_snoozed;
                self.show_archived = false;
            }
            Act::Place(place) => {
                self.machines.show(place);
                self.settings = None;
                self.drawer = window.viewport_size().width < px(NARROW);
                self.sidebar = true;
            }
            Act::Pin(id) => {
                match self.pinned.iter().position(|p| *p == id) {
                    Some(at) => {
                        self.pinned.remove(at);
                    }
                    None => self.pinned.push(id),
                }
                self.save_window(cx);
            }
            Act::Settings => {
                let act = match self.settings {
                    None | Some(Tab::Plugins) => Act::Tab(self.settled),
                    Some(_) => Act::Shut,
                };
                return self.act(act, window, cx);
            }
            Act::Shut => return self.shut(window, cx),
            Act::Plugin(name) => {
                let plugin = self.plugins.iter().find(|p| p.name == name);
                let title = plugin.map_or(name.clone(), |p| p.title.clone());
                self.finder
                    .update(cx, |i, cx| i.set_value(title, window, cx));
                self.shelf = false;
                self.optioned = BTreeSet::from([name]);
                self.act(Act::Tab(Tab::Plugins), window, cx);
            }
            Act::Account(what) => self.account(what, window, cx),
            Act::Fallback(what) => self.change_fallbacks(what, cx),
            Act::Tab(tab) => {
                if tab == Tab::Spend && !plugins::owned(Owner::Spend) {
                    return;
                }
                self.settings = Some(tab);
                if matches!(tab, Tab::Accounts | Tab::Plugins) {
                    self.load_accounts(cx);
                }
                if tab == Tab::Accounts {
                    self.load_fallbacks(cx);
                }
                if tab == Tab::Spend {
                    self.load_spend(cx);
                }
                self.refocus(window, cx);
            }
            Act::Set(at, value) => {
                self.save(&at, value, window, cx);
                if at == ["art"] || at == ["art_every"] {
                    crate::pictures::turned();
                }
                if at == ["isolate"] {
                    let on = self.prefs.flag(&["isolate"], false);
                    for conv in self.convs.iter_mut().filter(|c| c.blank()) {
                        conv.isolate = on && worktree::of(&conv.cwd).is_none();
                    }
                }
            }
            Act::Wear(id, dark) => self.wear(&id, dark, window, cx),
            Act::Theme(what) => self.themed(what, window, cx),
            Act::Basic(key, on) => {
                if let Err(e) = basics::save(key, on) {
                    complain(e, window, cx);
                } else if key == "intro" {
                    self.play_intro = on && plugins::owned(Owner::Intro);
                    if !self.play_intro {
                        self.intro_done = true;
                    }
                }
            }
            Act::Look(name) => {
                self.save(&["look"], name.map(|n| json!(n)), window, cx);
            }
            Act::SaveLook => {
                let name = self.look_name.read(cx).value().trim().to_string();
                match self.prefs.clone().save_look(&name) {
                    Ok(()) => {
                        self.look_name
                            .update(cx, |i, cx| i.set_value("", window, cx));
                        self.reload(window, cx);
                        flash::show("Saved", cx);
                    }
                    Err(e) => complain(e, window, cx),
                }
            }
            Act::Clear => match self.prefs.clone().clear() {
                Ok(()) => self.reload(window, cx),
                Err(e) => complain(e, window, cx),
            },
            Act::Uncolor => self.recolor(Map::new(), window, cx),
            Act::Record(id) => {
                self.recording = Some(id);
                self.refocus(window, cx);
            }
            Act::Unset(id) => self.save(&["keys", &id], None, window, cx),
            Act::Options(name) => {
                if !self.optioned.remove(&name) {
                    self.load_parts(&name, window, cx);
                    self.optioned.insert(name);
                }
                cx.notify();
            }
            Act::Change(verb, name) => self.change_plugin(verb, name, window, cx),
            Act::Shelf(on) => {
                self.shelf = on;
                cx.notify();
            }
            Act::Confirm(what) => {
                self.confirm = what;
                cx.notify();
            }
            Act::Choose(plugin, option, value) => {
                match plugins::choose(&plugin, &option, value) {
                    Ok(()) => self.renew(window, cx),
                    Err(e) => complain(e, window, cx),
                }
                self.reload(window, cx);
            }
            Act::Run(id) => return self.run(id, window, cx),
            Act::Stop if self.stop_subagent(window, cx) => {}
            Act::Stop if self.stoppable_elsewhere(self.at) => {
                self.stop_elsewhere(self.at, window, cx)
            }
            Act::Stop => {
                let conv = self.conv_mut();
                if conv.ready {
                    let sent = (0..conv.queued.len()).collect::<Vec<_>>();
                    conv.recall(&sent, Back::Edit);
                    conv.halting = conv.running;
                    conv.jumping = false;
                    let (sent, unsent) = std::mem::take(&mut conv.queued)
                        .into_iter()
                        .partition(|p| p.sent);
                    conv.queued = sent;
                    conv.post("interrupt", json!({"type": "interrupt"}));
                    self.put_back(key, unsent, window, cx);
                } else if conv.engine.is_some() {
                    self.lost(key, String::new(), window, cx);
                    self.conv_mut().trouble = None;
                }
            }
            Act::StopSubagents(_) => {}
            Act::Background => {
                self.conv_mut()
                    .post("background", json!({"type": "background"}));
            }
            Act::StopJob(id) => {
                self.at = self.jobs_side;
                self.conv_mut().stop_job(&id);
            }
            Act::Slash(line) if line == "btw" && picked == Some(Kinds::Slash) => {
                self.fill("/btw ", window, cx);
            }
            Act::Slash(line) => match self.route(&line) {
                Some(Route::Window(act)) => return self.act(act, window, cx),
                Some(Route::Terminal) => {
                    let said = slash::needs_terminal(&line);
                    window.push_notification(Notification::new().message(said), cx);
                }
                Some(Route::Engine) | None => {
                    if !self.holds_cold(&format!("/{line}"), cx) {
                        self.run_command(&line, window, cx);
                    }
                }
            },
            Act::Mention(path) => self.mention(&path, window, cx),
            Act::Recall(text, files) => self.bring(text, files, window, cx),
            Act::Unstash(line) => self.unstash(&line, window, cx),
            Act::Undo(t, i) => self.undo_to(self.at, (t, i), window, cx),
        }
        self.sync(cx);
    }

    pub fn fill(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.as_ref().is_some_and(|p| p.kind.inline()) {
            self.picker = None;
        }
        self.talks[self.at].composer.update(cx, |c, cx| {
            c.set_value(text.to_string(), window, cx);
            c.set_selected_range(text.len()..text.len(), cx);
            let line = text.matches('\n').count() as u32;
            let last = text.rsplit('\n').next().unwrap_or_default();
            let column = last.encode_utf16().count() as u32;
            c.set_cursor_position(Position::new(line, column), window, cx);
            c.focus(window, cx);
        });
        self.remember(self.at, cx);
    }

    fn mention(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        let before = value.get(..cursor).unwrap_or(&value);
        let after = value.get(cursor..).unwrap_or_default();
        let start = before.rfind(char::is_whitespace).map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        });
        let (kept, token) = before.split_at(start);
        let joint = if token.starts_with('@') { "" } else { token };
        let gap = if joint.is_empty() { "" } else { " " };
        let head = format!("{kept}{joint}{gap}@{path} ");
        self.fill(&format!("{head}{}", after.trim_start()), window, cx);
    }

    fn browse(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) if folder => {
                    if let Some(path) = paths.into_iter().next() {
                        this.act(Act::Folder(path), window, cx);
                    }
                }
                Ok(Ok(Some(paths))) => this.attach(&paths, window, cx),
                Ok(Err(_)) => complain(
                    match folder {
                        true => "The file chooser could not be opened. Type the folder's path instead.",
                        false => "The file chooser could not be opened. Drop the file on the window, or type @ and its name.",
                    }
                    .into(),
                    window,
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    fn browse_extra(&mut self, moves: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.into_iter().next() {
                        match moves {
                            true => this.move_chat(&folder.display().to_string(), window, cx),
                            false => this.set_folder(folder, true, window, cx),
                        }
                    }
                }
                Ok(Err(_)) => complain(
                    "The file chooser could not be opened. Type the folder's path instead.".into(),
                    window,
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    fn move_chat(&mut self, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        let conv = self.conv();
        let (key, from) = (conv.key, conv.cwd.clone());
        let (busy, session) = (
            conv.running || !conv.jobs.shown().is_empty(),
            conv.session.clone(),
        );
        if remote::far(&from) {
            return complain(remote::NOT_YET.into(), window, cx);
        }
        let to = to.trim().trim_matches(['"', '\'']);
        let place = match to.starts_with('~') {
            true => typed_folder(to),
            false => from.join(to).canonicalize().ok().filter(|p| p.is_dir()),
        };
        let Some(place) = place else {
            return complain(format!("There is no folder at {to}."), window, cx);
        };
        if place == from {
            let said = format!("This chat is already in {}.", folder_name(&place));
            return complain(said, window, cx);
        }
        let Some(session) = session.filter(|_| !self.conv().blank()) else {
            return self.act(Act::Folder(place), window, cx);
        };
        if self.refuse(key, "Move it", window, cx) {
            return;
        }
        if busy {
            let said = "Wait for Gray to finish, or stop it, before you move this chat.";
            return complain(said.into(), window, cx);
        }
        if let Some(conv) = self.by_key(key) {
            conv.release();
        }
        let ask = json!({"type": "relocate", "session": session, "cwd": place});
        let task = cx
            .background_executor()
            .spawn(async move { query(&home(), &[ask]) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let trouble = match &said {
                    Ok((_, answers)) if answers[0]["ok"] == true => None,
                    Ok((_, answers)) => Some(text_of(&answers[0], "error")),
                    Err(e) => Some(e.clone()),
                };
                if let Some(why) = trouble {
                    complain(format!("This chat could not be moved: {why}"), window, cx);
                    return this.reread(key, cx);
                }
                if let Some(row) = this.sessions.iter_mut().find(|s| s.id == session) {
                    row.cwd = place.clone();
                }
                if let Some(conv) = this.by_key(key).filter(|c| c.engine.is_none()) {
                    conv.cwd = place.clone();
                }
                let said = format!("Moved to {}.", folder_name(&place));
                window.push_notification(Notification::new().message(said), cx);
                this.refresh_changes(cx);
                this.save_window(cx);
                this.refresh_sessions(cx);
                this.reread(key, cx);
            });
        })
        .detach();
    }

    pub fn attach(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if self.send_files(paths, window, cx) {
            return;
        }
        if let [folder] = paths
            && folder.is_dir()
            && self.conv().turns.is_empty()
            && !self.conv().loading
        {
            return self.act(Act::Folder(folder.clone()), window, cx);
        }
        for path in paths {
            if parcel::picture(path) {
                let files = &mut self.conv_mut().files;
                if !files.contains(path) {
                    files.push(path.clone());
                }
            } else {
                let cwd = self.conv().cwd.clone();
                let shown = path
                    .strip_prefix(&cwd)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                self.mention(&shown, window, cx);
            }
        }
        self.sync(cx);
    }

    pub fn detach(&mut self, side: usize, at: usize, cx: &mut Context<Self>) {
        self.at = side;
        self.conv_mut().files.remove(at);
        self.sync(cx);
    }

    pub fn paste(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut taken = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let dir = crate::data_dir().join("pasted");
                    let ext = match image.format {
                        ImageFormat::Jpeg => "jpg",
                        ImageFormat::Webp => "webp",
                        ImageFormat::Gif => "gif",
                        ImageFormat::Png => "png",
                        _ => continue,
                    };
                    let path = dir.join(format!("{}.{ext}", model::now()));
                    if std::fs::create_dir_all(&dir)
                        .and_then(|_| std::fs::write(&path, &image.bytes))
                        .is_ok()
                    {
                        self.attach(&[path], window, cx);
                        taken = true;
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.attach(paths.paths(), window, cx);
                    taken = true;
                }
                ClipboardEntry::String(said) => {
                    taken |= self.paste_long(said.text(), window, cx);
                }
            }
        }
        taken
    }

    pub fn cold(&self, side: usize) -> Option<String> {
        let conv = self.conv_at(side);
        if conv.running || !self.prefs.flag(&["warn_cold"], true) || self.subagent(conv).is_some() {
            return None;
        }
        if let Some(was_lapsed) = conv.switch_confirmed
            && (was_lapsed || !conv.usage.cache_lapsed())
        {
            return None;
        }
        conv.usage.cold(&conv.provider, &conv.model)
    }

    fn holds_cold(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let resend = match text.starts_with('/') {
            false => Some(Resend::Message),
            true => retries(text).then_some(Resend::Retry),
        };
        let held = resend.filter(|resend| {
            self.conv().warned != Some(*resend)
                && !self.held_elsewhere(self.conv().key)
                && self.cold(self.at).is_some()
        });
        self.conv_mut().warned = held;
        if held.is_some() {
            self.picker = None;
            cx.notify();
        }
        held.is_some()
    }

    pub fn send_anyway(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.conv().warned == Some(Resend::Retry) && !retries(&self.typed_in(side, cx)) {
            self.act(Act::Slash("retry".into()), window, cx)
        } else {
            self.submit(window, cx)
        }
    }

    pub fn carry_on(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.awaits_files(false, window, cx) {
            return;
        }
        let mut line = format!("continue {}", self.typed_in(side, cx).trim());
        let conv = self.conv_mut();
        conv.warned = None;
        for file in std::mem::take(&mut conv.files) {
            let file = remote::split(&file).map_or(file, |(_, path)| path);
            line.push_str(&format!("\n{}", file.display()));
        }
        self.fill("", window, cx);
        self.run_command(&line, window, cx);
        self.sync(cx);
        let talk = &mut self.talks[side];
        talk.slack = px(0.);
        talk.place = None;
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
    }

    pub fn choose(&mut self, side: usize, said: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        let draft = self.typed_in(side, cx);
        if draft.trim().is_empty() {
            self.fill(said, window, cx);
            return self.submit(window, cx);
        }
        let files = std::mem::take(&mut self.conv_mut().files);
        self.fill(said, window, cx);
        self.submit(window, cx);
        if self.typed_in(side, cx).is_empty() {
            self.conv_mut().files = files;
            self.fill(&draft, window, cx);
            return self.sync(cx);
        }
        self.stash_away(draft, files, window, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finish_job(true, cx) {
            return;
        }
        self.keep_note(cx);
        let named = |line: &str| self.route(line).is_some();
        let typed = self.typed_in(self.at, cx).trim().to_string();
        let exact = typed.strip_prefix('/').is_some_and(named);
        let arg_empty = typed.split_once(char::is_whitespace).is_none();
        let choosing = |p: &Picker| {
            p.kind.inline()
                && !(p.slash_cmd.is_none() && exact && p.at == 0)
                && !(p.slash_cmd.is_some() && arg_empty && p.at == 0)
        };
        if self.picker.as_ref().is_some_and(choosing) && self.accept(window, cx) {
            return;
        }
        let text = self.talks[self.at]
            .composer
            .read(cx)
            .value()
            .trim()
            .to_string();
        if text.is_empty() && self.conv().bare() || self.conv().loading {
            return;
        }
        if self.adrift(self.conv().key, window, cx) {
            return;
        }
        if self.awaits_files(true, window, cx) || self.holds_cold(&text, cx) {
            return;
        }
        if self.isolating(&text, window, cx) {
            return;
        }
        self.recall = None;
        recall::record(&text, &self.conv().files);
        self.bring_back(self.conv().key, cx);
        if self.steer(self.conv().key, text.clone(), window, cx) {
            return self.sync(cx);
        }
        if let Some(line) = text.strip_prefix('/') {
            let name = line.split_whitespace().next().unwrap_or_default();
            let asked = !name.is_empty() && !name.contains('/');
            let route = self.route(line);
            if let Some(route) = route.or(asked.then_some(Route::Engine)) {
                if matches!(route, Route::Engine) {
                    let key = self.talks[self.at].key;
                    if self.refuse(key, &format!("Run /{name}"), window, cx) {
                        return;
                    }
                }
                self.picker = None;
                self.fill("", window, cx);
                match route {
                    Route::Window(act) => return self.act(act, window, cx),
                    Route::Engine => self.run_command(line, window, cx),
                    Route::Terminal => {
                        let said = slash::needs_terminal(line);
                        window.push_notification(Notification::new().message(said), cx);
                    }
                }
                self.sync(cx);
                return;
            }
        }
        let key = self.talks[self.at].key;
        let held = self.held_elsewhere(key);
        if self.unconfigured && !held {
            return self.act(Act::Pick(Kinds::Models), window, cx);
        }
        if !held && !self.ensure_engine(key, window, cx) {
            self.sync(cx);
            return;
        }
        self.home = false;
        let side = self.at;
        let conv = self.conv_mut();
        let files = std::mem::take(&mut conv.files);
        let text = changes::told(text, &std::mem::take(&mut conv.notes));
        let prompt = Prompt::new(text, files);
        if held {
            self.fill("", window, cx);
            self.relay(key, prompt, window, cx);
        } else if conv.running {
            if conv.halting && conv.turns.last().is_some_and(|t| t.confirmed) {
                conv.halting = false;
                conv.jumping = true;
            }
            conv.queued.push(prompt);
            conv.tray.scroll_to_bottom();
            conv.pass_all();
            self.fill("", window, cx);
        } else {
            self.fill("", window, cx);
            self.ask_model(key, prompt, window, cx);
        }
        self.sync(cx);
        let talk = &mut self.talks[side];
        talk.slack = px(0.);
        talk.place = None;
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
    }

    pub fn ask_model(
        &mut self,
        key: usize,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.known(key).is_some_and(Conv::blank) {
            self.depart(key, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        let Prompt { text, files, .. } = prompt;
        let row = json!({"type": "prompt", "text": text, "attachments": files});
        let mut turn = Turn::new(model::now());
        turn.running = true;
        turn.push(Kind::User { text, files });
        conv.turns.push(turn);
        conv.running = true;
        conv.worked = true;
        if conv.follow == Follow::Shut {
            conv.follow = Follow::Idle;
        }
        self.mark_changes(key, cx);
        self.send(key, "prompt", row, window, cx);
    }

    fn tell(&self, key: usize, said: String, window: &Window, cx: &App) {
        if window.is_window_active() || !plugins::owned(Owner::Notify) {
            return;
        }
        if let Some(conv) = self.known(key) {
            if self.prefs.flag(&["sound"], false) {
                crate::chime::ring(window, cx);
            }
            if !self.prefs.notify() {
                return;
            }
            cx.show_system_notification(SystemNotification {
                tag: key.to_string().into(),
                title: self.title_of(conv).into(),
                body: said.into(),
                actions: Vec::new(),
            });
        }
    }

    fn after_turn(
        &mut self,
        key: usize,
        normal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.by_key(key) else { return };
        let normal = std::mem::take(&mut conv.jumping) || normal;
        if !normal {
            let (sent, unsent) = std::mem::take(&mut conv.queued)
                .into_iter()
                .partition(|p| p.sent);
            conv.queued = sent;
            conv.halting &= !conv.queued.is_empty();
            self.put_back(key, unsent, window, cx);
            return;
        }
        conv.halting = false;
        if let Some(size) = conv.pending_context.take() {
            let row = json!({"type": "command", "line": format!("/context {size}")});
            self.send(key, "context", row, window, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        if !conv.queued.is_empty() && conv.queued.iter().all(|p| !p.sent) {
            let next = conv.queued.remove(0);
            match next.text.strip_prefix('/').filter(|_| next.command) {
                Some(line) => self.order(key, line, window, cx),
                None => self.ask_model(key, next, window, cx),
            }
        } else {
            self.recycle_stale(window, cx);
            self.maybe_auto_restart(window, cx);
        }
    }

    pub fn send_now(&mut self, side: usize, q: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        let key = self.talks[side].key;
        let conv = self.conv_mut();
        if !conv.ready {
            return;
        }
        if !conv.running {
            let Some(prompt) = conv.queued.get(q) else {
                return;
            };
            if prompt.relay.is_some() {
                return;
            }
            let prompt = conv.queued.remove(q);
            conv.halting = false;
            match prompt.text.strip_prefix('/').filter(|_| prompt.command) {
                Some(line) => self.order(key, line, window, cx),
                None => self.ask_model(key, prompt, window, cx),
            }
            self.sync(cx);
            return;
        }
        let command = conv.queued.get(q).is_some_and(|p| p.command);
        if command {
            let prompt = conv.queued.remove(q);
            conv.queued.insert(0, prompt);
        } else {
            conv.pass(q);
        }
        if command || conv.queued.get(q).is_some_and(|p| p.sent) {
            conv.jumping = true;
            let row = if command {
                Some(json!({"type": "interrupt"}))
            } else {
                conv.queued
                    .get(q)
                    .map(|prompt| match prompt.req.filter(|_| prompt.steers()) {
                        Some(req) => json!({"type": "interrupt", "steer": req}),
                        None => json!({"type": "interrupt"}),
                    })
            };
            if let Some(row) = row {
                conv.post("interrupt", row);
            }
        }
        self.sync(cx);
    }

    pub fn defer(&mut self, side: usize, q: usize, cx: &mut Context<Self>) {
        self.at = side;
        let conv = self.conv_mut();
        let Some(prompt) = conv.queued.get_mut(q) else {
            return;
        };
        if prompt.sent {
            conv.recall(&[q], Back::Later);
        } else {
            prompt.later = !prompt.later;
            conv.pass_all();
        }
        self.sync(cx);
    }

    fn taken_back(&mut self, key: usize, row: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conv) = self.by_key(key) else { return };
        let removed = row["removed"].as_array().cloned().unwrap_or_default();
        let idle = !conv.running;
        let mut edits = Vec::new();
        for mut prompt in std::mem::take(&mut conv.queued) {
            let mine = prompt.req.is_some_and(|req| removed.contains(&json!(req)));
            let back = prompt.back.take();
            match back.filter(|_| mine || idle) {
                Some(Back::Edit) => edits.push(prompt),
                Some(Back::Drop) => {}
                Some(Back::Later) => {
                    prompt.sent = false;
                    prompt.later = true;
                    prompt.req = None;
                    conv.queued.push(prompt);
                }
                None => conv.queued.push(prompt),
            }
        }
        let edited = !edits.is_empty();
        self.put_back(key, edits, window, cx);
        if let Some(side) = self.side_of(key).filter(|_| edited) {
            self.focus_composer(side, window, cx);
        }
        if idle {
            self.after_turn(key, true, window, cx);
        }
        self.sync(cx);
    }

    pub fn edit_queued(
        &mut self,
        side: usize,
        q: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let key = self.talks[side].key;
        let command = self.conv().queued.get(q).is_some_and(|p| p.command);
        if command && !self.typed_in(side, cx).trim().is_empty() {
            let said = "Send or clear the message in the box first.";
            return window.push_notification(Notification::new().message(said), cx);
        }
        self.conv_mut().recall(&[q], Back::Edit);
        if let Some(prompt) = self.unsent(q) {
            self.put_back(key, vec![prompt], window, cx);
            self.focus_composer(side, window, cx);
        }
        self.sync(cx);
    }

    pub fn drop_queued(&mut self, side: usize, q: usize, cx: &mut Context<Self>) {
        self.at = side;
        self.conv_mut().recall(&[q], Back::Drop);
        self.unsent(q);
        self.sync(cx);
    }

    pub fn move_queued(&mut self, side: usize, q: usize, delta: isize, cx: &mut Context<Self>) {
        self.at = side;
        let conv = self.conv_mut();
        let target = q as isize + delta;
        if target < 0 || (target as usize) >= conv.queued.len() {
            return;
        }
        let target = target as usize;
        let movable = |p: &Prompt| !p.passing() && !p.sent && p.relay.is_none();
        if movable(&conv.queued[q]) && movable(&conv.queued[target]) {
            conv.queued.swap(q, target);
            self.sync(cx);
        }
    }

    pub fn warm_previews(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let known: HashMap<String, Option<live::Stamp>> = ids
            .iter()
            .filter_map(|id| self.previews.get(id).map(|(s, _)| (id.clone(), *s)))
            .collect();
        let task = cx.background_executor().spawn(async move {
            let mut updates = Vec::new();
            for id in ids {
                let stamp = live::stamp(&id);
                if stamp.is_some() && known.get(&id).copied().flatten() == stamp {
                    continue;
                }
                updates.push((id.clone(), stamp, live::preview(&id)));
            }
            updates
        });
        cx.spawn(async move |this, cx| {
            let updates = task.await;
            if updates.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for (id, stamp, preview) in updates {
                    this.previews.insert(id, (stamp, preview));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ensure_preview(&mut self, id: String, cx: &mut Context<Self>) {
        let prev_stamp = self.previews.get(&id).and_then(|(s, _)| *s);
        let id_bg = id.clone();
        let task = cx.background_executor().spawn(async move {
            let stamp = live::stamp(&id_bg);
            if stamp.is_some() && stamp == prev_stamp {
                return None;
            }
            Some((stamp, live::preview(&id_bg)))
        });
        cx.spawn(async move |this, cx| {
            let Some((stamp, preview)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.previews.insert(id, (stamp, preview));
                cx.notify();
            });
        })
        .detach();
    }

    fn unsent(&mut self, q: usize) -> Option<Prompt> {
        let conv = self.conv_mut();
        let session = conv.session.clone().unwrap_or_default();
        let idle = !conv.running;
        let queued = &mut conv.queued;
        let mine = match queued.get(q)? {
            p if p.sent => p.req.is_none() && idle,
            Prompt { relay: None, .. } => true,
            Prompt {
                relay: Some(Relay::Waiting(id)),
                ..
            } => live::withdraw(&session, id),
            _ => false,
        };
        mine.then(|| queued.remove(q))
    }

    fn continues(&self, line: &str) -> Option<String> {
        let mut words = line.split_whitespace();
        words.next().filter(|name| *name == "continue")?;
        let conv = self.conv();
        let named = words.next();
        let named = named.and_then(|id| self.sessions.iter().find(|s| s.id == id));
        let latest = || {
            self.sessions
                .iter()
                .filter(|s| conv.blank() && s.cwd == conv.cwd)
                .filter(|s| !self.archived.contains(&s.id) && self.main.as_ref() != Some(&s.id))
                .max_by_key(|s| s.at)
        };
        let chat = named.or_else(latest)?;
        (conv.session.as_ref() != Some(&chat.id)).then(|| chat.id.clone())
    }

    fn run_command(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.talks[self.at].key;
        self.home = false;
        let line = line.trim();
        let name = line.split_whitespace().next().unwrap_or_default();
        if let Some(chat) = self.continues(line) {
            return self.page_run_in(chat, format!("/{line}"), window, cx);
        }
        if self.refuse(key, &format!("Run /{name}"), window, cx) {
            return;
        }
        self.bring_back(key, cx);
        if name == "btw" {
            let row = json!({"type": "command", "line": format!("/{line}")});
            if self.send(key, "btw", row, window, cx) {
                let conv = self.conv_mut();
                conv.worked = true;
                conv.btw = Some(format!("Asking… {}", line[name.len()..].trim()));
            }
            return;
        }
        let conv = self.conv_mut();
        if !conv.running {
            return self.order(key, line, window, cx);
        }
        if REWRITES.contains(&name) {
            window.push_notification(
                Notification::new().message("Stop the current turn first."),
                cx,
            );
            return;
        }
        conv.queued.push(Prompt::command(line));
        conv.tray.scroll_to_bottom();
    }

    fn order(&mut self, key: usize, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = line.split_whitespace().next().unwrap_or_default();
        let rewrites = REWRITES.contains(&name);
        if !rewrites && self.known(key).is_some_and(Conv::blank) {
            self.depart(key, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        conv.rewriting = rewrites;
        conv.emptied |= rewrites && !conv.turns.is_empty();
        conv.spoke = false;
        conv.worked = true;
        if !rewrites {
            let mut turn = Turn::new(model::now());
            turn.confirmed = true;
            turn.push(Kind::User {
                text: format!("/{line}"),
                files: Vec::new(),
            });
            conv.turns.push(turn);
        }
        let row = json!({"type": "command", "line": format!("/{line}")});
        self.send(key, "command", row, window, cx);
    }

    fn prepare_reply(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.known(key).and_then(|c| c.ask.as_ref()) else {
            return;
        };
        let masked = ask.question()["masked"] == true;
        let hint = if ask.open() {
            "Your answer"
        } else {
            "Something else"
        };
        ask.reply.clone().update(cx, |r, cx| {
            r.set_masked(masked, window, cx);
            r.set_placeholder(hint, window, cx);
            r.set_value("", window, cx);
        });
    }

    pub fn ask_key(
        &mut self,
        key: usize,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        if !ask.focus.is_focused(window) {
            return;
        }
        let stroke = &ev.keystroke;
        let held = stroke.modifiers;
        let plain = !(held.control || held.alt || held.platform);
        let typed = stroke
            .key_char
            .clone()
            .filter(|t| plain && !t.chars().any(char::is_control));
        let steers = matches!(stroke.key.as_str(), "up" | "down" | "left" | "right");
        if !steers && (ev.is_held || ask.disturbed.elapsed() < SETTLE) {
            ask.disturbed = Instant::now();
            if let Some(typed) = typed.filter(|_| ask.question()["no_other"] != true) {
                ask.reply.clone().update(cx, |r, cx| {
                    let text = format!("{}{typed}", r.value());
                    r.set_value(text.clone(), window, cx);
                    r.set_selected_range(text.len()..text.len(), cx);
                });
            }
            return;
        }
        let question = ask.question();
        let multi = question["multi"] == true;
        let options = question["options"].as_array().cloned().unwrap_or_default();
        if options.is_empty() {
            return;
        }
        let label = |i: usize| options.get(i).map(|o| text_of(o, "label"));
        let pressed = stroke.key.as_str();
        let scoped = options
            .get(ask.cursor)
            .and_then(|o| o["scopes"].as_array())
            .is_some_and(|s| !s.is_empty());
        match pressed {
            "left" if scoped => self.shift_scope(key, -1, window, cx),
            "right" if scoped => self.shift_scope(key, 1, window, cx),
            "up" | "left" => ask.cursor = (ask.cursor + options.len() - 1) % options.len(),
            "down" | "right" => ask.cursor = (ask.cursor + 1) % options.len(),
            "enter" if multi => return self.answer(key, None, window, cx),
            "enter" | "space" => {
                if let Some(label) = label(ask.cursor) {
                    return self.toggle_answer(key, &label, window, cx);
                }
            }
            _ => {
                let picked = pressed.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                if let Some(label) = picked.and_then(label) {
                    return self.toggle_answer(key, &label, window, cx);
                }
                if let Some(typed) = typed.filter(|_| question["no_other"] != true) {
                    ask.reply.clone().update(cx, |r, cx| {
                        let text = format!("{}{typed}", r.value());
                        r.set_value(text.clone(), window, cx);
                        r.set_selected_range(text.len()..text.len(), cx);
                        r.focus(window, cx);
                    });
                }
            }
        }
        self.sync(cx);
    }

    pub fn shift_scope(
        &mut self,
        key: usize,
        step: isize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        let options = ask.question()["options"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let count = options
            .get(ask.cursor)
            .and_then(|o| o["scopes"].as_array())
            .map_or(0, Vec::len);
        if count == 0 {
            return;
        }
        if let Some(row) = ask.scope.get_mut(ask.at)
            && let Some(at) = row.get_mut(ask.cursor)
        {
            *at = (*at + count).wrapping_add_signed(step) % count;
        }
        self.sync(cx);
    }

    pub fn toggle_answer(
        &mut self,
        key: usize,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        if ask.question()["multi"] == true {
            if !ask.picked.remove(label) {
                ask.picked.insert(label.to_string());
            }
            self.sync(cx);
        } else {
            self.answer(key, Some(label.to_string()), window, cx);
        }
    }

    pub fn answer(
        &mut self,
        key: usize,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        let typed = ask.reply.read(cx).value().trim().to_string();
        let options: Vec<Value> = ask.question()["options"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let fills = ask.open() && !options.is_empty();
        if fills && typed.is_empty() {
            let reply = ask.reply.clone();
            return reply.update(cx, |r, cx| r.focus(window, cx));
        }
        let first = options.get(ask.cursor).map(|o| text_of(o, "label"));
        let multi = ask.question()["multi"] == true;
        let chosen = match &label {
            Some(label) => options.iter().position(|o| text_of(o, "label") == *label),
            None => fills.then_some(ask.cursor),
        };
        let mut labels: Vec<String> = match label.or(first.filter(|_| fills)) {
            Some(label) => vec![label],
            None => std::mem::take(&mut ask.picked).into_iter().collect(),
        };
        if !multi
            && let Some(at) = chosen
            && let Some(scopes) = options
                .get(at)
                .and_then(|o| o["scopes"].as_array())
                .filter(|s| !s.is_empty())
        {
            let index = ask
                .scope
                .get(ask.at)
                .and_then(|row| row.get(at))
                .copied()
                .unwrap_or(0)
                .min(scopes.len() - 1);
            if let Some(name) = scopes[index].as_str() {
                labels.push(format!("scope: {name}"));
            }
        }
        if !typed.is_empty() {
            labels.push(typed);
        }
        if labels.is_empty() {
            return;
        }
        let id = text_of(ask.question(), "id");
        ask.answers.insert(id, json!(labels));
        ask.at += 1;
        if ask.at < ask.questions.len() {
            ask.preselect();
            self.prepare_reply(key, window, cx);
        } else {
            let row = json!({"type": "approve", "ask_id": ask.id, "answers": ask.answers});
            if let Some(conv) = self.by_key(key) {
                conv.ask = None;
            }
            self.send(key, "approve", row, window, cx);
        }
        self.sync(cx);
        self.refocus(window, cx);
    }

    pub fn ask_back(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        ask.at = ask.at.saturating_sub(1);
        ask.preselect();
        let question = ask.question().clone();
        let said = ask.answers.remove(&text_of(&question, "id"));
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let said_labels = said
            .iter()
            .flat_map(|s| s.as_array().into_iter().flatten())
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>();
        let scope_at = said_labels.iter().find_map(|label| {
            options.iter().position(|o| {
                o["label"] == *label && o["scopes"].as_array().is_some_and(|s| !s.is_empty())
            })
        });
        let mut typed = String::new();
        if question["multi"] == true {
            ask.picked.clear();
        }
        for label in said_labels {
            if let Some(name) = label.strip_prefix("scope: ")
                && let Some(at) = scope_at
                && let Some(index) = options[at]["scopes"]
                    .as_array()
                    .and_then(|s| s.iter().position(|v| v.as_str() == Some(name)))
                && let Some(row) = ask.scope.get_mut(ask.at)
            {
                row[at] = index;
                continue;
            }
            match options.iter().position(|o| o["label"] == label) {
                Some(_) if question["multi"] == true => {
                    ask.picked.insert(label.into());
                }
                Some(at) => ask.cursor = at,
                None => typed = label.into(),
            }
        }
        let reply = ask.reply.clone();
        self.prepare_reply(key, window, cx);
        reply.update(cx, |r, cx| r.set_value(typed, window, cx));
        self.sync(cx);
        self.refocus(window, cx);
    }

    pub fn unfolded(&self, side: usize, t: usize, i: usize) -> bool {
        let turn = &self.conv_at(side).turns[t];
        let item = &turn.items[i];
        let usual = matches!(&item.kind, Kind::Report(r) if !r.event && !turn.reported(i))
            || self.prefs.steps().of(item) == Some(Fold::Open);
        item.open.unwrap_or(usual)
    }

    pub fn toggle(&mut self, side: usize, row: Row, cx: &mut Context<Self>) {
        self.at = side;
        let steps = self.prefs.steps();
        let last = self.conv().turns.len().saturating_sub(1);
        let before = self.talks[side].rows.clone();
        let (follow_end, opened) = match row {
            Row::Head(t) => {
                let turn = &mut self.conv_mut().turns[t];
                if turn.running {
                    let groups = turn.groups(steps);
                    let open = !groups.iter().all(|g| turn.spread(g, steps));
                    for group in groups {
                        turn.items[group[0]].spread = Some(open);
                    }
                    (open && t == last, open)
                } else {
                    let open = !turn.opened(steps);
                    turn.open = Some(open);
                    if open && turn.only_thought() {
                        for item in &mut turn.items {
                            item.open = Some(true);
                        }
                    }
                    (open && t == last, open)
                }
            }
            Row::Group(t, i) => {
                let turn = &mut self.conv_mut().turns[t];
                let group = turn.group(i, steps);
                if group.is_empty() {
                    return;
                }
                let open = !turn.spread(&group, steps);
                turn.items[i].spread = Some(open);
                (open && t == last, open)
            }
            Row::Item(t, i) => {
                let open = !self.unfolded(side, t, i);
                let item = &mut self.conv_mut().turns[t].items[i];
                item.open = Some(open);
                item.whole &= open;
                (false, open)
            }
            _ => return,
        };
        if follow_end {
            let talk = &mut self.talks[side];
            talk.place = None;
            talk.slack = px(0.);
            talk.list.set_follow_mode(FollowMode::Tail);
            self.sync(cx);
            self.talks[side].list.scroll_to_end();
        } else {
            self.settle(side, cx);
        }
        let mut shown = self.talks[side].rows.clone();
        shown.retain(|row| !before.contains(row));
        self.toggled = Some(Toggled {
            key: self.talks[side].key,
            row,
            open: opened,
            shown,
            at: Instant::now(),
        });
    }

    pub fn toggle_whole(&mut self, side: usize, t: usize, i: usize, cx: &mut Context<Self>) {
        self.at = side;
        let item = &mut self.conv_mut().turns[t].items[i];
        item.whole = !item.whole;
        let talk = &self.talks[side];
        let at = talk.rows.iter().position(|row| *row == Row::Item(t, i));
        if let Some(item_ix) = at.filter(|at| *at <= talk.list.logical_scroll_top().item_ix) {
            talk.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: gpui_kit::px(0.),
            });
        }
        self.settle(side, cx);
    }

    fn settle(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        talk.place = None;
        talk.list.pause_following_tail();
        talk.slack = talk.list.viewport_bounds().size.height;
        talk.drawn = false;
        self.sync(cx);
        cx.spawn(async move |this, cx| {
            for left in (0..30).rev() {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let settled = this.update(cx, |this, cx| {
                    let settled = this.talks[side].drawn || left == 0;
                    if settled {
                        this.trim(side, cx);
                    }
                    settled
                });
                if settled.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn close_gap(&mut self, side: usize) {
        let talk = &mut self.talks[side];
        if talk.list.is_following_tail() || (talk.slack > px(0.) && !talk.drawn) {
            return;
        }
        let end = talk.rows.len().saturating_sub(1);
        let Some(last) = talk.list.bounds_for_item(end) else {
            return;
        };
        let over = last.bottom() - talk.list.viewport_bounds().bottom();
        let grown = talk.slack > px(0.) && over >= talk.slack;
        if grown || over < px(-1.) {
            talk.slack = px(0.);
            talk.list.set_follow_mode(FollowMode::Tail);
        } else if talk.slack > px(0.) && over > px(0.) {
            talk.slack -= over;
        }
    }

    fn trim(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        let top = talk.list.logical_scroll_top();
        let still = top.item_ix == 0 && top.offset_in_item <= px(0.);
        let end = talk.rows.len().saturating_sub(1);
        let needed = match talk.list.bounds_for_item(end) {
            Some(last) if !still && talk.drawn => {
                talk.slack - (last.bottom() - talk.list.viewport_bounds().bottom())
            }
            _ => px(0.),
        };
        talk.slack = needed.clamp(px(0.), talk.slack);
        cx.notify();
    }

    pub fn reuse(
        &mut self,
        side: usize,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let key = self.talks[side].key;
        self.put_back(key, vec![prompt], window, cx);
        self.focus_composer(side, window, cx);
        self.sync(cx);
    }

    pub fn onward(&self, by: isize) -> Option<usize> {
        let here = self.conv_at(0).session.as_ref();
        let to = if by < 0 && self.trail.get(self.place) != here {
            self.place
        } else {
            self.place.checked_add_signed(by)?
        };
        (to < self.trail.len()).then_some(to)
    }

    pub fn step_session(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<String> = self
            .listed()
            .into_iter()
            .map(|i| self.sessions[i].id.clone())
            .collect();
        let at = self
            .conv()
            .session
            .as_ref()
            .and_then(|id| order.iter().position(|o| o == id));
        let next = match at {
            Some(at) => at as isize + by,
            None => 0,
        };
        if let Some(id) = usize::try_from(next).ok().and_then(|i| order.get(i)) {
            self.swap = true;
            self.act(Act::Open(id.clone()), window, cx);
            let row = |s: &Side| matches!(s, Side::Session(i) if self.sessions[*i].id == *id);
            if let Some(ix) = self.side.iter().position(row) {
                self.side_list.scroll_to_reveal_item(ix);
            }
        }
    }

    pub fn rename(&mut self, id: &str, said: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(80).collect();
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        if title == session.title || id.contains(['/', '\\']) {
            return;
        }
        let path = prefs::gray_home()
            .join("sessions")
            .join(format!("{id}.title"));
        let written = match title.is_empty() {
            true if !path.exists() => Ok(()),
            true => std::fs::remove_file(path),
            false => std::fs::write(path, &title),
        };
        match written {
            Ok(()) if title.is_empty() => {}
            Ok(()) => session.title = title,
            Err(e) => complain(format!("The chat could not be renamed: {e}"), window, cx),
        }
        self.refresh_sessions(cx);
    }

    pub fn pinned(&self) -> Vec<usize> {
        self.pinned
            .iter()
            .filter(|id| {
                self.archived.contains(*id) == self.show_archived
                    && self.snoozed.contains_key(*id) == self.show_snoozed
            })
            .filter_map(|id| self.sessions.iter().position(|s| s.id == *id))
            .filter(|i| self.prefs.shows("machines") && self.machines.shows(&self.sessions[*i].cwd))
            .collect()
    }

    pub fn listed(&self) -> Vec<usize> {
        let mut rest: Vec<usize> = (0..self.sessions.len())
            .filter(|i| {
                let id = &self.sessions[*i].id;
                self.prefs.shows("machines")
                    && self.machines.shows(&self.sessions[*i].cwd)
                    && !self.pinned.contains(id)
                    && (self.main.as_ref() != Some(id)
                        || !self.prefs.items().iter().any(|i| i == "main"))
                    && self.archived.contains(id) == self.show_archived
                    && self.snoozed.contains_key(id) == self.show_snoozed
            })
            .collect();
        if self.show_snoozed {
            rest.sort_by_key(|i| self.snoozed.get(&self.sessions[*i].id).map(|n| n.until));
        } else if self.prefs.group() == "project" {
            let first: HashMap<PathBuf, usize> = rest
                .iter()
                .rev()
                .map(|i| (worktree::project_of(&self.sessions[*i].cwd), *i))
                .collect();
            rest.sort_by_key(|i| {
                let project = worktree::project_of(&self.sessions[*i].cwd);
                first.get(&project).copied()
            });
        }
        let mut out = self.pinned();
        out.append(&mut rest);
        out
    }

    pub fn arrange(&mut self) {
        let listed = self.listed();
        let pinned = self.pinned().len();
        let group = self.prefs.group();
        let mut side = Vec::with_capacity(listed.len() + 5);
        let mut last = None;
        for (at, i) in listed.into_iter().enumerate() {
            let label = if at < pinned {
                "Pinned".into()
            } else if let Some(nap) = self.snoozed.get(&self.sessions[i].id) {
                snooze::until(nap.until)
            } else {
                match group {
                    "project" => folder_name(&self.sessions[i].cwd),
                    "none" => "Chats".into(),
                    _ => day(self.sessions[i].at).to_string(),
                }
            };
            if last.as_ref() != Some(&label) {
                side.push(Side::Label(label.clone()));
                last = Some(label);
            }
            side.push(Side::Session(i));
        }
        if side.is_empty() {
            let why = self
                .prefs
                .shows("machines")
                .then(|| self.machines.empty())
                .flatten()
                .unwrap_or_else(|| {
                    let none = match (self.show_archived, self.show_snoozed) {
                        (true, _) => "No archived chats",
                        (_, true) => "No snoozed chats",
                        _ if self.listing => "Loading chats…",
                        _ => "No chats yet",
                    };
                    none.into()
                });
            side.push(Side::Label(why));
        }
        let alike =
            |(a, b): &(&Side, &Side)| matches!(a, Side::Label(_)) == matches!(b, Side::Label(_));
        let head = self.side.iter().zip(&side).take_while(alike).count();
        let room = self.side.len().min(side.len()) - head;
        let tail = self
            .side
            .iter()
            .rev()
            .zip(side.iter().rev())
            .take(room)
            .take_while(alike)
            .count();
        let (old, new) = (self.side.len() - tail, side.len() - tail);
        if self.side.is_empty() {
            self.side_list.reset(side.len());
        } else if old > head || new > head {
            self.side_list.splice(head..old, new - head);
        }
        self.side = side;
    }

    fn shown(&self, side: usize) -> Vec<Value> {
        let Some(conv) = self.known(self.talks[side].key) else {
            return Vec::new();
        };
        let item = |t: usize, i: usize| {
            let item = &conv.turns[t].items[i];
            match &item.kind {
                Kind::User { text, files } => json!({"user": text, "files": files}),
                Kind::Thinking(text) => {
                    json!({"thinking": text, "open": conv.turns[t].only_thought() || self.unfolded(side, t, i)})
                }
                Kind::Text(text) => json!({"text": text}),
                Kind::Tool(tool) => json!({
                    "tool": tool.title(), "lines": tool.lines(self.prefs.steps().hidden).into_iter().map(|(_, a, b)| [a, b]).collect::<Vec<_>>(), "glimpse": tool.glimpse(), "fault": tool.fault(), "subject": tool.subject(), "output": tool.output,
                    "exit": tool.exit, "failed": tool.failed, "done": tool.done, "open": self.unfolded(side, t, i),
                }),
                Kind::Notice { text, level } => {
                    json!({"notice": text, "level": format!("{level:?}")})
                }
                Kind::Card(card) => {
                    json!({"card": card.title, "rows": card.rows.len()})
                }
                Kind::Compacted(s) => {
                    json!({"compacted": [s.before, s.after], "summary": s.summary.len()})
                }
                Kind::Fresh => json!("fresh"),
                Kind::Goal(note) => json!({"goal": note.title, "count": note.count}),
                Kind::Relay {
                    from,
                    name,
                    text,
                    files,
                } => json!({
                    "relay": from, "name": name, "text": text, "files": files,
                }),
                Kind::Report(r) => json!({
                    "report": r.name, "text": r.text, "files": r.files, "failed": r.failed,
                    "open": self.unfolded(side, t, i),
                }),
            }
        };
        let rows = self.talks[side].rows.iter();
        rows.map(|row| match *row {
            Row::Head(t) => json!({"head": conv.turns[t].headline()}),
            Row::Group(t, i) => json!({"group": conv.turns[t].tally(&conv.turns[t].group(i, self.prefs.steps())).said()}),
            Row::Item(t, i) => item(t, i),
            Row::Foot(_) => json!({"foot": ""}),
        })
        .collect()
    }

    pub fn snapshot(&self, cx: &App) {
        let Some(path) = std::env::var_os("GRAY_GUI_STATE") else {
            return;
        };
        let shown = self.shown(0);
        let panes = self.grid_state();
        let conv = self.conv_at(0);
        let inbox = self.inbox();
        let named = |keys: &[usize]| -> Vec<String> {
            let convs = keys.iter().filter_map(|k| self.known(*k));
            convs.map(|c| self.title_of(c)).collect()
        };
        let state = json!({
            "home": self.home,
            "boxed": self.boxed,
            "at": self.at,
            "carrying": self.carrying,
            "inbox": {
                "waiting": named(&inbox.waiting),
                "finished": inbox.finished,
                "working": named(&inbox.working),
            },
            "unread": self.unread,
            "drafts": self.drafts,
            "pane": {
                "view": self.pane,
                "width": self.pane_width,
            },
            "grid": panes,
            "drawer": self.drawer,
            "worked": self.convs.iter().filter(|c| c.engine.is_some() && c.worked).count(),
            "session": conv.session,
            "folder": conv.cwd,
            "sidebar": {"width": self.sidebar_width, "pinned": self.pinned},
            "title": self.title_of(conv),
            "running": conv.running,
            "loading": conv.loading,
            "live": self.convs.iter().filter(|c| c.engine.is_some()).count(),
            "model": conv.model,
            "effort": conv.effort,
            "fast": conv.fast,
            "has_fast": self.has_fast(conv),
            "slots": self.slots(conv),
            "efforts": self.efforts(),
            "usage": conv.usage.rows(),
            "statuses": conv.statuses.iter().map(|(_, t)| t).collect::<Vec<_>>(),
            "wake": conv.wake,
            "jobs": conv.jobs.shown(),
            "trouble": conv.trouble,
            "away": conv.away,
            "unconfigured": self.unconfigured,
            "rows": shown,
            "following": self.talks[0].list.is_following_tail(),
            "ask": conv.ask.as_ref().map(|a| a.question()),
            "draft": self.typed_in(0, cx),
            "terminals": self.convs.iter().filter(|c| c.drawer.is_some()).count(),
            "files": conv.files,
            "notes": conv.notes.iter().map(|n| n.quoted()).collect::<Vec<_>>(),
            "sessions": self.sessions.iter().map(|s| &s.title).collect::<Vec<_>>(),
            "models": self.providers().map(|p| p["models"].as_array().map_or(0, Vec::len)).sum::<usize>(),
            "commands": self.commands.iter().map(|c| &c.0).collect::<Vec<_>>(),
            "undo": self.undo.as_ref().map(Undo::state),
            "picker": self.picker.as_ref().map(|p| json!({
                "kind": format!("{:?}", p.kind),
                "at": p.at,
                "items": p.shown.iter().take(40).map(|c| &c.title).collect::<Vec<_>>(),
            })),
            "look": {
                "mode": self.prefs.mode().name(),
                "theme": self.prefs.theme(cx.theme().mode.is_dark()),
                "dark": cx.theme().mode.is_dark(),
                "background": cx.theme().background.to_string(),
                "accent": cx.theme().primary.to_string(),
                "ink": cx.theme().foreground.to_string(),
                "font": cx.theme().font_family,
                "text": f32::from(cx.theme().font_size),
            },
            "studio": self.studio.as_ref().map(|s| s.0.read(cx).state(cx)),
            "find": self.find.as_ref().map(Find::state),
            "wall": self.wall_state(cx),
            "settings": self.settings.map(|t| format!("{t:?}")),
            "front": self.tabs_shown().iter().position(|k| *k == self.front()),
            "tabs": self.tabs_shown().iter().filter_map(|k| match self.leaf_of(*k) {
                Some(leaf) => leaf.shown().map(|l| l.0),
                None => self.known(*k).map(|c| self.title_of(c)),
            }).collect::<Vec<_>>(),
            "prefs": self.prefs.own,
            "cataloguing": self.cataloguing,
            "accounts": self.accounts_state(),
            "spend": self.spend_state(),
            "fallbacks": self.fallbacks_state(),
            "recording": self.recording,
            "skins": self.skins.iter().map(|s| &s.id).collect::<Vec<_>>(),
            "plugins": self.plugins.iter().map(|p| json!([
                p.name, p.enabled, p.options.iter().map(|o| &o.value).collect::<Vec<_>>(),
            ])).collect::<Vec<_>>(),
            "widget": self.widget,
            "told": self.told,
            "subagents": self.subagent_choices().iter().map(|c| json!([c.title, c.detail])).collect::<Vec<_>>(),
            "held": self.live,
            "queued": conv.queued.iter().map(|q| json!([q.text, format!("{:?}", q.relay)])).collect::<Vec<_>>(),
            "job": self.job.as_ref().map(|j| &j.text),
            "changes": {"open": self.pane == Some("changes"), "added": self.stats.0, "removed": self.stats.1},
        });
        let path = PathBuf::from(path);
        let part = path.with_extension("part");
        if std::fs::write(&part, state.to_string()).is_ok() {
            let _ = std::fs::rename(part, path);
        }
    }
}

impl Ask {
    pub fn approval(&self) -> bool {
        self.question()["id"] == "tool-approval"
    }

    pub fn question(&self) -> &Value {
        self.questions.get(self.at).unwrap_or(&Value::Null)
    }

    pub fn open(&self) -> bool {
        self.question()["options"]
            .as_array()
            .is_none_or(|o| o.iter().all(|o| o["freeform"] == true))
    }

    fn preselect(&mut self) {
        self.picked.clear();
        self.cursor = 0;
        self.scope = self
            .questions
            .iter()
            .map(|q| vec![0; q["options"].as_array().map_or(0, Vec::len)])
            .collect();
        let question = &self.questions[self.at];
        if question["default_all"] == true {
            for option in question["options"].as_array().into_iter().flatten() {
                self.picked.insert(text_of(option, "label"));
            }
        }
    }
}

impl Conv {
    pub fn bare(&self) -> bool {
        self.files.is_empty() && self.notes.is_empty()
    }

    pub fn blank(&self) -> bool {
        self.fresh && !self.emptied && self.turns.is_empty()
    }

    pub fn greeted(&self) -> bool {
        self.reading == 0
    }

    pub fn rested(&self) -> bool {
        self.reading == 0 && self.rest.is_none_or(|until| Instant::now() >= until)
    }

    pub(crate) fn slot(&self) -> String {
        match &self.session {
            Some(id) if !self.blank() => id.clone(),
            _ => {
                let twin = match self.twin {
                    0 => String::new(),
                    n => (n + 1).to_string(),
                };
                format!("new{twin}:{}", self.cwd.display())
            }
        }
    }

    pub fn limits_key(&self) -> String {
        if !self.limits.is_empty() {
            return self.limits.clone();
        }
        match self.provider.is_empty() {
            true => String::new(),
            false => format!("plugin:{}|{}", self.provider, self.model),
        }
    }

    fn greet(&mut self, row: &Value) {
        self.model = text_of(row, "model");
        self.effort = text_of(row, "effort");
        self.fast = row["fast"] == true;
        self.composite = row["composite"].clone();
        self.provider = text_of(row, "provider_id");
        self.limits = text_of(row, "limits_key");
        self.account = row["account"].clone();
        self.usage.read(row);
        if row["statuses"].is_object() {
            self.statuses = said(&row["statuses"]);
        }
    }

    pub fn release(&mut self) {
        if let Some(engine) = self.engine.take() {
            engine.end();
        }
        self.halting = false;
        self.stale = false;
        self.late = None;
        self.pending_context = None;
        self.ready = false;
        self.generation = 0;
        self.aside = None;
        self.away = None;
        self.outbox.clear();
        self.pending.clear();
        self.jobs = Jobs::default();
        self.statuses.clear();
        self.pending_pick = None;
        self.pending_pick_id = None;
        self.switch_confirmed = None;
    }

    pub fn queue(&mut self, kind: &'static str, row: Value) {
        if self.ready {
            self.post(kind, row);
        } else {
            self.outbox.push((kind, row));
        }
    }

    pub fn answers(&mut self, row: &Value) -> Option<&'static str> {
        let id = row["id"].as_u64().filter(|_| row["type"] == "result")?;
        let kind = self.pending.get(&id).copied();
        if kind == Some("aside") {
            self.pending.remove(&id);
        }
        kind
    }

    pub fn near(&self) -> bool {
        self.engine.as_ref().is_some_and(Engine::near)
    }

    fn carried(&self) -> bool {
        self.ready
            && self.outbox.is_empty()
            && (self.session.is_some() || !self.running)
            && self.engine.as_ref().is_some_and(Engine::settled)
    }

    pub fn live(&self) -> bool {
        self.engine.is_some()
    }

    pub fn again(&self) {
        if let Some(engine) = &self.engine {
            engine.again();
        }
    }

    pub fn hurry(&self) {
        if let Some(engine) = &self.engine {
            engine.hurry();
        }
    }

    pub fn owes(&self, kind: &str) -> bool {
        self.outbox.iter().any(|(k, _)| *k == kind)
    }

    pub fn sent_already(&mut self, text: String, files: Vec<PathBuf>) {
        let req = self.pending.iter().find(|(_, k)| **k == "prompt");
        let mut prompt = Prompt::new(text, files);
        prompt.req = req.map(|(id, _)| *id);
        prompt.sent = true;
        self.queued.insert(0, prompt);
    }

    pub fn welcome(&mut self, hello: &Value) {
        if hello.is_object() {
            self.greet(hello);
        }
        self.ready = true;
        let machine = remote::split(&self.cwd).map(|(m, _)| m);
        self.trouble = (hello["unconfigured"] == true).then(|| match machine {
            Some(machine) => {
                format!("No model is chosen on {machine}. Open the model menu to choose one.")
            }
            None => NO_MODEL.into(),
        });
        for (kind, row) in std::mem::take(&mut self.outbox) {
            self.post(kind, row);
        }
    }

    pub fn post(&mut self, kind: &'static str, row: Value) -> Option<u64> {
        let id = self.engine.as_mut()?.request(row);
        self.pending.insert(id, kind);
        Some(id)
    }

    fn turn(&mut self) -> &mut Turn {
        if self.turns.is_empty() {
            self.turns.push(Turn::new(model::now()));
        }
        let last = self.turns.len() - 1;
        &mut self.turns[last]
    }

    fn pass(&mut self, q: usize) {
        if !self.running || !self.ready {
            return;
        }
        let Some(prompt) = self.queued.get(q) else {
            return;
        };
        if prompt.sent || prompt.relay.is_some() {
            return;
        }
        let row = json!({"type": "steer", "text": prompt.text, "attachments": prompt.files});
        let req = self.post("steer", row);
        let prompt = &mut self.queued[q];
        prompt.sent = req.is_some();
        prompt.req = req;
    }

    fn pass_all(&mut self) {
        for q in 0..self.queued.len() {
            if self.queued[q].steers() && !self.queued[q].later {
                self.pass(q);
            }
        }
    }

    fn recall(&mut self, which: &[usize], back: Back) {
        let mut requests = Vec::new();
        for q in which {
            if let Some(prompt) = self.queued.get_mut(*q).filter(|p| p.sent)
                && let Some(req) = prompt.req
            {
                prompt.back = Some(back);
                requests.push(req);
            }
        }
        if !requests.is_empty() {
            self.post("unqueue", json!({"type": "unqueue", "requests": requests}));
        }
    }

    fn unqueue(&mut self, text: &str) -> Vec<PathBuf> {
        let exact = |q: &Prompt| q.sent && q.text.trim() == text.trim();
        if let Some(at) = self.queued.iter().position(exact) {
            return self.queued.remove(at).files;
        }
        let mut files = Vec::new();
        self.queued.retain_mut(|q| {
            let used = q.sent && text.contains(&q.text);
            if used {
                files.append(&mut q.files);
            }
            !used
        });
        files
    }

    fn begin(&mut self, row: &Value) {
        self.running = true;
        self.worked = true;
        if let Some(turn) = self.turns.last_mut().filter(|t| t.running && !t.confirmed) {
            turn.confirmed = true;
            return;
        }
        let items = row["items"].as_array();
        let asked = items.and_then(|i| i.first()).map(|i| text_of(i, "text"));
        let command = self.turns.last_mut().filter(|t| {
            t.duration.is_none()
                && matches!(t.items.first().map(|i| &i.kind), Some(Kind::User { text, .. })
                    if text.starts_with('/') && Some(text) == asked.as_ref())
        });
        if let Some(turn) = command {
            turn.running = true;
            return;
        }
        let noted = |t: &&mut Turn| {
            !t.running
                && t.duration.is_none()
                && !t.items.is_empty()
                && t.items.iter().all(|i| matches!(i.kind, Kind::Goal(_)))
        };
        if let Some(turn) = self.turns.last_mut().filter(noted) {
            turn.running = true;
            turn.confirmed = true;
            items.into_iter().flatten().for_each(|i| turn.ask(i));
            return;
        }
        let ago = row["ago"].as_u64().unwrap_or_default();
        let mut turn = Turn::new(model::now().saturating_sub(ago));
        turn.running = true;
        turn.confirmed = true;
        match items {
            Some(items) if items.is_empty() => {
                turn.woke(&text_of(row, "prompt"));
            }
            Some(items) => {
                self.unqueue(&text_of(row, "prompt"));
                items.iter().for_each(|i| turn.ask(i));
            }
            None => {
                let text = text_of(row, "prompt");
                let files = self.unqueue(&text);
                if !turn.woke(&text) {
                    turn.push(Kind::User { text, files });
                }
            }
        }
        crate::limits::go_on(self.session.as_deref(), &mut self.turns, &mut turn);
        if let [
            Item {
                kind: Kind::Notice { text: now, .. },
                ..
            },
        ] = &turn.items[..]
            && model::is_resume(now)
            && let Some(prev) = self.turns.last_mut()
        {
            let again = |i: &mut Item| matches!(&i.kind, Kind::Notice { text, .. } if text == now);
            if prev.items.pop_if(again).is_some() && prev.items.is_empty() {
                self.turns.pop();
            }
        }
        self.turns.push(turn);
    }

    fn notice(
        &mut self,
        level: Level,
        text: String,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Gray>,
    ) {
        let text = slash::readable(&text);
        let text = if level == Level::Info {
            model::woken(&text).unwrap_or(text)
        } else {
            text
        };
        if text.trim().is_empty() {
            self.spoke = true;
            return;
        }
        let quiet = self
            .pending
            .values()
            .any(|k| matches!(*k, "set_model" | "pick-model" | "retry-model" | "context"));
        if quiet && level == Level::Info {
            return;
        }
        if let Some(note) = model::GoalNote::read(&text) {
            if model::GoalNote::repeat(&mut self.turns, &note) {
                return;
            }
            let ended = !self.running
                && note.id.is_empty()
                && self
                    .turns
                    .last()
                    .and_then(|t| t.items.last())
                    .is_some_and(|i| !matches!(i.kind, Kind::User { .. }));
            if ended {
                self.turns.push(Turn::new(model::now()));
            }
            self.turn().push(Kind::Goal(note));
            return;
        }
        if (self.rewriting || quiet) && !self.running {
            window.push_notification(Notification::new().message(text), cx);
            return;
        }
        if level == Level::Info && crate::limits::carried_on(&mut self.turns, &text) {
            crate::limits::remember(self.session.as_deref(), &self.turns);
            return;
        }
        if level == Level::Info
            && crate::limits::took_over(self.session.as_deref(), &mut self.turns, &text)
        {
            return;
        }
        if level == Level::Info
            && model::is_resume(&text)
            && self.turns.last().and_then(|t| t.items.last()).is_some_and(
                |i| matches!(&i.kind, Kind::Notice { text: prev, .. } if prev == &text),
            )
        {
            return;
        }
        let turn = self.turn();
        if level == Level::Info && text.starts_with(FRESH) {
            turn.push(Kind::Fresh);
            return;
        }
        if matches!(turn.items.last().map(|i| &i.kind), Some(Kind::Fresh))
            && text.starts_with(['❯', '›', '>'])
        {
            return;
        }
        if retry
            && let Some(Kind::Notice { text: old, .. }) = turn.items.last_mut().map(|i| &mut i.kind)
        {
            *old = text;
            return;
        }
        let retried = |i: &&mut Item| {
            matches!(
                i.kind,
                Kind::Notice {
                    level: Level::Warn,
                    ..
                }
            )
        };
        match turn.items.last_mut().filter(retried) {
            Some(last) if level == Level::Error && crate::limits::reached(&text) => {
                last.kind = Kind::Notice { level, text };
            }
            _ => turn.push(Kind::Notice { level, text }),
        }
        crate::limits::note(&mut self.turns, &self.provider);
        crate::limits::remember(self.session.as_deref(), &self.turns);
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
