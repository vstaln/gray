use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{Keystroke, SharedString};
use serde_json::{Map, Value, json};

use crate::art::icons::GIcon;
use crate::chat::model::{self, Fold, Steps};
use crate::code::setup;
use crate::extend::pages;
use crate::extend::plugins::{self, Owner};
use crate::extend::views::{self, Place};
use crate::look::theme::Mode;
use crate::look::wallpaper::{STRENGTH, Wallpaper};
use crate::system::remote::lock;

pub const TEXT_FONT: &str = "Gray Sans";
pub const SERIF_FONT: &str = "Gray Serif";
pub const CODE_FONT: &str = "Gray Mono";
pub const TEXT_SIZE: f32 = 14.;
pub const CODE_SIZE: f32 = 12.;
const THEMED: &str = "theme";
pub const ZOOM: (f32, f32) = (60., 200.);
pub const PICTURES: [(&str, (f32, f32)); 4] = [
    ("Small", (240., 180.)),
    ("Medium", (400., 300.)),
    ("Large", (640., 480.)),
    ("Full", (100_000., 100_000.)),
];

pub const WIDTHS: [(&str, f32); 4] = [
    ("Narrow", 560.),
    ("Medium", 680.),
    ("Wide", 920.),
    ("Full", 100_000.),
];

pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static str,
    pub icon: GIcon,
}

const fn command(
    id: &'static str,
    title: &'static str,
    keys: &'static str,
    icon: GIcon,
) -> Command {
    Command {
        id,
        title,
        keys,
        icon,
    }
}

pub const DENSITIES: [(&str, f32); 3] = [("Compact", 0.75), ("Normal", 1.), ("Roomy", 1.3)];

pub const COMMANDS: [Command; 55] = [
    command("main", "Open General chat", "", GIcon::Message),
    command("inbox", "Open Activity", "secondary-i", GIcon::Inbox),
    command("search", "Search", "secondary-k", GIcon::Search),
    command("new", "New chat", "secondary-n", GIcon::Plus),
    command("close", "Close tab", "secondary-w", GIcon::Close),
    command("next-tab", "Next tab", "ctrl-tab", GIcon::ChevronRight),
    command(
        "previous-tab",
        "Previous tab",
        "ctrl-shift-tab",
        GIcon::ChevronLeft,
    ),
    command("folder", "Open folder", "secondary-o", GIcon::Folder),
    command("editor", "Open folder in editor", "", GIcon::Compose),
    command("model", "Change model", "secondary-shift-m", GIcon::Bot),
    command(
        "effort",
        "Change effort",
        "secondary-shift-e",
        GIcon::Effort,
    ),
    command("theme", "Change theme", "", GIcon::Theme),
    command("start", "Set up Gray", "", GIcon::Plug),
    command("changes", "Toggle changes", "secondary-d", GIcon::Columns),
    command("live", "Toggle live work", "", GIcon::Eye),
    command(
        "browser",
        "Toggle browser",
        "secondary-shift-b",
        GIcon::Globe,
    ),
    command(
        "terminal",
        "Toggle terminal",
        "secondary-j",
        GIcon::SquareTerminal,
    ),
    command("split", "Split right", "secondary-\\", GIcon::Columns),
    command("split-down", "Split down", "secondary-alt-\\", GIcon::Rows),
    command("sidebar", "Toggle sidebar", "secondary-b", GIcon::PanelLeft),
    command("settings", "Settings", "secondary-,", GIcon::Settings),
    command("next", "Next chat", "alt-down", GIcon::ArrowDown),
    command("previous", "Previous chat", "alt-up", GIcon::ArrowUp),
    command(
        "steps",
        "Show or fold the last steps",
        "secondary-shift-s",
        GIcon::Eye,
    ),
    command(
        "fold-steps",
        "Show or fold all steps",
        "secondary-shift-o",
        GIcon::Eye,
    ),
    command("add-folder", "Add folder to project", "", GIcon::Folder),
    command("setup", "Worktree setup command…", "", GIcon::Tasks),
    command("subagents", "Subagents", "", GIcon::Bot),
    command("find", "Find in chat", "secondary-f", GIcon::Search),
    command("history", "Earlier messages", "secondary-r", GIcon::Clock),
    command("stash", "Stash message", "secondary-s", GIcon::Archive),
    command("stashed", "Stashed messages", "", GIcon::Archive),
    command("undo", "Undo to a message", "", GIcon::Undo),
    command("copy-chat", "Copy chat", "", GIcon::Copy),
    command("export-chat", "Export chat", "", GIcon::FileText),
    command("fork-chat", "Fork chat", "", GIcon::Branch),
    command("move-chat", "Move chat to a folder", "", GIcon::Folder),
    command("jobs", "Background", "", GIcon::Working),
    command(
        "background",
        "Run command in background",
        "",
        GIcon::ArrowDown,
    ),
    command("accounts", "Switch account", "", GIcon::Account),
    command("spend", "Open Spend", "", GIcon::Chart),
    command("usage", "Context use", "", GIcon::Chart),
    command("limits", "Subscription use", "", GIcon::Clock),
    command("stop", "Stop", "secondary-.", GIcon::Square),
    command(
        "reopen",
        "Reopen closed tab",
        "secondary-shift-t",
        GIcon::ChevronLeft,
    ),
    command("zoom-in", "Zoom in", "secondary-=", GIcon::Plus),
    command("zoom-out", "Zoom out", "secondary--", GIcon::Minus),
    command("zoom-reset", "Reset zoom", "secondary-0", GIcon::Target),
    command("full-screen", "Full screen", "f11", GIcon::Expand),
    command("zen", "Zen mode", "secondary-shift-z", GIcon::Zen),
    command("update", "Update Gray", "", GIcon::ArrowDown),
    command("custom-frontend", "Use custom frontend…", "", GIcon::Globe),
    command(
        "open-custom-frontend",
        "Open custom frontend",
        "",
        GIcon::Globe,
    ),
    command("restart", "Restart Gray", "", GIcon::Refresh),
    command("quit", "Quit", "secondary-q", GIcon::Close),
];

