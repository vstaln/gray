use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::{Act, Gray, Tab, complain, home};
use crate::icons::GIcon;
use crate::prefs::{gray_home, read_object};
use crate::theme::{Ink, ink, px};
use crate::view::{markdown, spinner};
use crate::{actions, plugins};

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
}

struct Edit {
    page: String,
    argv: Vec<String>,
    input: Entity<TextareaState>,
}

#[derive(Default)]
pub struct Pages {
    pub open: Option<String>,
    said: BTreeMap<String, Result<Value, String>>,
    asked: BTreeMap<String, Instant>,
    busy: BTreeSet<String>,
    sure: Option<String>,
    edit: Option<Edit>,
    unfolded: BTreeSet<String>,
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

pub fn reload() {
    let dir = gray_home().join("plugins");
    let object =
        |name: &str| -> Map<String, Value> { read_object(&dir.join(name)).unwrap_or_default() };
    let lock = object("lock.json");
    let plugins = lock.get("plugins").and_then(Value::as_object);
    let mut found = Vec::new();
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
            });
        }
    }
    if let Ok(mut all) = ALL.write() {
        *all = found;
    }
}

fn read(page: &Page) -> Result<Value, String> {
    let words: Vec<&str> = page.argv.iter().map(String::as_str).collect();
    let said = plugins::ask(&page.plugin, &home(), None, &words)?;
    let said: Value =
        serde_json::from_str(&said).map_err(|_| format!("{} sent no page", page.title))?;
    match said["version"] == 1 {
        true => Ok(said),
        false => Err(format!("{} needs a newer Gray", page.title)),
    }
}

fn tone(said: &Value, ink: &Ink) -> Hsla {
    match said.as_str() {
        Some("warn") => ink.warn,
        _ => ink.mute,
    }
}

impl Gray {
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
            false => self.page_open(&page.id),
        }
    }

    pub fn page_badge(&self, id: &str) -> Option<u64> {
        let said = self.pages.said.get(id)?.as_ref().ok()?;
        said["badge"].as_u64().filter(|n| *n > 0)
    }

    pub fn show_page(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.asked.remove(&id);
        self.pages.sure = None;
        self.pages.edit = None;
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
                let due = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                    let now = Instant::now();
                    let all = every().into_iter();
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
                    due
                };
                let Ok(due) = this.update_in(cx, due) else {
                    return;
                };
                for page in due {
                    let from = page.clone();
                    let said = cx.background_spawn(async move { read(&from) }).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.page_said(page, said, window, cx);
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
        self.pages.said.insert(page.id, said);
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
        let Some(page) = every().into_iter().find(|p| p.id == id) else {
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
        let from = page.clone();
        let work = cx.background_spawn(async move {
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            let done = plugins::ask(&from.plugin, &home(), None, &words);
            (done, read(&from))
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
                    }
                }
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pages.sure = None;
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx).auto_grow(2, 12);
            input.set_value(text, window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.pages.edit = Some(Edit { page, argv, input });
        cx.notify();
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
        let why = if why.ends_with("did not answer") {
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
        let label = actions
            .find(|a| a["edit"].is_string() && actions::texts(&a["argv"]) == edit.argv)?["label"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let start = edit.argv.join(" ");
        let busy = self.pages.busy.iter().any(|key| key.starts_with(&start));
        let press = |name: &'static str, keep: bool, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("{at}-{name}")))
                .small()
                .label(name)
                .disabled(busy)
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
                        .child(press("Save", true, cx).primary())
                        .child(press("Cancel", false, cx).ghost()),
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
        if let Some(text) = action["edit"].as_str() {
            let act = Act::PageEdit(page.into(), argv, text.into());
            return Some(
                Button::new(SharedString::from(format!("{at}-{label}")))
                    .small()
                    .ghost()
                    .label(label.to_string())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            );
        }
        let act = match (action["draft"].as_str(), action["session"].as_str()) {
            (Some(draft), _) => Act::Draft(draft.into()),
            (None, Some(session)) => Act::Open(session.into()),
            _ if argv.is_empty() => return None,
            _ => Act::PageDo(page.into(), argv, asks.is_none()),
        };
        let button = Button::new(SharedString::from(format!("{at}-{label}")))
            .small()
            .label(asking.unwrap_or(label).to_string())
            .disabled(self.pages.busy.contains(&key) && !key.is_empty())
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)));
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
        let (title, detail, body) = (text("title"), text("detail"), text("text"));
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
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(ink.size(15.))
                                    .when(said["on"] == false, |s| s.text_color(ink.mute))
                                    .child(title),
                            )
                            .when(!detail.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(ink.size(13.))
                                        .text_color(tone(&said["tone"], ink))
                                        .child(detail),
                                )
                            }),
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
            if rows.is_empty() && empty.is_none() {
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
            for (r, row) in rows.iter().enumerate() {
                let at = row["id"].as_str().map_or(r.to_string(), String::from);
                out = out.child(self.page_row(id, format!("{place}-{at}"), row, ink, cx));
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
        let page = find(id);
        let mut column = v_flex().w_full().max_w(px(760.)).pb(ink.gap(48.));
        let title = page.as_ref().map_or("This page is gone", |p| &p.title);
        let mut head = h_flex().gap(px(8.)).items_center().child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(ink.size(24.))
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_string()),
        );
        let said = self.pages.said.get(id);
        let known = said.and_then(|s| s.as_ref().ok());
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
                    column = column.child(quiet(about.into(), tone(&said["tone"], &ink)));
                }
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
