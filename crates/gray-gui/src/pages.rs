use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::{Act, Gray, complain, home};
use crate::icons::GIcon;
use crate::prefs::{gray_home, read_object};
use crate::theme::{Ink, ink, px};
use crate::view::markdown;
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
    argv: Vec<String>,
}

#[derive(Default)]
pub struct Pages {
    pub open: Option<String>,
    said: BTreeMap<String, Result<Value, String>>,
    asked: BTreeMap<String, Instant>,
    busy: BTreeSet<String>,
    sure: Option<String>,
}

pub fn all() -> Vec<Page> {
    ALL.read().map(|all| all.clone()).unwrap_or_default()
}

pub fn find(id: &str) -> Option<Page> {
    ALL.read().ok()?.iter().find(|p| p.id == id).cloned()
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

    pub fn page_badge(&self, id: &str) -> Option<u64> {
        let said = self.pages.said.get(id)?.as_ref().ok()?;
        said["badge"].as_u64().filter(|n| *n > 0)
    }

    pub fn show_page(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.asked.remove(&id);
        self.pages.sure = None;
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
                    let all = all().into_iter();
                    let due: Vec<Page> = all
                        .filter(|page| {
                            let wait = if this.page_open(&page.id) { OPEN } else { AWAY };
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
        let looking = self.page_open(&page.id) && window.is_window_active();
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
        let Some(page) = find(&id) else { return };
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
                if let Err(e) = done {
                    complain(e, window, cx);
                }
                this.page_said(page, said, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
                    .child(controls),
            )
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
            None if page.is_some() => column = column.child(quiet("Loading…".into(), ink.mute)),
            None => {}
            Some(Err(e)) => column = column.child(quiet(e.clone(), ink.warn)),
            Some(Ok(said)) => {
                if let Some(about) = said["about"].as_str() {
                    column = column.child(quiet(about.into(), tone(&said["tone"], &ink)));
                }
                let sections = said["sections"].as_array().into_iter().flatten();
                for (s, section) in sections.enumerate() {
                    let rows = section["rows"].as_array().map_or(&[][..], Vec::as_slice);
                    let empty = section["empty"].as_str();
                    if rows.is_empty() && empty.is_none() {
                        continue;
                    }
                    column = column.child(
                        div()
                            .pt(ink.gap(32.))
                            .pb(ink.gap(4.))
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(section["title"].as_str().unwrap_or_default().to_string()),
                    );
                    if rows.is_empty() {
                        column = column.child(quiet(empty.unwrap_or_default().into(), ink.mute));
                    }
                    for (r, row) in rows.iter().enumerate() {
                        let at = row["id"].as_str().map_or(r.to_string(), String::from);
                        let at = format!("{id}-{s}-{at}");
                        column = column.child(self.page_row(id, at, row, &ink, cx));
                    }
                }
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