pub const GROUPS: [&str; 4] = ["Chats", "Messages", "Window", "Commands and plugins"];

pub fn group(id: &str) -> usize {
    match id {
        "main" | "inbox" | "search" | "new" | "close" | "reopen" | "next-tab" | "previous-tab"
        | "next" | "previous" | "find" | "history" | "undo" | "copy-chat" | "export-chat"
        | "fork-chat" | "move-chat" | "steps" | "fold-steps" => 0,
        "folder" | "model" | "effort" | "accounts" | "stash" | "stashed" | "stop" | "jobs"
        | "background" | "subagents" => 1,
        id if COMMANDS.iter().any(|c| c.id == id) => 2,
        _ => 3,
    }
}

pub struct Shortcut {
    pub id: String,
    pub title: String,
    pub keys: Option<String>,
    pub changed: bool,
}

pub fn gray_home() -> PathBuf {
    std::env::var_os("GRAY_HOME").map_or_else(
        || {
            crate::user_home()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".gray")
        },
        PathBuf::from,
    )
}

fn path() -> PathBuf {
    crate::data_dir().join("settings.json")
}

pub fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("{name} could not be read: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{name} could not be read: {e}")),
    }
}

pub fn write_object(path: &Path, object: &Map<String, Value>) -> Result<(), String> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let part = path.with_extension("part");
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let _ = fs::remove_file(&part);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part)?;
        file.write_all(serde_json::to_string_pretty(object)?.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&part, &path)
    };
    write().map_err(|e| format!("{} could not be saved: {e}", path.display()))
}

static PENDING: Mutex<BTreeMap<PathBuf, Map<String, Value>>> = Mutex::new(BTreeMap::new());

pub fn queue(path: PathBuf, object: Map<String, Value>) {
    lock(&PENDING).insert(path, object);
}

pub fn flush() -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = lock(&WRITING);
    let pending = std::mem::take(&mut *lock(&PENDING));
    let mut done = Ok(());
    for (path, object) in pending {
        let written = write_object(&path, &object);
        settle(&path, written.clone());
        if written.is_err() {
            lock(&PENDING).entry(path).or_insert(object);
        }
        done = done.and(written);
    }
    done
}

