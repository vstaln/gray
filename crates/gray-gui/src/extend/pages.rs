use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconNamed, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::{Act, Conv, Gray, Tab, complain, home};
use crate::art::brands;
use crate::art::icons::GIcon;
use crate::chat::model::{Kind, Row};
use crate::code::projects;
use crate::code::projects::Chat;
use crate::config::actions;
use crate::config::prefs::{gray_home, read_object};
use crate::config::settings::section;
use crate::extend::plugins;
use crate::look::theme::{Ink, ink, px};
use crate::system::remote;
use crate::view::{markdown, spinner};

mod draw;
mod edit;
mod hosted;
mod live;
mod popped;
mod strips;

const OPEN: Duration = Duration::from_secs(3);
const NEAR: Duration = Duration::from_secs(10);
const AWAY: Duration = Duration::from_secs(60);
pub const SPOTS: [(&str, &str); 11] = [
    ("window", "in its own window"),
    ("pane", "in the side panel"),
    ("sidebar", "under the chat list"),
    ("welcome", "in an empty chat"),
    ("reply", "under a reply"),
    ("message", "in a message's menu"),
    ("command", "in the palette"),
    ("settings:general", "in Settings, General"),
    ("settings:layout", "in Settings, Layout"),
    ("settings:appearance", "in Settings, Appearance"),
    ("settings:accounts", "in Settings, Accounts"),
];

static ALL: RwLock<Vec<Page>> = RwLock::new(Vec::new());

#[derive(Clone, PartialEq)]
pub struct Page {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub about: String,
    pub icon: GIcon,
    pub place: &'static str,
    session: Option<String>,
    cwd: PathBuf,
    argv: Vec<String>,
    command: String,
    chat: Vec<String>,
    general: bool,
    key: String,
}

impl Page {
    fn ask(&self, words: &[String]) -> Result<String, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        plugins::ask(&self.plugin, &self.cwd, self.session.as_deref(), &words)
    }

    fn within(self, conv: &Conv, mark: &str) -> Self {
        let far = remote::far(&conv.cwd);
        Self {
            id: format!("{}@{}{mark}", self.id, conv.slot()),
            session: conv.session.clone(),
            cwd: if far { home() } else { conv.cwd.clone() },
            ..self
        }
    }
}

struct Edit {
    page: String,
    argv: Vec<String>,
    input: Entity<TextareaState>,
    was: String,
    _typed: Subscription,
}

struct Field {
    input: Entity<InputState>,
    was: String,
    _typed: Subscription,
}

#[derive(Default)]
pub struct Pages {
    pub open: Option<String>,
    pub pane: Option<String>,
    pub beside: bool,
    flying: BTreeSet<String>,
    stripping: bool,
    said: BTreeMap<String, Result<Value, String>>,
    asked: BTreeMap<String, Instant>,
    busy: BTreeSet<String>,
    sure: Option<String>,
    edit: Option<Edit>,
    typed: BTreeMap<(String, Vec<String>), String>,
    pub unfolded: BTreeSet<String>,
    fields: BTreeMap<(String, Vec<String>), Field>,
    sub: Option<Page>,
    trail: Vec<Page>,
    strips: BTreeMap<(String, String), Value>,
    stale: BTreeSet<(String, String)>,
    pending: Option<(String, String)>,
    want: Option<String>,
    popped: BTreeMap<String, Option<AnyWindowHandle>>,
    live: BTreeMap<String, Entity<live::Live>>,
    hosted: Option<hosted::Hosted>,
    tucked: Option<(usize, PathBuf)>,
    left: BTreeMap<String, live::Left>,
}

impl Pages {
    pub fn touch(&mut self, session: &str, kind: &str, name: &str) {
        for ((page, of), strip) in &self.strips {
            let named = || {
                every()
                    .iter()
                    .any(|p| p.id == *page && !p.key.is_empty() && p.key == name)
            };
            if of == session && (kind != "tool_result" || !strip.is_null() || named()) {
                self.stale.insert((page.clone(), of.clone()));
            }
        }
    }

    fn touch_all(&mut self) {
        self.stale.extend(self.strips.keys().cloned());
    }
}

fn every() -> Vec<Page> {
    ALL.read().map(|all| all.clone()).unwrap_or_default()
}

pub fn all() -> Vec<Page> {
    every().into_iter().filter(|p| p.place.is_empty()).collect()
}

