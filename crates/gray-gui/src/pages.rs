use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::{Act, Gray, Tab, complain, home};
use crate::icons::GIcon;
use crate::prefs::{gray_home, read_object};
use crate::projects::Chat;
use crate::theme::{Ink, ink, px};
use crate::view::{markdown, spinner};
use crate::{actions, plugins, projects};

const OPEN: Duration = Duration::from_secs(3);
const AWAY: Duration = Duration::from_secs(60);

static ALL: RwLock<Vec<Page>> = RwLock::new(Vec::new());

#[derive(Clone, PartialEq)]
pub struct Page {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub about: String,
    pub icon: GIcon,
    pub inside: bool,
    argv: Vec<String>,
    command: String,
    chat: Vec<String>,
    general: bool,
    key: String,
}

struct Edit {
    page: String,
    argv: Vec<String>,
    input: Entity<TextareaState>,
    was: String,
    _typed: Subscription,
}

#[derive(Default)]
pub struct Pages {
    pub open: Option<String>,
    said: BTreeMap<String, Result<Value, String>>,
    asked: BTreeMap<String, Instant>,
    busy: BTreeSet<String>,
    sure: Option<String>,
    edit: Option<Edit>,
    typed: BTreeMap<(String, Vec<String>), String>,
    pub unfolded: BTreeSet<String>,
    sub: Option<Page>,
    strips: BTreeMap<(String, String), Value>,
    stale: BTreeSet<(String, String)>,
    pending: Option<(String, String)>,
    want: Option<String>,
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
    every().into_iter().filter(|p| !p.inside).collect()
}