static UNSAVED: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

pub fn settle(path: &Path, written: Result<(), String>) {
    let mut unsaved = lock(&UNSAVED);
    match written {
        Ok(()) => unsaved.remove(path),
        Err(why) => unsaved.insert(path.to_path_buf(), why),
    };
}

pub fn unsaved() -> Vec<String> {
    lock(&UNSAVED).values().cloned().collect()
}

pub fn strokes(keys: &str) -> Option<Vec<Keystroke>> {
    let strokes: Option<Vec<_>> = keys
        .split_whitespace()
        .map(|k| Keystroke::parse(k).ok())
        .collect();
    strokes.filter(|s| !s.is_empty())
}

pub fn label(keys: &str) -> String {
    let strokes = strokes(keys).unwrap_or_default();
    strokes
        .iter()
        .map(Kbd::format)
        .collect::<Vec<_>>()
        .join(" ")
}

pub const KINDS: [(&str, &str, u8); 5] = [
    ("Commands", "commands", model::COMMANDS),
    ("Files read", "reading", model::READS),
    ("Searches", "searches", model::SEARCHES),
    ("Edits", "edits", model::EDITS),
    ("Other tools", "other_tools", model::OTHERS),
];

pub const PIECES: [(&str, &str); 14] = [
    ("Logo in empty chats", "logo"),
    ("Folder and branch", "folder"),
    ("Your messages at the top of a chat", "prompt_bar"),
    ("Bookmark button", "bookmark"),
    ("Answer buttons", "answer_buttons"),
    ("Pull requests", "pull_requests"),
    ("New chat button", "new_tab"),
    ("Changed lines on the side panel button", "changed_lines"),
    ("Chat tab in the side panel", "split"),
    ("Side panel button", "panel"),
    ("Zen mode button", "zen"),
    ("Activity", "inbox"),
    ("Snoozed chats", "snooze"),
    ("Chats on other machines", "machines"),
];