pub fn of(plugin: &str) -> Vec<Page> {
    every().into_iter().filter(|p| p.plugin == plugin).collect()
}

pub fn added(area: &str) -> Vec<(String, String)> {
    let pages = every().into_iter().filter(|p| p.place == area);
    let actions = actions::all().into_iter().filter(|a| a.place == area);
    pages
        .map(|p| (p.id, p.title))
        .chain(actions.map(|a| (a.id, a.title.unwrap_or(a.plugin))))
        .collect()
}

pub fn find(id: &str) -> Option<Page> {
    all().into_iter().find(|p| p.id == id)
}

pub fn commanded(line: &str) -> Option<String> {
    let found = all().into_iter().find(|p| p.command == line);
    found.map(|p| p.id)
}

pub fn reload() {
    let dir = gray_home().join("plugins");
    let object =
        |name: &str| -> Map<String, Value> { read_object(&dir.join(name)).unwrap_or_default() };
    let lock = object("lock.json");
    let plugins = lock.get("plugins").and_then(Value::as_object);
    let mut found = vec![Page {
        id: projects::PAGE.into(),
        plugin: String::new(),
        title: "Projects".into(),
        about: "Chats that share instructions and files".into(),
        icon: GIcon::Folder,
        place: "",
        session: None,
        cwd: home(),
        argv: vec!["list".into()],
        command: "/projects".into(),
        chat: Vec::new(),
        general: false,
        key: String::new(),
    }];
    for (plugin, entry) in plugins.into_iter().flatten() {
        if entry["enabled"] == false {
            continue;
        }
        let manifest = object(&format!("{plugin}-manifest.json"));
        let listed = manifest.get("pages").and_then(Value::as_array);
        for page in listed.into_iter().flatten() {
            let text = |key: &str| page[key].as_str().filter(|t| !t.trim().is_empty());
            let (Some(id), Some(title)) = (text("id"), text("title")) else {
                continue;
            };
            let argv = actions::texts(&page["argv"]);
            if argv.is_empty() {
                continue;
            }
            found.push(Page {
                id: format!("plugin.{plugin}.{id}"),
                plugin: plugin.clone(),
                place: SPOTS
                    .into_iter()
                    .map(|spot| spot.0)
                    .filter(|p| !matches!(*p, "message" | "command"))
                    .chain(["settings"])
                    .find(|p| page["place"] == *p)
                    .unwrap_or_default(),
                session: None,
                cwd: home(),
                title: title.into(),
                about: text("description").unwrap_or_default().into(),
                icon: text("icon").and_then(GIcon::named).unwrap_or(GIcon::Plug),
                argv,
                command: text("command").unwrap_or_default().into(),
                chat: actions::texts(&page["chat"]),
                general: page["chat_in"] == "general",
                key: text("key").unwrap_or_default().into(),
            });
        }
    }
    if let Ok(mut all) = ALL.write() {
        *all = found;
    }
}

fn read(page: &Page, chats: &[Chat]) -> Result<Value, String> {
    if page.plugin.is_empty() {
        let words: Vec<&str> = page.argv.iter().map(String::as_str).collect();
        return projects::answer(&words, chats);
    }
    let said = page.ask(&page.argv)?;
    let said: Value =
        serde_json::from_str(&said).map_err(|_| format!("{} sent no page", page.title))?;
    match said["version"] == 1 {
        true => Ok(said),
        false => Err(format!("{} needs a newer Gray", page.title)),
    }
}

fn meter(at: String, said: &Value) -> Option<Div> {
    let done = said[0].as_f64()?;
    let total = said[1].as_f64().filter(|t| *t > 0.)?;
    let bar = Progress::new(SharedString::from(at))
        .value((done / total * 100.) as f32)
        .accessibility_label("Progress");
    Some(div().w_full().max_w(px(280.)).child(bar))
}

fn tone(said: &Value, ink: &Ink) -> Hsla {
    match said.as_str() {
        Some("warn") => ink.warn,
        _ => ink.mute,
    }
}

impl Gray {
    fn chats_for(&self, page: &Page) -> Vec<Chat> {
        let own = page.plugin.is_empty();
        let chats = self.sessions.iter().filter(|_| own);
        let chat = |s: &crate::app::Session| Chat {
            id: s.id.clone(),
            title: s.title.clone(),
            cwd: s.cwd.clone(),
        };
        chats.map(chat).collect()
    }