pub fn of(plugin: &str) -> Vec<Page> {
    every().into_iter().filter(|p| p.plugin == plugin).collect()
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
        inside: false,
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
                inside: page["place"] == "settings",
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
    let words: Vec<&str> = page.argv.iter().map(String::as_str).collect();
    if page.plugin.is_empty() {
        return projects::answer(&words, chats);
    }
    let said = plugins::ask(&page.plugin, &home(), None, &words)?;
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
        match page.inside {
            true => {
                self.settings == Some(Tab::Plugins)
                    && !self.shelf
                    && self.optioned.contains(&page.plugin)
            }
            false => match &self.pages.sub {
                Some(sub) if sub.id == page.id => sub
                    .id
                    .split('#')
                    .next()
                    .is_some_and(|of| self.page_open(of)),
                Some(sub) if sub.id.split('#').next() == Some(page.id.as_str()) => false,
                _ => self.page_open(&page.id),
            },
        }
    }

    fn known_pages(&self) -> Vec<Page> {
        let mut pages = every();
        pages.extend(self.pages.sub.clone());
        pages
    }

    pub fn page_sub(
        &mut self,
        id: String,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = every().into_iter().find(|p| p.id == id) else {
            return;
        };
        self.show_page(id.clone(), window, cx);
        let sub = Page {
            id: format!("{id}#{}", argv.join(" ")),
            argv,
            inside: false,
            command: String::new(),
            chat: Vec::new(),
            ..page
        };
        self.pages.asked.remove(&sub.id);
        self.pages.sub = Some(sub);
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
        self.pages.want = None;
        self.pages.open = Some(id);
        self.home = true;
        self.boxed = false;
        self.settings = None;
        self.home_focus.focus(window, cx);
        cx.notify();
    }

    pub fn watch_pages(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let due = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    let now = Instant::now();
                    this.run_pending(window, cx);
                    let all = this.known_pages().into_iter();
                    let due: Vec<Page> = all
                        .filter(|page| {
                            let shown = this.page_shown(page);
                            if page.inside && !shown {
                                return false;
                            }
                            let wait = if shown { OPEN } else { AWAY };
                            let asked = this.pages.asked.get(&page.id);
                            asked.is_none_or(|at| now.duration_since(*at) >= wait)
                        })
                        .collect();
                    for page in &due {
                        this.pages.asked.insert(page.id.clone(), now);
                    }
                    (due, this.strips_due())
                };
                let Ok((due, strips)) = this.update_in(cx, due) else {
                    return;
                };
                for page in due {
                    let from = page.clone();
                    let Ok(chats) = this.read_with(cx, |this, _| this.chats_for(&from)) else {
                        return;
                    };
                    let said = cx
                        .background_spawn(async move { read(&from, &chats) })
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.page_said(page, said, window, cx);
                    });
                }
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
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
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
            if more && !window.is_window_active() && self.prefs.notify() && !notice.is_empty() {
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
                let plugin = page.plugin.clone();
                cx.background_spawn(async move {
                    let words: Vec<&str> = seen.iter().map(String::as_str).collect();
                    let _ = plugins::ask(&plugin, &home(), None, &words);
                })
                .detach();
            }
        }
        if same {
            return;
        }
        if moved {
            self.pages.touch_all();
        }
        let id = page.id.clone();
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
                false => plugins::ask(&from.plugin, &home(), None, &words).map(drop),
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
        } else if let Some(folder) = action["folder"].as_str() {
            Act::Folder(folder.into())
        } else if let Some(pick) = action["pick"].as_str() {
            Act::PagePick(page.into(), argv, pick == "folder")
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
                .child(tick)
                .when(!checked, |s| s.child(empty))
        });
        let open = actions::texts(&said["open"]);
        let opens = (!open.is_empty()).then(|| Act::PageSub(page.into(), open));
        let ring = cx.theme().ring;
        let editor = self.page_editor(page, &at, &said["actions"], ink, cx);
        let detail = if editor.is_some() {
            String::new()
        } else {
            detail
        };
        let mut controls = h_flex().flex_none().gap(px(2.));
        for action in said["actions"].as_array().into_iter().flatten() {
            controls = controls.children(self.page_button(page, &at, action, cx));
        }
        if let Some(on) = said["on"].as_bool() {
            let act = Act::PageDo(page.into(), actions::texts(&said["toggle"]), true);
            controls = controls.child(
                div().pl(px(8.)).child(
                    Switch::new(SharedString::from(format!("{at}-on")))
                        .checked(on)
                        .accessibility_label(title.clone())
                        .on_change(cx.listener(move |this, _: &bool, window, cx| {
                            this.act(act.clone(), window, cx)
                        })),
                ),
            );
        }
        v_flex()
            .py(ink.gap(12.))
            .gap(ink.gap(8.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(
                h_flex()
                    .gap(px(16.))
                    .items_center()
                    .children(tick)
                    .child(
                        v_flex()
                            .id(SharedString::from(format!("{at}-head")))
                            .when_some(opens, |s, act| {
                                s.border_1()
                                    .border_color(transparent_black())
                                    .tab_index(0)
                                    .cursor_pointer()
                                    .focus_visible(|s| s.border_color(ring))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.act(act.clone(), window, cx)
                                    }))
                            })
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
                        .gap(px(8.))
                        .border_1()
                        .border_color(transparent_black())
                        .tab_index(0)
                        .cursor_pointer()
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
                    div()
                        .pt(ink.gap(32.))
                        .pb(ink.gap(4.))
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(title),
                );
            }
            if !open {
                continue;
            }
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
            for (r, row) in rows.iter().enumerate() {
                let at = row["id"].as_str().map_or(r.to_string(), String::from);
                out = out.child(self.page_row(id, format!("{place}-{at}"), row, ink, cx));
            }
            if adds {
                match self.page_editor(id, &place, &section["actions"], ink, cx) {
                    Some(editor) => out = out.child(editor.py(ink.gap(10.))),
                    None => {
                        let mut row = h_flex().pt(ink.gap(6.)).ml(px(-8.)).gap(px(2.));
                        for action in section["actions"].as_array().into_iter().flatten() {
                            row = row.children(self.page_button(id, &place, action, cx));
                        }
                        out = out.child(row);
                    }
                }
            }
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
        let mut out = v_flex().child(self.page_sections(id, said, ink, cx));
        match self.page_editor(id, "page", &said["actions"], ink, cx) {
            Some(editor) => out = out.child(editor.py(ink.gap(10.))),
            None => {
                let mut row = h_flex().ml(px(-8.)).gap(px(2.));
                for action in said["actions"].as_array().into_iter().flatten() {
                    row = row.children(self.page_button(id, "page", action, cx));
                }
                out = out.child(row);
            }
        }
        out
    }

    pub fn page_view(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let sub = self
            .pages
            .sub
            .clone()
            .filter(|s| s.id.split('#').next() == Some(id));
        let back = sub.as_ref().map(|_| Act::Page(id.to_string()));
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
        if let Some(act) = back {
            column = column.child(
                h_flex().ml(px(-8.)).child(
                    Button::new("page-back")
                        .small()
                        .ghost()
                        .icon(GIcon::ChevronLeft)
                        .label(page.as_ref().map_or_else(String::new, |p| p.title.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(act.clone(), window, cx)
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
        for action in known
            .and_then(|s| s["actions"].as_array())
            .into_iter()
            .flatten()
        {
            head = head.children(self.page_button(id, "page", action, cx));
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
                column = column
                    .children(self.page_editor(id, "page", &said["actions"], &ink, cx))
                    .child(self.page_sections(id, said, &ink, cx));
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