pub struct Part {
    pub id: &'static str,
    pub title: &'static str,
    pub switch: Option<[&'static str; 2]>,
}

const fn part(id: &'static str, title: &'static str) -> Part {
    Part {
        id,
        title,
        switch: Some(["show", id]),
    }
}

const fn fixed(id: &'static str, title: &'static str) -> Part {
    Part {
        id,
        title,
        switch: None,
    }
}

const fn tab(id: &'static str, title: &'static str, show: &'static str) -> Part {
    Part {
        id,
        title,
        switch: Some(["show", show]),
    }
}

pub const GAP: &str = "gap";

pub const MESSAGE_BOX: [Part; 8] = [
    part("attach", "Attach button"),
    part("model", "Model"),
    part("effort", "Effort"),
    fixed(GAP, "Where the right side starts"),
    Part {
        id: "limits",
        title: "Subscription use",
        switch: Some(["usage", "shown"]),
    },
    part("context", "Context use"),
    part("plugin_buttons", "Plugin buttons"),
    fixed("send", "Send button position"),
];

pub const AROUND: [Part; 5] = [
    fixed("widget", "Plugin widget position"),
    part("worktree", "Worktree line"),
    part("jobs", "Background"),
    fixed("message_box", "Message box position"),
    part("status", "Status line"),
];

pub const PANE: [Part; 6] = [
    tab("changes", "Changes", "changes_tab"),
    tab("live", "Live", "live_tab"),
    fixed("file", "File"),
    tab("browser", "Browser", "browser_tab"),
    fixed("jobs", "Background"),
    fixed("widget", "Plugin widget"),
];

fn defaults() -> Map<String, Value> {
    let all = json!({
        "mode": "system",
        "dark_theme": "Gray",
        "light_theme": "Gray",
        "text_font": TEXT_FONT,
        "text_size": TEXT_SIZE,
        "code_font": CODE_FONT,
        "code_size": CODE_SIZE,
        "width": "medium",
        "pictures": "medium",
        "thinking": "folded",
        "tools": "folded",
        "show": {
            "commands": true,
            "reading": true,
            "searches": true,
            "edits": true,
            "other_tools": true,
            "previews": true,
            "cache_misses": true,
            "answer_buttons": true,
            "pull_requests": true,
            "inbox": true,
            "snooze": true,
            "machines": true,
            "attach": true,
            "model": true,
            "effort": true,
            "context": true,
            "plugin_buttons": true,
            "worktree": true,
            "jobs": true,
            "status": true,
            "logo": true,
            "folder": true,
            "prompt_bar": false,
            "bookmark": false,
            "new_tab": true,
            "changed_lines": false,
            "split": true,
            "zen": false,
        },
        "zoom": 100,
        "notify": true,
        "sound": false,
        "notify_after": 0,
        "isolate": false,
        "editor": "auto",
        "search": "duckduckgo",
        "links": "gray",
        "warn_cold": true,
        "keep_awake": true,
        "loading_logo": true,
        "started": false,
        "home": "new",
        "sidebar": {"side": "left", "group": "status", "icons": true, "files": false},
        "question": "bubble",
        "recall": "chat",
        "density": "normal",
        "corners": 0,
        "motion": true,
        "art": THEMED,
        "art_in_chats": "dimmed",
        "art_every": "never",
        "style": "gray",
        "lines": false,
        "pane": {"side": "right", "follow": true},
        "order": {
            "message_box": MESSAGE_BOX.map(|p| p.id),
            "around": AROUND.map(|p| p.id),
        },
        "usage": {
            "shown": true,
            "count": "left",
            "bar": true,
            "limit": false,
            "account": false,
            "amount": false,
            "resets": false,
            "limits": {},
        },
        "accounts": {"emails": true},
        "spend": {"range": "30", "by": "model"},
    });
    all.as_object().cloned().unwrap_or_default()
}

fn overlay(base: &mut Map<String, Value>, top: &Map<String, Value>) {
    for (key, value) in top {
        match (base.get_mut(key), value) {
            (Some(Value::Object(under)), Value::Object(over)) => overlay(under, over),
            (Some(Value::Object(_)), other) if !other.is_null() => {}
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

fn lookup<'a>(map: &'a Map<String, Value>, at: &[&str]) -> Option<&'a Value> {
    let (first, rest) = at.split_first()?;
    let value = map.get(*first)?;
    match rest {
        [] => Some(value),
        _ => lookup(value.as_object()?, rest),
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

pub fn number(value: f32) -> Value {
    if value.fract() == 0. {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn look_path(name: &str) -> Option<PathBuf> {
    let fine = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    let ok = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name.trim() == name
        && name.chars().all(fine);
    ok.then(|| crate::data_dir().join("looks").join(format!("{name}.json")))
}

pub fn looks() -> Vec<String> {
    let files = fs::read_dir(crate::data_dir().join("looks"));
    let mut names: Vec<String> = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .filter(|n| look_path(n).is_some())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

#[derive(Clone, Default)]
pub struct Prefs {
    pub own: Map<String, Value>,
    base: Map<String, Value>,
    pub all: Map<String, Value>,
    pub problem: Option<String>,
}

impl Prefs {
    pub fn load() -> Result<Self, String> {
        let own = read_object(&path())?;
        let mut problem = None;
        let mut base = Map::new();
        if let Some(name) = own.get("look").and_then(Value::as_str) {
            let found = match look_path(name) {
                Some(path) if path.is_file() => read_object(&path),
                _ => Err(format!("There is no look called {name}.")),
            };
            match found {
                Ok(look) => base = look,
                Err(e) => problem = Some(e),
            }
        }
        base.remove("look");
        let mut prefs = Self {
            own,
            base,
            all: Map::new(),
            problem,
        };
        prefs.combine();
        Ok(prefs)
    }

    fn combine(&mut self) {
        self.all = defaults();
        overlay(&mut self.all, &self.base);
        overlay(&mut self.all, &self.own);
    }

    pub fn set(&mut self, at: &[&str], value: Option<Value>) -> Result<(), String> {
        let mut saved = Self::load()?;
        saved.put(at, value);
        write_object(&path(), &saved.own)?;
        *self = saved;
        Ok(())
    }

    pub fn put(&mut self, at: &[&str], value: Option<Value>) {
        let usual = lookup(&self.base, at)
            .cloned()
            .or_else(|| lookup(&defaults(), at).cloned());
        let value = value.filter(|v| !usual.is_some_and(|u| same(&u, v)));
        put(&mut self.own, at, value);
        self.combine();
    }

    pub fn save_look(&mut self, name: &str) -> Result<(), String> {
        let path_of = look_path(name).ok_or("Use letters, numbers, spaces and dashes.")?;
        let saved = Self::load()?;
        if path_of.exists() && saved.look() != Some(name) {
            return Err(format!("There is already a look called {name}."));
        }
        let mut look = saved.base.clone();
        overlay(&mut look, &saved.own);
        look.remove("look");
        look.remove("keys");
        look.remove(setup::KEY);
        write_object(&path_of, &look)?;
        let mut own = Map::new();
        for kept in ["keys", setup::KEY] {
            if let Some(value) = saved.own.get(kept) {
                own.insert(kept.into(), value.clone());
            }
        }
        own.insert("look".into(), json!(name));
        write_object(&path(), &own)?;
        *self = Self::load()?;
        Ok(())
    }

    pub fn clear(&mut self) -> Result<(), String> {
        let mut saved = Self::load()?;
        saved
            .own
            .retain(|key, _| key == "look" || key == "keys" || key == setup::KEY);
        write_object(&path(), &saved.own)?;
        *self = Self::load()?;
        Ok(())
    }

    pub fn look(&self) -> Option<&str> {
        self.own.get("look").and_then(Value::as_str)
    }

    pub fn differs(&self) -> bool {
        self.own
            .keys()
            .any(|k| k != "look" && k != "mode" && k != "keys" && k != setup::KEY)
    }

    fn at(&self, at: &[&str]) -> &Value {
        lookup(&self.all, at).unwrap_or(&Value::Null)
    }

    pub fn word(&self, at: &[&str], known: &[&'static str]) -> &'static str {
        let said = self.at(at).as_str().unwrap_or_default();
        let fallback = known.first().copied().unwrap_or_default();
        known
            .iter()
            .copied()
            .find(|k| k.eq_ignore_ascii_case(said))
            .unwrap_or(fallback)
    }

    pub fn flag(&self, at: &[&str], default: bool) -> bool {
        self.at(at).as_bool().unwrap_or(default)
    }

    pub fn home(&self) -> &'static str {
        self.word(&["home"], &["new", "last"])
    }

    pub fn group(&self) -> &'static str {
        self.word(
            &["sidebar", "group"],
            &["status", "date", "project", "none"],
        )
    }

    pub fn sidebar_left(&self) -> bool {
        self.word(&["sidebar", "side"], &["left", "right"]) == "left"
    }

    pub fn follows(&self) -> bool {
        self.flag(&["pane", "follow"], true) && self.shows("live_tab")
    }

    pub fn pane_right(&self) -> bool {
        self.word(&["pane", "side"], &["right", "left"]) == "right"
    }

    pub fn plain(&self) -> bool {
        self.word(&["style"], &["gray", "plain"]) == "plain"
    }

    pub fn hidden_accounts(&self) -> Vec<String> {
        let keys = self.at(&["accounts", "hidden"]).as_array();
        keys.into_iter()
            .flatten()
            .filter_map(|k| k.as_str().map(Into::into))
            .collect()
    }

    pub fn emails(&self) -> bool {
        self.flag(&["accounts", "emails"], true)
    }

    pub fn moves(&self) -> bool {
        self.flag(&["motion"], true)
    }

    pub fn dithered(&self) -> bool {
        !self.plain()
    }

    pub fn wallpaper(&self) -> Option<Wallpaper> {
        let said = self.text("art", THEMED);
        if said.eq_ignore_ascii_case(THEMED) {
            return None;
        }
        let mut out = Wallpaper::new(&said);
        out.dithered = self.word(&["art_drawn"], &["plain", "dithered"]) == "dithered";
        out.position = self.text("art_position", "center").to_lowercase();
        Some(out)
    }

    pub fn art_every(&self) -> (&'static str, Option<Duration>) {
        let said = self.word(&["art_every"], &["never", "15 minutes", "hour", "day"]);
        let minutes = match said {
            "15 minutes" => Some(15),
            "hour" => Some(60),
            "day" => Some(24 * 60),
            _ => None,
        };
        (said, minutes.map(|m| Duration::from_secs(m * 60)))
    }

    pub fn art_fps(&self) -> f32 {
        let said = self.at(&["art_fps"]).as_f64().unwrap_or(15.);
        (said as f32).clamp(1., 60.)
    }

    pub fn strength(&self) -> Option<f32> {
        let said = self.at(&["art_strength"]).as_f64()?;
        Some((said as f32).clamp(STRENGTH.0, STRENGTH.1))
    }

    pub fn art_in_chats(&self) -> bool {
        self.word(&["art_in_chats"], &["dimmed", "off"]) == "dimmed"
    }

    pub fn headline(&self) -> bool {
        self.word(&["question"], &["bubble", "headline"]) == "headline"
    }

    pub fn density(&self) -> (&'static str, f32) {
        let name = self.text("density", "");
        DENSITIES
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            .unwrap_or(DENSITIES[1])
    }

    pub fn corners(&self) -> f32 {
        let said = self.at(&["corners"]).as_f64().unwrap_or_default();
        (said as f32).clamp(0., 24.)
    }

    pub fn items(&self) -> Vec<String> {
        let listed = self.at(&["sidebar", "items"]).as_array();
        let usual = ["main", "new", "search"].map(|id| json!(id));
        let mut out: Vec<String> = Vec::new();
        for item in listed.map_or(&usual[..], Vec::as_slice) {
            let Some(item) = item.as_str().map(str::trim) else {
                continue;
            };
            let known = views::find(item, Place::Sidebar).is_some()
                || pages::find(item).is_some()
                || item.strip_prefix('/').is_some_and(|c| !c.is_empty());
            if known && self.view_shown(item) && !out.iter().any(|o| o == item) {
                out.push(item.into());
            }
        }
        if listed.is_none() {
            out.extend(pages::all().into_iter().map(|p| p.id));
        }
        out
    }

    pub fn notify_after(&self) -> u64 {
        self.at(&["notify_after"]).as_u64().unwrap_or_default()
    }

    pub fn search(&self) -> &'static str {
        self.word(&["search"], &["duckduckgo", "google", "bing"])
    }

    pub fn editor(&self) -> &str {
        self.at(&["editor"]).as_str().unwrap_or("auto")
    }

    pub fn meet_pages(&mut self) -> Result<(), String> {
        let ids = |key: &str| -> Option<Vec<String>> {
            Some(crate::config::actions::texts(&json!(
                self.at(&["sidebar", key]).as_array()?
            )))
        };
        let Some(mut items) = ids("items") else {
            return Ok(());
        };
        let known = ids("known");
        let mut met = known.clone().unwrap_or_default();
        for page in pages::all() {
            if met.contains(&page.id) {
                continue;
            }
            if known.is_some() && !items.contains(&page.id) {
                items.push(page.id.clone());
            }
            met.push(page.id);
        }
        if known.as_ref() == Some(&met) {
            return Ok(());
        }
        let mut saved = Self::load()?;
        saved.put(&["sidebar", "items"], Some(json!(items)));
        saved.put(&["sidebar", "known"], Some(json!(met)));
        write_object(&path(), &saved.own)?;
        *self = saved;
        Ok(())
    }

    pub fn links_here(&self) -> bool {
        self.word(&["links"], &["gray", "browser"]) == "gray" && plugins::owned(Owner::Browser)
    }

    pub fn custom_frontend(&self) -> Option<String> {
        self.own
            .get("custom_frontend")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    pub fn limits_shown(&self) -> bool {
        self.flag(&["usage", "shown"], true)
    }

    pub fn allowed(&self, id: &str) -> bool {
        match id {
            "spend" => plugins::owned(Owner::Spend),
            "subagents" => plugins::owned(Owner::Subagents),
            "browser" => plugins::owned(Owner::Browser),
            "inbox" => self.shows("inbox"),
            "limits" => self.limits_shown(),
            _ => true,
        }
    }

    pub fn view_shown(&self, id: &str) -> bool {
        match id {
            "inbox" => self.shows("inbox"),
            _ => true,
        }
    }

    pub fn order(&self, area: &str, parts: &[Part]) -> Vec<String> {
        let allowed = |id: &str| match (area, id) {
            ("pane", "browser") => plugins::owned(Owner::Browser),
            _ => true,
        };
        let mut out: Vec<String> = Vec::new();
        for id in self.at(&["order", area]).as_array().into_iter().flatten() {
            let Some(id) = id.as_str() else { continue };
            let known = parts.iter().any(|p| p.id == id) || id.starts_with("plugin.");
            if known && allowed(id) && (id == GAP || !out.iter().any(|o| o == id)) {
                out.push(id.into());
            }
        }
        for (i, part) in parts.iter().enumerate() {
            if !allowed(part.id) || out.iter().any(|o| o == part.id) {
                continue;
            }
            let before = |o: &String| parts[..i].iter().any(|p| p.id == o);
            let at = out.iter().rposition(before).map_or(0, |at| at + 1);
            out.insert(at, part.id.into());
        }
        for (id, _) in pages::added(area) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    pub fn colors(&self, dark: bool, theme: &str) -> Map<String, Value> {
        let group = self.all.get(colors_key(dark)).and_then(Value::as_object);
        let colors = group.and_then(|g| g.get(theme)).and_then(Value::as_object);
        colors.cloned().unwrap_or_default()
    }

    fn text(&self, key: &str, default: &str) -> String {
        self.all
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(default)
            .to_string()
    }

    pub fn mode(&self) -> Mode {
        let name = self.text("mode", "");
        Mode::ALL
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(&name))
            .unwrap_or(Mode::System)
    }

    pub fn theme(&self, dark: bool) -> String {
        self.text(theme_key(dark), "Gray")
    }

    pub fn size(&self, key: &str, default: f32) -> f32 {
        let size = self.all.get(key).and_then(Value::as_f64);
        size.map_or(default, |s| (s as f32).clamp(10., 22.))
    }

    pub fn zoom(&self) -> f32 {
        let zoom = self.all.get("zoom").and_then(Value::as_f64);
        zoom.map_or(100., |z| (z as f32).clamp(ZOOM.0, ZOOM.1))
    }

    pub fn recalls_all(&self) -> bool {
        self.text("recall", "chat").eq_ignore_ascii_case("all")
    }

    pub fn text_font(&self) -> SharedString {
        self.text("text_font", TEXT_FONT).into()
    }

    pub fn code_font(&self) -> SharedString {
        self.text("code_font", CODE_FONT).into()
    }

    pub fn width(&self) -> (&'static str, f32) {
        let name = self.text("width", "");
        WIDTHS
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            .unwrap_or(WIDTHS[1])
    }

    pub fn pictures(&self) -> (&'static str, (f32, f32)) {
        let name = self.text("pictures", "");
        PICTURES
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            .unwrap_or(PICTURES[1])
    }

    pub fn notify(&self) -> bool {
        self.flag(&["notify"], true)
    }

    pub fn limit(&self, provider: &str) -> Option<&str> {
        self.at(&["usage", "limits", provider]).as_str()
    }

    pub fn with_limit(&self, provider: &str, limit: Option<&str>) -> Value {
        let mut all = self
            .at(&["usage", "limits"])
            .as_object()
            .cloned()
            .unwrap_or_default();
        match limit {
            Some(limit) => all.insert(provider.into(), limit.into()),
            None => all.remove(provider),
        };
        Value::Object(all)
    }

    pub fn counts_left(&self) -> bool {
        self.word(&["usage", "count"], &["left", "used"]) == "left"
    }

    pub fn steps(&self) -> Steps {
        let mode = |key| match self.word(&[key], &["folded", "listed", "open", "hidden"]) {
            "listed" => Fold::Listed,
            "open" => Fold::Open,
            "hidden" => Fold::Hidden,
            _ => Fold::Folded,
        };
        Steps {
            thinking: mode("thinking"),
            tools: mode("tools"),
            hidden: KINDS
                .iter()
                .filter(|(_, key, _)| !self.shows(key))
                .fold(0, |all, (_, _, kind)| all | kind),
        }
    }

    pub fn shows(&self, what: &str) -> bool {
        self.flag(&["show", what], true)
    }

    pub fn shortcuts(&self) -> Vec<Shortcut> {
        let empty = Map::new();
        let own = self
            .all
            .get("keys")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let parsed = |v: &Value| {
            v.as_str()
                .filter(|k| strokes(k).is_some())
                .map(str::to_string)
        };
        let mut out: Vec<Shortcut> = COMMANDS
            .iter()
            .filter(|c| self.allowed(c.id))
            .map(|c| Shortcut {
                id: c.id.into(),
                title: c.title.into(),
                keys: match own.get(c.id) {
                    Some(v) => parsed(v),
                    None => Some(c.keys.to_string()).filter(|k| !k.is_empty()),
                },
                changed: own.contains_key(c.id),
            })
            .collect();
        out.extend(
            own.iter()
                .filter(|(id, _)| id.starts_with('/'))
                .map(|(id, keys)| Shortcut {
                    id: id.clone(),
                    title: id.clone(),
                    keys: parsed(keys),
                    changed: true,
                }),
        );
        for action in crate::config::actions::all() {
            if action.place == "message" {
                continue;
            }
            let taken = |k: &String| out.iter().any(|s| s.keys.as_ref() == Some(k));
            let keys = match own.get(&action.id) {
                Some(v) => parsed(v),
                None => action.keys.filter(|k| !taken(k)),
            };
            out.push(Shortcut {
                changed: own.contains_key(&action.id),
                title: action.title.unwrap_or(action.plugin),
                id: action.id,
                keys,
            });
        }
        out
    }
}

pub fn theme_key(dark: bool) -> &'static str {
    if dark { "dark_theme" } else { "light_theme" }
}

pub fn colors_key(dark: bool) -> &'static str {
    if dark { "dark_colors" } else { "light_colors" }
}

fn put(map: &mut Map<String, Value>, at: &[&str], value: Option<Value>) {
    match at {
        [] => {}
        [key] => {
            match value {
                Some(value) => map.insert(key.to_string(), value),
                None => map.remove(*key),
            };
        }
        [key, rest @ ..] => {
            let inner = map.get(*key).and_then(Value::as_object);
            let mut inner = inner.cloned().unwrap_or_default();
            put(&mut inner, rest, value);
            if inner.is_empty() {
                map.remove(*key);
            } else {
                map.insert(key.to_string(), Value::Object(inner));
            }
        }
    }
}

pub fn stamps() -> Vec<(PathBuf, Option<SystemTime>)> {
    let home = gray_home();
    let mut files = vec![
        path(),
        home.join("plugins").join("lock.json"),
        home.join("plugins").join("parts.json"),
        home.join("keybindings.json"),
    ];
    let own = crate::data_dir();
    for dir in [
        home.join("themes"),
        home.join("plugin-settings"),
        own.join("looks"),
        own.join("icons"),
    ] {
        let inside = fs::read_dir(dir).into_iter().flatten().flatten();
        files.extend(inside.map(|e| e.path()));
    }
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let at = fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, at)
        })
        .collect()
}

pub fn command_stamps() -> Vec<(PathBuf, Option<SystemTime>)> {
    let dir = gray_home().join("plugins");
    let mut files = vec![dir.join("lock.json"), gray_home().join("mcp.json")];
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with("-manifest.json") || name.ends_with("-completion.json") {
            files.push(path);
        }
    }
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let at = fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, at)
        })
        .collect()
}