    pub fn page_pick(
        &mut self,
        page: String,
        mut argv: Vec<String>,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    argv.extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
                    this.page_do(page, argv, true, window, cx);
                }
                Ok(Err(_)) => complain("The file chooser could not be opened.".into(), window, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub fn page_open(&self, id: &str) -> bool {
        let whole = self.home && self.settings.is_none() && self.pages.open.as_deref() == Some(id);
        whole || self.host_page() == Some(id)
    }

    fn page_shown(&self, page: &Page) -> bool {
        match page.place {
            "settings" => {
                self.settings == Some(Tab::Plugins)
                    && !self.shelf
                    && self.plugin_page.optioned.contains(&page.plugin)
            }
            "" => match &self.pages.sub {
                Some(sub) if sub.id == page.id => sub
                    .id
                    .split('#')
                    .next()
                    .is_some_and(|of| self.page_open(of)),
                Some(sub) if sub.id.split('#').next() == Some(page.id.as_str()) => false,
                _ => self.page_open(&page.id),
            },
            "window" => matches!(self.pages.popped.get(&page.id), Some(Some(_))),
            _ => self.on_show().iter().any(|p| p.id == page.id),
        }
    }

    fn known_pages(&self) -> Vec<Page> {
        let mut pages = every();
        pages.retain(|p| matches!(p.place, "" | "settings"));
        pages.extend(self.pages.sub.clone());
        pages.extend(self.on_show());
        pages.extend(self.parts("window"));
        pages
    }

    pub fn parts(&self, area: &str) -> Vec<Page> {
        let all = every();
        let ids = self.prefs.order(area, &[]).into_iter();
        ids.filter(|id| self.prefs.shows(id))
            .filter_map(|id| all.iter().find(|p| p.place == area && p.id == id).cloned())
            .collect()
    }

    pub fn pane_page(&self) -> Option<Page> {
        let id = self.pages.pane.as_ref()?;
        let page = self.parts("pane").into_iter().find(|p| p.id == *id)?;
        Some(page.within(self.conv(), ""))
    }

    fn parts_at(&self, area: &str, side: usize) -> Vec<Page> {
        let conv = self.conv_at(side);
        let away = self.home && !(self.boxed && side == 0);
        if self.settings.is_some() || self.veiled.1 || away || conv.loading {
            return Vec::new();
        }
        let mark = match area {
            "welcome" if self.talks[side].rows.is_empty() => String::new(),
            "reply" if !self.home => match self.replied(side) {
                Some(t) => format!("@{}", conv.turns[t].started),
                None => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let parts = self.parts(area).into_iter();
        parts.map(|p| p.within(conv, &mark)).collect()
    }

    fn replied(&self, side: usize) -> Option<usize> {
        let conv = self.conv_at(side);
        let last = conv.turns.len().checked_sub(1)?;
        conv.turns.iter().enumerate().rposition(|(t, turn)| {
            !(turn.running || conv.running && t == last) && !turn.answer().is_empty()
        })
    }

    fn on_show(&self) -> Vec<Page> {
        let mut out = Vec::new();
        let pane = self.pane_view.pane == Some("plugin") && !self.home && !self.zen;
        if pane && self.settings.is_none() {
            out.extend(self.pane_page());
        }
        if self.pages.beside {
            let open = |p: &Page| self.pages.unfolded.contains(&p.id);
            out.extend(self.parts("sidebar").into_iter().filter(open));
        }
        let area = self.settings.and_then(Tab::area);
        out.extend(area.into_iter().flat_map(|area| self.parts(area)));
        for side in 0..self.talks.len() {
            out.extend(self.parts_at("welcome", side));
            out.extend(self.parts_at("reply", side));
        }
        out
    }

    pub fn page_sub(
        &mut self,
        id: String,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.split('#').next().unwrap_or_default().to_string();
        let whole = |p: &Page| p.id == id && matches!(p.place, "" | "settings");
        let Some(page) = every().into_iter().find(whole) else {
            return;
        };
        let mut trail = std::mem::take(&mut self.pages.trail);
        let from = self.pages.sub.take();
        trail.extend(from.filter(|p| p.id.split('#').next() == Some(id.as_str())));
        self.show_page(id.clone(), window, cx);
        let sub = Page {
            id: format!("{id}#{}", argv.join(" ")),
            argv,
            place: "",
            command: String::new(),
            chat: Vec::new(),
            ..page
        };
        if let Some(at) = trail.iter().position(|p| p.id == sub.id) {
            trail.truncate(at);
        }
        self.pages.trail = trail;
        self.pages.asked.remove(&sub.id);
        self.pages.sub = Some(sub);
    }

    fn page_back(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut trail = std::mem::take(&mut self.pages.trail);
        let to = trail.pop();
        self.show_page(id, window, cx);
        if let Some(page) = &to {
            self.pages.asked.remove(&page.id);
        }
        self.pages.trail = trail;
        self.pages.sub = to;
    }

    pub fn open_goal(
        &mut self,
        title: &str,
        goal: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = commanded("/goal").or_else(|| {
            let id = "plugin.tasks.goals";
            every().iter().any(|p| p.id == id).then(|| id.into())
        }) else {
            return;
        };
        if goal.is_empty() {
            self.show_page(page.clone(), window, cx);
            self.pages.want = Some(title.into());
            self.seek_goal(&page, window, cx);
        } else {
            let argv = ["goal", "page", "show", goal].map(String::from);
            self.page_sub(page, argv.into(), window, cx);
        }
    }

    fn seek_goal(&mut self, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(want) = self.pages.want.as_deref() else {
            return;
        };
        let want = want.trim_end_matches('\u{2026}');
        let Some(Ok(said)) = self.pages.said.get(page) else {
            return;
        };
        let rows = said["sections"].as_array().into_iter().flatten();
        let rows = rows.flat_map(|s| s["rows"].as_array().into_iter().flatten());
        let titled = |row: &&Value| {
            let title = row["title"].as_str().unwrap_or_default();
            let title = title.trim_end_matches('\u{2026}');
            !want.is_empty() && (title.starts_with(want) || want.starts_with(title))
        };
        let exact = |row: &&Value| {
            row["title"]
                .as_str()
                .is_some_and(|t| t.trim_end_matches('\u{2026}') == want)
        };
        let all: Vec<&Value> = rows.collect();
        let found = all.iter().copied().find(exact);
        let found = found.or_else(|| all.iter().copied().find(titled));
        let argv = found.map(|row| actions::texts(&row["open"]));
        if let Some(argv) = argv.filter(|a| !a.is_empty()) {
            self.pages.want = None;
            self.page_sub(page.into(), argv, window, cx);
        }
    }

    pub fn page_run(
        &mut self,
        side: usize,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let had = self.typed_in(side, cx);
        self.fill(line, window, cx);
        self.submit(window, cx);
        if self.typed_in(side, cx) != line && !had.is_empty() {
            self.fill(&had, window, cx);
        }
    }

    pub fn page_run_in(
        &mut self,
        chat: String,
        line: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Act::Open(chat.clone()), window, cx);
        self.pages.pending = Some((chat, line));
        cx.notify();
    }

    fn run_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((chat, line)) = self.pages.pending.clone() else {
            return;
        };
        let side = (0..self.talks.len()).find(|side| {
            let conv = self.conv_at(*side);
            conv.session.as_deref() == Some(chat.as_str()) && !conv.loading
        });
        if let Some(side) = side {
            self.pages.pending = None;
            self.page_run(side, &line, window, cx);
        }
    }

    pub fn show_page(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.asked.remove(&id);
        self.pages.sure = None;
        self.set_aside(cx);
        self.pages.sub = None;
        self.pages.trail.clear();
        self.pages.want = None;
        self.pages.open = Some(id);
        self.pages.hosted = None;
        self.home = true;
        self.boxed = false;
        self.settings = None;
        self.home_focus.focus(window, cx);
        if self.searching() {
            self.reopen_search(window, cx);
        }
        self.keep_live(window, cx);
        cx.notify();
    }

    fn ask_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        for page in self.known_pages() {
            let shown = self.page_shown(&page);
            let waits = !matches!(page.place, "" | "window") && !shown;
            if waits || self.pages.flying.contains(&page.id) {
                continue;
            }
            let said = self.pages.said.get(&page.id);
            let failed = !matches!(page.place, "" | "settings") && matches!(said, Some(Err(_)));
            let wait = match (failed, shown) {
                (false, true) => OPEN,
                (false, false) if page.place == "window" => NEAR,
                _ => AWAY,
            };
            let asked = self.pages.asked.get(&page.id);
            let due = match page.place {
                "reply" => said.is_none(),
                _ => asked.is_none_or(|at| now.duration_since(*at) >= wait),
            };
            if !due {
                continue;
            }
            self.pages.asked.insert(page.id.clone(), now);
            self.pages.flying.insert(page.id.clone());
            let (from, chats) = (page.clone(), self.chats_for(&page));
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || tx.send_blocking(read(&from, &chats)));
            cx.spawn_in(window, async move |this, cx| {
                let said = rx.recv().await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.pages.flying.remove(&page.id);
                    if let Ok(said) = said {
                        this.page_said(page, said, window, cx);
                    }
                });
            })
            .detach();
        }
    }

    fn page_said(
        &mut self,
        page: Page,
        said: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.pages.said.get(&page.id);
        let same = before == Some(&said);
        let badge = |said: &Result<Value, String>| {
            let said = said.as_ref().ok()?;
            Some(said["badge"].as_u64().unwrap_or_default())
        };
        let more = before
            .and_then(badge)
            .zip(badge(&said))
            .is_some_and(|(was, now)| now > was);
        let looking = self.page_shown(&page) && window.is_window_active();
        let moved = before.is_some() && !same;
        if let Ok(now) = &said {
            let notice = now["notice"].as_str().unwrap_or_default();
            if more
                && !window.is_window_active()
                && self.prefs.notify()
                && plugins::owned(crate::extend::plugins::Owner::Notify)
                && !notice.is_empty()
            {
                cx.show_system_notification(SystemNotification {
                    tag: page.id.clone().into(),
                    title: page.title.clone().into(),
                    body: notice.to_string().into(),
                    actions: Vec::new(),
                });
            }
            let seen = actions::texts(&now["seen"]);
            let unseen = now["badge"].as_u64().is_some_and(|n| n > 0);
            if looking && unseen && !seen.is_empty() {
                let (plugin, cwd) = (page.plugin.clone(), page.cwd.clone());
                let session = page.session.clone();
                cx.background_spawn(async move {
                    let words: Vec<&str> = seen.iter().map(String::as_str).collect();
                    let _ = plugins::ask(&plugin, &cwd, session.as_deref(), &words);
                })
                .detach();
            }
        }
        if let ("window", Ok(now)) = (page.place, &said) {
            self.pop_page(&page.id, &page.title, now["show"] == true, cx);
        }
        if same {
            return;
        }
        if moved {
            self.pages.touch_all();
        }
        let id = page.id.clone();
        if let Ok(said) = &said {
            self.seed_fields(&id, said, window, cx);
        }
        self.pages.said.insert(page.id, said);
        if self.pages.open.as_ref() == Some(&id) {
            self.seek_goal(&id, window, cx);
        }
        cx.notify();
    }

    pub fn has_welcome_page(&self, side: usize) -> bool {
        !self.parts_at("welcome", side).is_empty()
    }

    pub fn page_welcome(&self, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let pages = self.parts_at("welcome", side);
        let bodies: Vec<Div> = pages
            .iter()
            .filter_map(|p| self.page_quiet(p, &ink, cx))
            .collect();
        (!pages.is_empty()).then(|| {
            div()
                .id(("page-welcome", side))
                .h(px((self.tall * 0.25).min(180.)))
                .mt(px(8.))
                .overflow_y_scroll()
                .when(!bodies.is_empty(), |s| {
                    let sheet = v_flex().px(px(14.)).pb(px(8.)).bg(ink.page.opacity(0.85));
                    s.child(sheet.children(bodies))
                })
                .into_any_element()
        })
    }

    pub fn page_reply(&self, side: usize, t: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = h_flex()
            .flex_1()
            .min_w_0()
            .h(ink.size(24.))
            .gap(px(6.))
            .overflow_hidden()
            .text_size(ink.size(12.));
        if self.replied(side) != Some(t) {
            return out;
        }
        for page in self.parts_at("reply", side) {
            let Some(Ok(said)) = self.pages.said.get(&page.id) else {
                continue;
            };
            let about = said["about"].as_str().unwrap_or_default();
            let about = div()
                .min_w_0()
                .truncate()
                .child(crate::view::first_line(about));
            out = out.child(about.text_color(tone(&said["tone"], ink)));
            for action in said["actions"].as_array().into_iter().flatten() {
                let button = self.page_button(&page.id, &page.id, action, cx);
                out = out.children(button.map(|b| b.xsmall().flex_none()));
            }
        }
        out
    }

    pub fn page_jump(&mut self, n: usize, cx: &mut Context<Self>) {
        let turns = self.conv().turns.iter().enumerate();
        let mut own = turns.flat_map(|(t, turn)| {
            let items = turn.items.iter().enumerate();
            let own = items.filter(|(_, item)| matches!(item.kind, Kind::User { .. }));
            own.map(move |(i, _)| Row::Item(t, i))
        });
        let row = n.checked_sub(1).and_then(|n| own.nth(n));
        let rows = &self.talks[self.at].rows;
        if let Some(ix) = rows.iter().position(|r| Some(*r) == row) {
            self.scroll_row(ix);
            cx.notify();
        }
    }

    pub fn page_view(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let sub = self
            .pages
            .sub
            .clone()
            .filter(|s| s.id.split('#').next() == Some(id));
        let back = sub.as_ref().map(|_| id.to_string());
        let page = sub.or_else(|| find(id));
        let id = page.as_ref().map_or(id, |p| p.id.as_str()).to_string();
        let id = id.as_str();
        if back.is_none() && self.live_fills(id) {
            return v_flex()
                .size_full()
                .track_focus(&self.home_focus)
                .children(self.page_filled(id))
                .into_any_element();
        }
        let mut column = v_flex().w_full().max_w(px(760.)).pb(ink.gap(48.));
        let said = self.pages.said.get(id);
        let known = said.and_then(|s| s.as_ref().ok());
        let title = known
            .and_then(|s| s["title"].as_str())
            .or_else(|| page.as_ref().map(|p| p.title.as_str()))
            .unwrap_or("This page is gone");
        if let Some(root) = back {
            let from = self.pages.trail.last();
            let from = from.and_then(|p| self.pages.said.get(&p.id)?.as_ref().ok());
            let from = from.and_then(|s| s["title"].as_str());
            let from = from.or_else(|| page.as_ref().map(|p| p.title.as_str()));
            column = column.child(
                h_flex().ml(px(-8.)).pb(ink.gap(6.)).child(
                    Button::new("page-back")
                        .small()
                        .ghost()
                        .icon(GIcon::ChevronLeft)
                        .label(from.unwrap_or_default().to_string())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.page_back(root.clone(), window, cx)
                        })),
                ),
            );
        }
        let mut head = h_flex().flex_wrap().gap(px(8.)).items_center().child(
            div()
                .flex_1()
                .min_w(px(220.))
                .text_size(ink.size(24.))
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_string()),
        );
        if let Some(said) = known {
            head = head.children(self.page_buttons(id, "page", &said["actions"], cx));
        }
        column = column.child(head);
        let quiet = |text: String, color| {
            div()
                .pt(ink.gap(6.))
                .text_size(ink.size(14.))
                .line_height(ink.size(21.))
                .text_color(color)
                .child(text)
        };
        match said {
            None => column = column.children(page.as_ref().map(|p| self.page_loading(p, &ink))),
            Some(Err(e)) => {
                let e = e.clone();
                column = column.children(page.as_ref().map(|p| self.page_failed(p, &e, &ink, cx)))
            }
            Some(Ok(said)) => {
                if let Some(about) = said["about"].as_str() {
                    let mut about = about.to_string();
                    let chat = said["chat"].as_str().unwrap_or_default();
                    if let Some(found) = self.sessions.iter().find(|s| s.id == chat) {
                        about = format!("{about}, in \u{201c}{}\u{201d}", found.title);
                    }
                    column = column.child(quiet(about, tone(&said["tone"], &ink)));
                }
                column = column.children(
                    meter(format!("{id}-meter"), &said["meter"]).map(|m| m.pt(ink.gap(8.))),
                );
                let first = &said["sections"][0];
                let lead = match (first["title"].as_str(), first["fold"] == true) {
                    (None | Some(""), _) => 24.,
                    (_, true) => 16.,
                    _ => 0.,
                };
                let editor = self.page_editor(id, "page", &said["actions"], &ink, cx);
                let fields = self.page_fields(id, &said["actions"], &ink, cx);
                column = column
                    .children(editor.map(|e| e.pt(ink.gap(16.))))
                    .children(fields.into_iter().map(|f| f.mt(ink.gap(24.))))
                    .children(self.page_live(id, &ink))
                    .child(self.page_sections(id, said, &ink, cx).pt(ink.gap(lead)));
            }
        }
        v_flex()
            .size_full()
            .track_focus(&self.home_focus)
            .child(self.topbar(None, hidden, cx))
            .child(
                div()
                    .id(SharedString::from(format!("page-{id}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_start()
                    .px(px(36.))
                    .child(column),
            )
            .into_any_element()
    }
}
