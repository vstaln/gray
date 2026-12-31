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
use crate::icons::GIcon;
use crate::model::{Kind, Row};
use crate::prefs::{gray_home, read_object};
use crate::projects::Chat;
use crate::settings::section;
use crate::theme::{Ink, ink, px};
use crate::view::{markdown, spinner};
use crate::{actions, brands, plugins, projects, remote};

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
}

struct Popped {
    gray: Entity<Gray>,
    id: String,
    _seen: Subscription,
}

impl Render for Popped {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.gray
            .update(cx, |gray, cx| gray.page_popped(&self.id, cx))
    }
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
        self.home && self.settings.is_none() && self.pages.open.as_deref() == Some(id)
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

    fn strips_due(&mut self) -> Vec<(Page, String)> {
        let mut due = Vec::new();
        let pages: Vec<Page> = every().into_iter().filter(|p| !p.chat.is_empty()).collect();
        for side in 0..self.talks.len() {
            let Some(session) = self.conv_at(side).session.clone() else {
                continue;
            };
            for page in &pages {
                if page.general && self.main.as_ref() != Some(&session) {
                    continue;
                }
                let key = (page.id.clone(), session.clone());
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    self.pages.strips.entry(key.clone())
                {
                    slot.insert(Value::Null);
                } else if !self.pages.stale.remove(&key) {
                    continue;
                }
                due.push((page.clone(), session.clone()));
            }
        }
        due
    }

    fn strips_of(&self, side: usize) -> impl Iterator<Item = (&str, &str, &Value)> {
        let session = self.conv_at(side).session.as_deref();
        self.pages
            .strips
            .iter()
            .filter(move |((_, of), said)| Some(of.as_str()) == session && said.is_object())
            .map(|((page, of), said)| (page.as_str(), of.as_str(), said))
    }

    pub fn stripped(&self, side: usize, status: &str) -> bool {
        self.strips_of(side)
            .any(|(page, ..)| every().iter().any(|p| p.id == page && p.key == status))
    }

    pub fn page_strips(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        self.strips_of(side)
            .map(|(page, session, strip)| self.page_strip(side, page, session, strip, ink, cx))
            .collect()
    }

    fn page_strip(
        &self,
        side: usize,
        page: &str,
        session: &str,
        strip: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = |key: &str| strip[key].as_str().unwrap_or_default().to_string();
        let place = format!("strip-{side}-{page}-{session}");
        let fold = format!("strip-{page}-{session}");
        let open = self.pages.unfolded.contains(&fold);
        let act = Act::PageFold(fold);
        let icon = strip["icon"]
            .as_str()
            .and_then(GIcon::named)
            .unwrap_or(GIcon::Plug);
        let ring = cx.theme().ring;
        let mut bar = h_flex()
            .min_h(ink.row(36.))
            .pl(px(14.))
            .pr(px(8.))
            .gap(px(8.))
            .text_size(ink.size(14.))
            .child(
                h_flex()
                    .id(SharedString::from(format!("{place}-fold")))
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|s| s.border_color(ring))
                    .child(Icon::new(icon).size(px(14.)).text_color(ink.mute))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(240.))
                            .truncate()
                            .child(text("title")),
                    )
                    .child(div().flex_none().text_color(ink.mute).child(text("count")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ink.mute)
                            .child(text("step")),
                    )
                    .child(
                        Icon::new(if open {
                            GIcon::ChevronDown
                        } else {
                            GIcon::ChevronRight
                        })
                        .size(px(13.))
                        .text_color(ink.mute),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            );
        let actions = strip["actions"].as_array().map_or(&[][..], Vec::as_slice);
        for action in actions.iter().filter(|a| a["page"].is_null()) {
            bar = bar.children(self.page_button(page, &place, action, cx));
        }
        let mut out = v_flex()
            .flex_none()
            .border_b_1()
            .border_color(ink.line)
            .child(bar);
        if open {
            let mut list = v_flex()
                .id(SharedString::from(format!("{place}-rows")))
                .max_h(px(240.))
                .overflow_y_scroll()
                .px(px(14.));
            list = list.children(meter(format!("{place}-meter"), &strip["meter"]));
            let rows = strip["rows"].as_array().into_iter().flatten();
            for (r, row) in rows.enumerate() {
                list = list.child(self.page_row(page, format!("{place}-{r}"), row, ink, cx));
            }
            let mut foot = h_flex().py(px(4.)).ml(px(-8.));
            for action in actions.iter().filter(|a| !a["page"].is_null()) {
                foot = foot.children(self.page_button(page, &place, action, cx));
            }
            out = out.child(list.child(foot));
        }
        out
    }

    pub fn page_badge(&self, id: &str) -> Option<u64> {
        let said = self.pages.said.get(id)?.as_ref().ok()?;
        said["badge"].as_u64().filter(|n| *n > 0)
    }

    pub fn show_page(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.asked.remove(&id);
        self.pages.sure = None;
        self.set_aside(cx);
        self.pages.sub = None;
        self.pages.trail.clear();
        self.pages.want = None;
        self.pages.open = Some(id);
        self.home = true;
        self.boxed = false;
        self.settings = None;
        self.home_focus.focus(window, cx);
        if self.searching() {
            self.reopen_search(window, cx);
        }
        cx.notify();
    }

    pub fn watch_pages(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let alive = this.update_in(cx, |this, window, cx| {
                    this.run_pending(window, cx);
                    this.keep_popped(cx);
                    this.ask_pages(window, cx);
                    this.ask_strips(cx);
                });
                if alive.is_err() {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
        })
        .detach();
    }

    fn keep_popped(&mut self, cx: &mut Context<Self>) {
        let live = cx.windows();
        for window in self.pages.popped.values_mut() {
            window.take_if(|w| !live.contains(w));
        }
        let wanted = self.parts("window");
        for page in every().into_iter().filter(|p| p.place == "window") {
            if !wanted.contains(&page) {
                self.pages.asked.remove(&page.id);
            }
        }
        let gone = |id: &&String| wanted.iter().all(|p| p.id != **id);
        let gone: Vec<String> = self.pages.popped.keys().filter(gone).cloned().collect();
        for id in gone {
            self.pop_page(&id, "", false, cx);
        }
    }

    fn pop_page(&mut self, id: &str, title: &str, show: bool, cx: &mut Context<Self>) {
        if !show {
            if let Some(Some(window)) = self.pages.popped.remove(id) {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                });
            }
            return;
        }
        if self.pages.popped.contains_key(id) {
            return;
        }
        self.pages.popped.insert(id.to_string(), None);
        let (gray, id, title) = (cx.entity(), id.to_string(), title.to_string());
        cx.defer(move |cx| {
            let small = size(px(380.), px(440.));
            let bounds = cx.primary_display().map_or_else(
                || Bounds::centered(None, small, cx),
                |screen| {
                    let gap = point(px(24.), px(64.));
                    let corner = screen.bounds().bottom_right();
                    Bounds::new(corner - point(small.width, small.height) - gap, small)
                },
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(260.), px(160.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                focus: false,
                app_id: Some("gray-gui".into()),
                ..Default::default()
            };
            let made = gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|cx| Popped {
                    gray: gray.clone(),
                    id: id.clone(),
                    _seen: cx.observe(&gray, |_, _, cx| cx.notify()),
                })
            });
            if let Ok((window, _)) = made {
                gray.update(cx, |gray, _| gray.pages.popped.insert(id, Some(window)));
            }
        });
    }

    fn page_popped(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let page = self.parts("window").into_iter().find(|p| p.id == id);
        let said = self.pages.said.get(id).and_then(|s| s.as_ref().ok());
        let about = said.and_then(|s| s["about"].as_str().map(|a| (a, tone(&s["tone"], &ink))));
        let about = about.map(|(text, color)| div().text_color(color).child(text.to_string()));
        div()
            .id("popped")
            .size_full()
            .overflow_y_scroll()
            .bg(ink.page)
            .text_color(ink.text)
            .font_family(cx.theme().font_family.clone())
            .text_size(ink.size(14.))
            .p(ink.gap(16.))
            .children(about)
            .children(said.and_then(|s| meter(format!("{id}-meter"), &s["meter"])))
            .children(page.map(|page| self.page_inside(&page, &ink, cx)))
            .into_any_element()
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

    fn ask_strips(&mut self, cx: &mut Context<Self>) {
        if self.pages.stripping {
            return;
        }
        let strips = self.strips_due();
        if strips.is_empty() {
            return;
        }
        self.pages.stripping = true;
        cx.spawn(async move |this, cx| {
            for (page, session) in strips {
                let (name, argv) = (page.plugin.clone(), page.chat.clone());
                let of = session.clone();
                let said = cx
                    .background_spawn(async move {
                        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
                        let said = plugins::ask(&name, &home(), Some(&of), &words).ok()?;
                        let said: Value = serde_json::from_str(&said).ok()?;
                        (said["version"] == 1).then(|| said["strip"].clone())
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let said = said.unwrap_or(Value::Null);
                    let key = (page.id, session);
                    if this.pages.strips.get(&key) != Some(&said) {
                        this.pages.strips.insert(key, said);
                        cx.notify();
                    }
                });
            }
            let _ = this.update(cx, |this, _| this.pages.stripping = false);
        })
        .detach();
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
                && plugins::owned(crate::plugins::Owner::Notify)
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

    pub fn page_do(
        &mut self,
        id: String,
        argv: Vec<String>,
        sure: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.known_pages().into_iter().find(|p| p.id == id) else {
            return;
        };
        let key = argv.join(" ");
        if !sure && self.pages.sure.as_ref() != Some(&key) {
            self.pages.sure = Some(key);
            return cx.notify();
        }
        self.pages.sure = None;
        if !self.pages.busy.insert(key.clone()) {
            return;
        }
        let made = match argv.as_slice() {
            [new, name] if page.id == projects::PAGE && new == "new" => Some(name.clone()),
            _ => None,
        };
        let from = page.clone();
        let chats = self.chats_for(&page);
        let work = cx.background_spawn(async move {
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            let done = match from.plugin.is_empty() {
                true => projects::answer(&words, &chats).map(drop),
                false => from.ask(&argv).map(drop),
            };
            (done, read(&from, &chats))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (done, said) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pages.busy.remove(&key);
                match done {
                    Err(e) => complain(e, window, cx),
                    Ok(_) => {
                        let edit = this.pages.edit.as_ref();
                        if edit.is_some_and(|e| key.starts_with(&e.argv.join(" "))) {
                            this.pages.edit = None;
                        }
                        if let Some(name) = made.filter(|_| this.page_open(projects::PAGE)) {
                            let show = vec!["show".into(), name];
                            this.page_sub(projects::PAGE.into(), show, window, cx);
                        }
                    }
                }
                this.pages.touch_all();
                this.pages.asked.retain(|id, _| *id == page.id);
                this.page_said(page, said, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn page_edit(
        &mut self,
        page: String,
        argv: Vec<String>,
        text: String,
        hint: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pages.sure = None;
        self.set_aside(cx);
        let names = page == projects::PAGE && argv == ["new"];
        let fresh = names || argv.first().is_some_and(|w| w.starts_with('/'));
        let typed = self.pages.typed.remove(&(page.clone(), argv.clone()));
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(if names { 1 } else { 2 }, 12)
                .submit_on_enter(fresh);
            input.set_placeholder(hint, window, cx);
            input.set_value(typed.unwrap_or_else(|| text.clone()), window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let _typed = cx.subscribe_in(
            &input,
            window,
            move |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { shift: false, .. } if fresh => {
                    this.page_keep(true, window, cx)
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        self.pages.edit = Some(Edit {
            page,
            argv,
            input,
            was: text,
            _typed,
        });
        cx.notify();
    }

    fn seed_fields(
        &mut self,
        page: &str,
        said: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sections = said["sections"].as_array().into_iter().flatten();
        let lists = sections.map(|s| &s["actions"]).chain([&said["actions"]]);
        let mut gone: BTreeSet<_> = self.pages.fields.keys().cloned().collect();
        gone.retain(|(of, _)| of == page);
        for action in lists.filter_map(Value::as_array).flatten() {
            let Some(text) = action["edit"].as_str().filter(|_| action["open"] == true) else {
                continue;
            };
            let key = (page.to_string(), actions::texts(&action["argv"]));
            gone.remove(&key);
            if let Some(field) = self.pages.fields.get_mut(&key) {
                let was = std::mem::replace(&mut field.was, text.into());
                if was != text && field.input.read(cx).value() == was {
                    field.input.update(cx, |input, cx| {
                        input.set_value(text.to_string(), window, cx)
                    });
                }
                continue;
            }
            let hint = action["hint"].as_str().unwrap_or_default().to_string();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(text.to_string())
            });
            let of = key.clone();
            let _typed = cx.subscribe_in(
                &input,
                window,
                move |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.send_field(&of, window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
            let was = text.to_string();
            self.pages.fields.insert(key, Field { input, was, _typed });
        }
        self.pages.fields.retain(|key, _| !gone.contains(key));
    }

    fn send_field(
        &mut self,
        key: &(String, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.pages.fields.get(key) else {
            return;
        };
        let text = field.input.read(cx).value().trim().to_string();
        if text.is_empty() && field.was.is_empty() {
            return;
        }
        let (page, mut argv) = key.clone();
        argv.push(text);
        self.page_do(page, argv, true, window, cx);
    }

    fn page_fields(
        &self,
        page: &str,
        actions: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mut out = Vec::new();
        for action in actions.as_array().into_iter().flatten() {
            let key = (page.to_string(), actions::texts(&action["argv"]));
            let Some(field) = self.pages.fields.get(&key) else {
                continue;
            };
            let label = action["label"].as_str().unwrap_or_default().to_string();
            let icon = action["icon"].as_str().and_then(GIcon::named);
            let typed = !field.input.read(cx).value().is_empty();
            let input = field.input.clone();
            let id = SharedString::from(format!("{page}-{}-clear", key.1.join(" ")));
            out.push(
                h_flex()
                    .h(ink.row(40.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .children(icon.map(|i| Icon::new(i).size(px(16.)).text_color(ink.mute)))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&field.input)
                                .appearance(false)
                                .text_size(ink.size(14.))
                                .aria_label(label),
                        ),
                    )
                    .when(typed, |s| {
                        s.child(
                            Button::new(id)
                                .ghost()
                                .size(px(28.))
                                .p_0()
                                .child(Icon::new(GIcon::Close).size(px(14.)).text_color(ink.mute))
                                .tooltip("Clear")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    input.update(cx, |input, cx| {
                                        input.set_value("", window, cx);
                                        input.focus(window, cx);
                                    });
                                    this.send_field(&key, window, cx);
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        out
    }

    fn set_aside(&mut self, cx: &App) {
        let Some(edit) = self.pages.edit.take() else {
            return;
        };
        let text = edit.input.read(cx).value().to_string();
        if text != edit.was && !text.trim().is_empty() {
            self.pages.typed.insert((edit.page, edit.argv), text);
        }
    }

    pub fn page_keep(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !keep {
            self.pages.edit = None;
            return cx.notify();
        }
        let Some(edit) = &self.pages.edit else { return };
        let text = edit.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (page, mut argv) = (edit.page.clone(), edit.argv.clone());
        if let Some(command) = argv.first().filter(|w| w.starts_with('/')) {
            let line = format!("{command} {text}");
            self.pages.edit = None;
            self.at = 0;
            self.act(Act::New, window, cx);
            return self.page_run(0, &line, window, cx);
        }
        argv.push(text);
        self.page_do(page, argv, true, window, cx);
    }

    pub fn page_again(&mut self, id: String, cx: &mut Context<Self>) {
        self.pages.said.remove(&id);
        self.pages.asked.remove(&id);
        cx.notify();
    }

    fn page_loading(&self, page: &Page, ink: &Ink) -> Div {
        h_flex()
            .py(ink.gap(10.))
            .gap(px(8.))
            .text_color(ink.mute)
            .child(spinner(ink.mute))
            .child(format!("Loading {}", page.title))
    }

    fn page_failed(&self, page: &Page, why: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let plugin = &page.plugin;
        let why = if plugin.is_empty() {
            why.to_string()
        } else if why.ends_with("did not answer") {
            format!("The {plugin} plugin did not answer.")
        } else if why.ends_with("needs a newer Gray") {
            "It needs a newer version of Gray.".into()
        } else {
            format!("The {plugin} plugin reported an error.")
        };
        let act = Act::PageAgain(page.id.clone());
        v_flex()
            .py(ink.gap(10.))
            .gap(ink.gap(8.))
            .items_start()
            .child(format!("{} could not be loaded.", page.title))
            .child(div().text_color(ink.mute).child(why))
            .child(
                Button::new(SharedString::from(format!("again-{}", page.id)))
                    .small()
                    .label("Try again")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            )
    }

    pub fn page_fold(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.pages.unfolded.remove(&id) {
            self.pages.unfolded.insert(id);
        }
        cx.notify();
    }

    fn page_editor(
        &self,
        page: &str,
        at: &str,
        actions: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let edit = self.pages.edit.as_ref().filter(|e| e.page == page)?;
        let mut actions = actions.as_array()?.iter();
        let action = actions.find(|a| {
            a["edit"].is_string() && actions::texts(&a["argv"]) == edit.argv
                || a["command"].is_string() && actions::texts(&a["command"]) == edit.argv
        })?;
        let label = action["label"].as_str().unwrap_or_default().to_string();
        let save = action["save"].as_str().unwrap_or("Save").to_string();
        let start = edit.argv.join(" ");
        let busy = self.pages.busy.iter().any(|key| key.starts_with(&start));
        let empty = edit.input.read(cx).value().trim().is_empty();
        let press = |name: String, keep: bool, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("{at}-{name}")))
                .small()
                .label(name)
                .disabled(busy || keep && empty)
                .on_click(cx.listener(move |this, _, window, cx| this.page_keep(keep, window, cx)))
        };
        Some(
            v_flex()
                .w_full()
                .gap(ink.gap(8.))
                .child(
                    div().rounded(ink.round).bg(ink.frame).child(
                        Textarea::new(&edit.input)
                            .appearance(false)
                            .aria_label(label),
                    ),
                )
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(press(save, true, cx).primary())
                        .child(press("Cancel".into(), false, cx).ghost()),
                ),
        )
    }

    fn page_button(
        &self,
        page: &str,
        at: &str,
        action: &Value,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let label = action["label"].as_str()?;
        let argv = actions::texts(&action["argv"]);
        let key = argv.join(" ");
        let field = |argv: &[String]| {
            let key = (page.to_string(), argv.to_vec());
            self.pages.fields.contains_key(&key)
        };
        let clears = argv
            .split_last()
            .is_some_and(|(l, a)| l.is_empty() && field(a));
        if clears || action["open"] == true && field(&argv) {
            return None;
        }
        let asks = action["confirm"].as_str();
        let asking = asks.filter(|_| self.pages.sure.as_ref() == Some(&key));
        let hint = action["hint"].as_str().unwrap_or_default().to_string();
        let run = &action["run"];
        let act = if let Some(command) = action["command"].as_str() {
            Act::PageEdit(page.into(), vec![command.into()], String::new(), hint)
        } else if let Some(text) = action["edit"].as_str() {
            Act::PageEdit(page.into(), argv, text.into(), hint)
        } else if let (Some(chat), Some(line)) = (run["chat"].as_str(), run["line"].as_str()) {
            Act::PageRun(chat.into(), line.into())
        } else if let Some(line) = action["terminal"].as_str() {
            if line.contains(char::is_control) {
                return None;
            }
            Act::PageTerminal(line.into())
        } else if let Some(folder) = action["folder"].as_str() {
            Act::Folder(folder.into())
        } else if let Some(pick) = action["pick"].as_str() {
            Act::PagePick(page.into(), argv, pick == "folder")
        } else if let Some(n) = action["message"].as_u64() {
            Act::PageJump(n as usize)
        } else if !action["page"].is_null() {
            Act::PageSub(page.into(), actions::texts(&action["page"]))
        } else {
            match (action["draft"].as_str(), action["session"].as_str()) {
                (Some(draft), _) => Act::Draft(draft.into()),
                (None, Some(session)) => Act::Open(session.into()),
                _ if argv.is_empty() => return None,
                _ => Act::PageDo(page.into(), argv, asks.is_none()),
            }
        };
        if let Act::PageEdit(_, argv, ..) = &act
            && let Some(edit) = &self.pages.edit
            && edit.page == page
            && edit.argv == *argv
        {
            return None;
        }
        let off = action["disabled"] == true || self.pages.busy.contains(&key) && !key.is_empty();
        let button = Button::new(SharedString::from(format!("{at}-{label}")))
            .small()
            .disabled(off)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)));
        let button = match action["icon"].as_str().and_then(GIcon::named) {
            Some(icon) => button
                .child(Icon::new(icon).size(px(14.)))
                .tooltip(label.to_string()),
            None => button.label(asking.unwrap_or(label).to_string()),
        };
        Some(match action["primary"] == true {
            true => button.primary(),
            false => button.ghost(),
        })
    }

    fn page_buttons(
        &self,
        page: &str,
        at: &str,
        actions: &Value,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut out = h_flex().flex_wrap().gap(px(2.));
        let mut ends = None;
        for action in actions.as_array()? {
            let Some(button) = self.page_button(page, at, action, cx) else {
                continue;
            };
            let ghost = action["primary"] != true;
            ends = Some((ends.map_or(ghost, |(first, _)| first), ghost));
            out = out.child(button);
        }
        let (first, last) = ends?;
        Some(
            out.when(first, |s| s.ml(px(-8.)))
                .when(last, |s| s.mr(px(-8.))),
        )
    }

    fn page_row(
        &self,
        page: &str,
        at: String,
        said: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = |key: &str| said[key].as_str().unwrap_or_default().to_string();
        let (title, mut detail, body) = (text("title"), text("detail"), text("text"));
        let chat = text("chat");
        if let Some(found) = self.sessions.iter().find(|s| s.id == chat) {
            detail = format!("{detail}, in \u{201c}{}\u{201d}", found.title);
        }
        let checked = said["checked"].as_bool();
        let tick = checked.map(|checked| {
            let argv = actions::texts(&said["toggle"]);
            let fixed = argv.is_empty();
            let act = Act::PageDo(page.into(), argv, true);
            let empty = div()
                .absolute()
                .top_0()
                .left_0()
                .size_4()
                .border_1()
                .rounded(px(4.))
                .border_color(ink.mute);
            let tick =
                Checkbox::new(SharedString::from(format!("{at}-tick")))
                    .checked(checked)
                    .disabled(fixed)
                    .accessibility_label(title.clone())
                    .on_change(cx.listener(move |this, _: &bool, window, cx| {
                        this.act(act.clone(), window, cx)
                    }));
            div()
                .relative()
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(tick)
                .when(!checked, |s| s.child(empty))
        });
        let brand = said["logo"].as_str().filter(|name| brands::drawn(name));
        let icon = said["icon"].as_str().and_then(GIcon::named);
        let sign = match (brand, icon) {
            (Some(name), _) => Some(brands::logo(Some(name), 26.4, ink)),
            (None, Some(icon)) => Some(brands::mark(icon.path(), 28.8, ink).into_any_element()),
            (None, None) => None,
        };
        let tile = sign.map(|sign| {
            h_flex()
                .flex_none()
                .size(px(38.4))
                .justify_center()
                .rounded(px(8.))
                .bg(ink.text.opacity(0.06))
                .child(sign)
        });
        let open = actions::texts(&said["open"]);
        let jump = said["message"].as_u64().map(|n| Act::PageJump(n as usize));
        let opens = match open.is_empty() {
            true => jump,
            false => Some(Act::PageSub(page.into(), open)),
        };
        let ring = cx.theme().ring;
        let editor = self.page_editor(page, &at, &said["actions"], ink, cx);
        let detail = if editor.is_some() {
            String::new()
        } else {
            detail
        };
        let mut controls = h_flex()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.page_buttons(page, &at, &said["actions"], cx));
        if let Some(on) = said["on"].as_bool() {
            let act = Act::PageDo(page.into(), actions::texts(&said["toggle"]), true);
            controls = controls.child(
                div().pl(px(16.)).child(
                    Switch::new(SharedString::from(format!("{at}-on")))
                        .checked(on)
                        .accessibility_label(title.clone())
                        .on_change(cx.listener(move |this, _: &bool, window, cx| {
                            this.act(act.clone(), window, cx)
                        })),
                ),
            );
        }
        let more = editor.is_some() || !body.is_empty();
        v_flex()
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(
                h_flex()
                    .id(SharedString::from(format!("{at}-head")))
                    .mx(px(-8.))
                    .px(px(7.))
                    .py(ink.gap(11.))
                    .border_1()
                    .border_color(transparent_black())
                    .rounded(ink.round)
                    .gap(px(16.))
                    .items_center()
                    .when_some(opens, |s, act| {
                        s.tab_index(0)
                            .cursor_pointer()
                            .hover(|s| s.bg(ink.hover))
                            .focus_visible(|s| s.border_color(ring))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                    })
                    .children(tick)
                    .children(tile)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(ink.size(15.))
                                    .when(said["on"] == false || checked == Some(true), |s| {
                                        s.text_color(ink.mute)
                                    })
                                    .child(title),
                            )
                            .when(!detail.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(ink.size(13.))
                                        .text_color(tone(&said["tone"], ink))
                                        .child(detail),
                                )
                            })
                            .children(meter(format!("{at}-meter"), &said["meter"])),
                    )
                    .when(editor.is_none(), |s| s.child(controls)),
            )
            .when(more, |s| {
                s.child(
                    v_flex()
                        .pb(ink.gap(12.))
                        .gap(ink.gap(8.))
                        .children(editor)
                        .when(!body.is_empty(), |s| {
                            s.child(
                                div()
                                    .text_size(ink.size(14.))
                                    .line_height(ink.size(22.))
                                    .child(markdown(
                                        SharedString::from(format!("{at}-text")),
                                        &body,
                                        cx,
                                    )),
                            )
                        }),
                )
            })
    }

    fn page_sections(&self, id: &str, said: &Value, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex();
        let sections = said["sections"].as_array().into_iter().flatten();
        for (s, section) in sections.enumerate() {
            let rows = section["rows"].as_array().map_or(&[][..], Vec::as_slice);
            let empty = section["empty"].as_str().filter(|t| !t.is_empty());
            let body = section["text"].as_str().filter(|t| !t.is_empty());
            let adds = section["actions"].as_array().is_some_and(|a| !a.is_empty());
            if rows.is_empty() && empty.is_none() && body.is_none() && !adds {
                continue;
            }
            let title = section["title"].as_str().unwrap_or_default().to_string();
            let name = section["id"].as_str().map_or(s.to_string(), String::from);
            let place = format!("{id}-{name}");
            let folds = section["fold"] == true && !title.is_empty();
            let open = !folds || self.pages.unfolded.contains(&place);
            let editor = self.page_editor(id, &place, &section["actions"], ink, cx);
            let fields = self.page_fields(id, &section["actions"], ink, cx);
            let mut buttons = match editor {
                Some(_) => None,
                None => self.page_buttons(id, &place, &section["actions"], cx),
            };
            if folds {
                let (chevron, ring) = (
                    if open {
                        GIcon::ChevronDown
                    } else {
                        GIcon::ChevronRight
                    },
                    cx.theme().ring,
                );
                let act = Act::PageFold(place.clone());
                out = out.child(
                    h_flex()
                        .id(SharedString::from(format!("fold-{place}")))
                        .min_h(ink.row(44.))
                        .mx(px(-8.))
                        .px(px(7.))
                        .gap(px(8.))
                        .border_1()
                        .border_color(transparent_black())
                        .rounded(ink.round)
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(|s| s.bg(ink.hover))
                        .focus_visible(|s| s.border_color(ring))
                        .child(div().min_w_0().truncate().child(title))
                        .child(
                            div()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(rows.len().to_string()),
                        )
                        .child(Icon::new(chevron).size(px(15.)).text_color(ink.mute))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(act.clone(), window, cx)
                        })),
                );
            } else if !title.is_empty() {
                out = out.child(
                    h_flex()
                        .pt(ink.gap(32.))
                        .pb(ink.gap(4.))
                        .gap(px(16.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .min_h_6()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(title),
                        )
                        .children(buttons.take()),
                );
            } else if s > 0 {
                out = out.child(div().h(ink.gap(16.)));
            }
            if !open {
                continue;
            }
            out = out.children(fields);
            if let Some(empty) = empty.filter(|_| rows.is_empty()) {
                out = out.child(
                    div()
                        .pt(ink.gap(6.))
                        .text_size(ink.size(14.))
                        .text_color(ink.mute)
                        .child(empty.to_string()),
                );
            }
            if let Some(body) = body {
                out = out.child(
                    div()
                        .text_size(ink.size(14.))
                        .line_height(ink.size(22.))
                        .child(markdown(
                            SharedString::from(format!("{place}-body")),
                            body,
                            cx,
                        )),
                );
            }
            out = out.children(editor.map(|editor| editor.py(ink.gap(10.))));
            for (r, row) in rows.iter().enumerate() {
                let at = row["id"].as_str().map_or(r.to_string(), String::from);
                out = out.child(self.page_row(id, format!("{place}-{at}"), row, ink, cx));
            }
            out = out.children(buttons.map(|b| b.pt(ink.gap(8.))));
        }
        out
    }

    pub fn page_inside(&self, page: &Page, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let id = page.id.as_str();
        let said = match self.pages.said.get(id) {
            None => return self.page_loading(page, ink),
            Some(Err(e)) => return self.page_failed(page, e, ink, cx),
            Some(Ok(said)) => said,
        };
        let out = v_flex()
            .children(self.page_fields(id, &said["actions"], ink, cx))
            .child(self.page_sections(id, said, ink, cx));
        match self.page_editor(id, "page", &said["actions"], ink, cx) {
            Some(editor) => out.child(editor.py(ink.gap(10.))),
            None => out.children(self.page_buttons(id, "page", &said["actions"], cx)),
        }
    }

    fn page_quiet(&self, page: &Page, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let said = self.pages.said.get(&page.id)?;
        said.is_ok().then(|| self.page_inside(page, ink, cx))
    }

    pub fn page_settings(&self, tab: Tab, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let pages = tab.area().into_iter().flat_map(|area| self.parts(area));
        pages
            .filter_map(|page| {
                let body = self.page_quiet(&page, ink, cx)?;
                let plugin = self
                    .plugin_page
                    .plugins
                    .iter()
                    .find(|p| p.name == page.plugin);
                let title = plugin.map_or(page.title, |p| p.title.clone());
                Some(v_flex().child(section(title, ink)).child(body))
            })
            .collect()
    }

    pub fn page_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let page = self.pane_page();
        div()
            .id("plugin-pane")
            .flex_1()
            .min_h_0()
            .px(px(20.))
            .pb(px(20.))
            .overflow_y_scroll()
            .children(page.map(|p| self.page_inside(&p, &ink, cx)))
            .into_any_element()
    }

    pub fn page_beside(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let mut out = v_flex().flex_none().px(px(8.));
        for page in self.parts("sidebar") {
            let open = self.pages.unfolded.contains(&page.id);
            let chevron = match open {
                true => GIcon::ChevronDown,
                false => GIcon::ChevronRight,
            };
            let act = Act::PageFold(page.id.clone());
            let body = open.then(|| self.page_quiet(&page, &ink, cx)).flatten();
            let head = self.nav(page.title, page.icon, false, act, cx).child(
                Icon::new(chevron)
                    .ml_auto()
                    .size(px(12.))
                    .text_color(ink.mute),
            );
            out = out.child(head).children(body.map(|body| {
                div()
                    .id(SharedString::from(format!("beside-{}", page.id)))
                    .max_h(px(240.))
                    .px(px(10.))
                    .pb(ink.gap(8.))
                    .overflow_y_scroll()
                    .child(body)
            }));
        }
        out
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
