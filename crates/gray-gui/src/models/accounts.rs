use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use crate::app::{Act, Choice, Conv, Gray, Kinds, Tab, plainly, reading_dir};
use crate::art::brands;
use crate::art::dither::{self, Moves, Paint};
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::config::settings::{headed, nothing, row, section};
use crate::look::theme::{Ink, ink, px};
use crate::models::connect::OFFERS;
use crate::system::engine::query;
use crate::system::remote;
use crate::view::{choice, spinner};

const OUTDATED: &str = "Update Gray to manage accounts here.";
const STALE: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Accounts {
    of: Option<String>,
    list: Vec<Value>,
    asked: usize,
    at: Option<Instant>,
    pub loading: bool,
    changing: Option<String>,
    leaving: Option<(String, String)>,
    trouble: Option<String>,
}

impl Accounts {
    pub fn signed_in(&self, name: &str) -> bool {
        self.list.iter().any(|p| {
            crate::extend::plugins::covers(owner(p), name)
                && rows(&p["accounts"]).any(|a| a["signed_out"] != true)
        })
    }

    pub fn none(&self) -> bool {
        self.list
            .iter()
            .all(|p| rows(&p["accounts"]).next().is_none())
    }
}

#[derive(Clone, PartialEq)]
pub enum Account {
    Use(String, String),
    Chat(String, Option<String>),
    Auto(String),
    Order(String, &'static str),
    Leave(String, String),
    Remove(String, String),
    Stay,
    Add(String),
    Provider,
    Hide(String),
    Reveal,
    Emails(bool),
    Again(String, String),
}

fn account_name(typed: &str, taken: &[String]) -> Result<String, String> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join("-");
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if name.is_empty() {
        return Err("Type a name for this account.".into());
    }
    if name.len() > 40
        || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name.chars().all(plain)
    {
        return Err(
            "Use up to 40 letters, numbers, - or _, starting with a letter or number.".into(),
        );
    }
    if name == "default" || taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        return Err(format!("There is already an account called {name}."));
    }
    Ok(name)
}

pub fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn named(provider: &Value) -> String {
    let name = text_of(provider, "name");
    let name = name.split(" (").next().unwrap_or_default();
    name.strip_suffix(" subscription").unwrap_or(name).into()
}

pub fn until(at: &Value) -> Option<String> {
    let left = at.as_i64()? - chrono::Utc::now().timestamp();
    let (days, hours, minutes) = (left / 86_400, left % 86_400 / 3_600, left % 3_600 / 60);
    match left {
        ..=0 => None,
        1..3_600 => Some(format!("{}m", minutes.max(1))),
        3_600..86_400 => Some(format!("{hours}h {minutes}m")),
        _ => Some(format!("{days}d {hours}h")),
    }
}

fn keep_plans(new: &mut Value, old: &Value) {
    for account in new["accounts"].as_array_mut().into_iter().flatten() {
        if account["plan"].is_null()
            && let Some(had) = rows(&old["accounts"]).find(|a| a["label"] == account["label"])
        {
            account["plan"] = had["plan"].clone();
        }
    }
}

fn standing(account: &Value, used: bool, ink: &Ink) -> Option<(String, Hsla)> {
    if account["signed_out"] == true {
        return Some(("Signed out".into(), ink.warn));
    }
    if account["cooling"] == true || !account["cooling_until"].is_null() {
        let said = match until(&account["cooling_until"]) {
            Some(left) => format!("Back in {left}"),
            None => "Out of quota".into(),
        };
        return Some((said, ink.warn));
    }
    used.then(|| ("In use".into(), ink.text))
}

fn left(window: &Value) -> f32 {
    let used = window["used_percent"].as_f64().unwrap_or(0.);
    (100. - used.clamp(0., 100.)) as f32
}

fn tightest(account: &Value) -> Option<&Value> {
    rows(&account["windows"]).min_by(|a, b| left(a).total_cmp(&left(b)))
}

fn free_limits(account: &Value, ink: &Ink) -> Vec<Div> {
    rows(&account["limits"])
        .filter(|limit| until(&limit["resets_at"]).is_some())
        .filter_map(|limit| {
            let back = crate::models::limits::clock(limit["resets_at"].as_u64()?)?;
            Some(
                h_flex()
                    .min_h(ink.row(24.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(format!("{}, back {back}", text_of(limit, "label"))),
            )
        })
        .collect()
}

fn key(provider: &Value, account: &Value) -> String {
    format!("{}/{}", text_of(provider, "id"), text_of(account, "label"))
}

fn serves(provider: &Value, id: &str) -> bool {
    let known = text_of(provider, "provider");
    let plugin = text_of(provider, "id");
    !id.is_empty()
        && (known == id
            || id
                .split_once(':')
                .is_some_and(|(from, kind)| from == plugin || kind == known))
}

fn owner(provider: &Value) -> &str {
    let of = provider["provider"].as_str().unwrap_or_default();
    of.split(':').next().unwrap_or_default()
}

fn joins(provider: &Value) -> Act {
    match provider["add"] == true {
        true => Act::Account(Account::Add(text_of(provider, "id"))),
        false => Act::Connect(text_of(provider, "provider")),
    }
}

fn serving(provider: &Value) -> Option<&Value> {
    rows(&provider["accounts"])
        .find(|a| a["serving"] == true)
        .or_else(|| rows(&provider["accounts"]).find(|a| a["pinned"] == true))
        .or_else(|| rows(&provider["accounts"]).next())
}

fn own<'a>(provider: &'a Value, conv: &Conv) -> Option<&'a Value> {
    if conv.account["provider"] != provider["id"] {
        return None;
    }
    rows(&provider["accounts"]).find(|a| a["label"] == conv.account["label"])
}

fn active<'a>(provider: &'a Value, conv: &Conv) -> Option<&'a Value> {
    own(provider, conv)
        .filter(|a| a["signed_out"] != true && !waits(a))
        .or_else(|| serving(provider))
}

fn chosen<'a>(account: &'a Value, limit: Option<&str>) -> Option<&'a Value> {
    limit
        .and_then(|id| rows(&account["windows"]).find(|w| w["id"] == id))
        .or_else(|| tightest(account))
}

const PARTS: [(&str, &str); 5] = [
    ("bar", "Usage bar"),
    ("amount", "Percentage"),
    ("account", "Account name"),
    ("limit", "Limit name"),
    ("resets", "Time until reset"),
];

pub struct Level {
    pub id: SharedString,
    pub title: String,
    pub share: f32,
    pub amount: String,
    pub low: bool,
    pub note: Option<String>,
}

#[derive(Default)]
pub struct Limited {
    pub name: Option<String>,
    pub switch: Option<(String, String)>,
    pub sooner: Option<String>,
}

fn waits(account: &Value) -> bool {
    account["cooling"] == true || until(&account["cooling_until"]).is_some()
}

impl Gray {
    pub fn limited(&self, side: usize, id: &str, back: u64) -> Limited {
        let same = self.conv_at(side).provider == id;
        let Some(provider) = self.metering(side).filter(|_| same) else {
            let known = self.providers().find(|p| p["id"] == id);
            return Limited {
                name: known.map(named).filter(|n| !n.is_empty()),
                ..Limited::default()
            };
        };
        let now = active(provider, self.conv_at(side)).map(|a| &a["label"]);
        let others = || rows(&provider["accounts"]).filter(|a| Some(&a["label"]) != now);
        let room = |a: &&Value| tightest(a).map_or(100., left);
        let spare = others()
            .filter(|a| a["signed_out"] != true && !waits(a) && room(a) > 0.)
            .max_by(|a, b| room(a).total_cmp(&room(b)));
        let sooner = others()
            .filter(|a| a["signed_out"] != true)
            .filter_map(|a| Some((a["cooling_until"].as_i64()?, a)))
            .filter(|(at, _)| *at < back as i64)
            .min_by_key(|(at, _)| *at)
            .and_then(|(_, a)| {
                let left = until(&a["cooling_until"])?;
                Some(format!("{} is back in {left}.", text_of(a, "label")))
            });
        Limited {
            name: Some(named(provider)).filter(|n| !n.is_empty()),
            switch: spare.map(|a| (text_of(provider, "id"), text_of(a, "label"))),
            sooner,
        }
    }

    fn count(&self, window: &Value) -> (f32, &'static str) {
        match self.prefs.counts_left() {
            true => (left(window), "left"),
            false => (100. - left(window), "used"),
        }
    }

    fn hides(&self, key: &str) -> bool {
        self.prefs.hidden_accounts().iter().any(|k| k == key)
    }

    fn bar(&self, id: SharedString, window: &Value, wide: Option<f32>, ink: &Ink, cx: &App) -> Div {
        self.gauge(id, self.count(window).0, left(window) <= 10., wide, ink, cx)
    }

    fn gauge(
        &self,
        id: SharedString,
        share: f32,
        low: bool,
        wide: Option<f32>,
        ink: &Ink,
        cx: &App,
    ) -> Div {
        let ends = match low {
            true => (ink.warn, ink.warn),
            false => (self.ends(ink, cx).0, self.ends(ink, cx).0),
        };
        let paint = Paint {
            ends,
            unlit: ink.mute.opacity(0.22),
            solid: !self.prefs.dithered(),
        };
        let moves = match ink.moves {
            true => Moves::Follow,
            false => Moves::Never,
        };
        div()
            .relative()
            .h(px(10.))
            .map(|s| match wide {
                Some(wide) => s.w(px(wide)).flex_none(),
                None => s.flex_1(),
            })
            .child(dither::gauge(id, share / 100., paint, moves))
    }

    fn meter(&self, of: &str, window: &Value, ink: &Ink, cx: &App) -> Div {
        let (share, word) = self.count(window);
        let level = Level {
            id: format!("{of}/{}", text_of(window, "id")).into(),
            title: text_of(window, "label"),
            share,
            amount: format!("{share:.0}% {word}"),
            low: left(window) <= 10.,
            note: until(&window["resets_at"]).map(|left| format!("resets in {left}")),
        };
        self.level(level, 172., ink, cx)
    }

    pub fn level(&self, level: Level, wide: f32, ink: &Ink, cx: &App) -> Div {
        let gauge = self.gauge(level.id, level.share, level.low, None, ink, cx);
        h_flex()
            .min_h(ink.row(24.))
            .gap(px(12.))
            .text_size(ink.size(13.))
            .text_color(ink.mute)
            .child(div().w(px(wide)).min_w(px(96.)).child(level.title))
            .child(gauge.min_w(px(80.)))
            .child(
                div()
                    .w(px(68.))
                    .flex_none()
                    .text_right()
                    .text_color(if level.low { ink.warn } else { ink.text })
                    .child(level.amount),
            )
            .child(
                div()
                    .w(px(112.))
                    .ml_auto()
                    .flex_none()
                    .text_right()
                    .children(level.note),
            )
    }

    fn metering(&self, side: usize) -> Option<&Value> {
        let conv = self.conv_at(side);
        let machine = remote::split(&reading_dir(&conv.cwd)).map(|(machine, _)| machine);
        if machine != self.accounts.of {
            return None;
        }
        let mut list = self.accounts.list.iter();
        list.find(|p| serves(p, &conv.provider))
    }

    pub fn metered(&self, side: usize) -> bool {
        self.metering(side)
            .and_then(|p| active(p, self.conv_at(side)))
            .and_then(tightest)
            .is_some()
    }

    pub fn show_limits(&mut self, side: usize, cx: &mut Context<Self>) {
        if !self.prefs.limits_shown() {
            return;
        }
        if self.metered(side) {
            self.detail = None;
            self.limits = Some(side);
            self.load_accounts(cx);
        } else {
            self.settings = Some(Tab::Accounts);
            self.load_accounts(cx);
        }
    }

    pub fn keep_accounts(&mut self, cx: &mut Context<Self>) {
        let dir = reading_dir(&self.conv().cwd);
        let of = remote::split(&dir).map(|(machine, _)| machine);
        let fresh = self.accounts.at.is_some_and(|at| at.elapsed() < STALE);
        if self.accounts.changing.is_some() || fresh && self.accounts.of == of {
            return;
        }
        self.load_accounts(cx);
    }

    pub fn limit_said(&self, side: usize) -> Option<String> {
        let show = |key: &str| self.prefs.flag(&["usage", key], true);
        let provider = self.metering(side).filter(|_| self.prefs.limits_shown())?;
        let account = active(provider, self.conv_at(side))?;
        let window = chosen(account, self.prefs.limit(&text_of(provider, "id")))?;
        let (share, word) = self.count(window);
        let many = rows(&provider["accounts"]).nth(1).is_some();
        let mut said = Vec::new();
        if many && show("account") {
            said.push(text_of(account, "label"));
        }
        if show("limit") {
            said.push(text_of(window, "label"));
        }
        if show("amount") {
            said.push(format!("{share:.0}% {word}"));
        }
        said.extend(until(&window["resets_at"]).filter(|_| show("resets")));
        (!said.is_empty()).then(|| said.join(", "))
    }

    pub fn limits_chip(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let show = |key: &str| self.prefs.flag(&["usage", key], true);
        if !self.prefs.limits_shown() {
            return None;
        }
        let provider = self.metering(side)?;
        let account = active(provider, self.conv_at(side))?;
        let id = text_of(provider, "id");
        let window = chosen(account, self.prefs.limit(&id))?;
        let (share, word) = self.count(window);
        let name = named(provider);
        let brand = brands::provider(&id, &name);
        let color = if left(window) <= 10. {
            on.warn
        } else {
            on.mute
        };
        let label = text_of(account, "label");
        let limit = text_of(window, "label");
        let resets = until(&window["resets_at"]);
        let mut about = format!("{name}, {label}: {share:.0}% {word} of the {limit} limit");
        if let Some(resets) = resets {
            about.push_str(&format!(", resets in {resets}"));
        }
        let me = cx.weak_entity();
        let asked = me.clone();
        let shown = PARTS.map(|(key, name)| (key, name, show(key)));
        let chip = Button::new(("limits", side))
            .ghost()
            .small()
            .rounded(on.round)
            .text_size(on.size(12.))
            .text_color(color)
            .accessibility_label(about.clone())
            .tooltip(about)
            .child(
                h_flex()
                    .gap(px(7.))
                    .child(brands::logo(brand, 13., on))
                    .when(show("bar"), |s| {
                        let id = format!("chip-{side}-{}", key(provider, account));
                        s.child(self.bar(id.into(), window, Some(44.), on, cx))
                    })
                    .children(self.limit_said(side)),
            );
        Some(
            div()
                .id(("limits-shown", side))
                .child(
                    Popover::new(("limits-detail", side))
                        .anchor(Anchor::BottomRight)
                        .rounded(on.round)
                        .trigger(chip)
                        .open(self.limits == Some(side))
                        .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                            match open {
                                true => this.show_limits(side, cx),
                                false => {
                                    this.limits = None;
                                    this.refocus(window, cx);
                                }
                            }
                            cx.notify();
                        }))
                        .content(move |_, _, cx| match me.upgrade() {
                            Some(gray) => gray.update(cx, |gray, cx| gray.limits_panel(side, cx)),
                            None => div().into_any_element(),
                        }),
                )
                .context_menu(move |menu, _, _| {
                    shown
                        .iter()
                        .fold(menu, |menu, (key, name, on)| {
                            let act = Act::Set(vec!["usage", key], Some(json!(!on)));
                            menu.item(choice(&asked, *name, act).checked(*on))
                        })
                        .separator()
                        .item(choice(
                            &asked,
                            "Hide",
                            Act::Set(vec!["usage", "shown"], Some(json!(false))),
                        ))
                })
                .into_any_element(),
        )
    }

    pub fn usage_options(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let flag = |key: &'static str| self.prefs.flag(&["usage", key], true);
        let mut out = v_flex().child(row(
            "Subscription use",
            self.switch(
                "Subscription use",
                vec!["usage", "shown"],
                flag("shown"),
                cx,
            ),
            ink,
        ));
        for provider in &self.accounts.list {
            let id = text_of(provider, "id");
            let windows = serving(provider).map(|a| rows(&a["windows"]).collect::<Vec<_>>());
            let windows = windows.unwrap_or_default();
            if windows.len() < 2 {
                continue;
            }
            let now = self.prefs.limit(&id);
            let known = windows
                .iter()
                .any(|w| Some(text_of(w, "id").as_str()) == now);
            let act = |limit: Option<&str>| {
                let all = self.prefs.with_limit(&id, limit);
                Act::Set(vec!["usage", "limits"], Some(all))
            };
            let mut choices = vec![("Lowest".to_string(), !known, act(None))];
            for window in windows {
                let limit = text_of(window, "id");
                let on = now == Some(limit.as_str());
                choices.push((text_of(window, "label"), on, act(Some(&limit))));
            }
            let picks = self.segments(format!("limit-{id}"), choices, ink, cx);
            out = out.child(row(format!("{} limit", named(provider)), picks, ink));
        }
        let count = match self.prefs.counts_left() {
            true => "left",
            false => "used",
        };
        let counts = [("Left", "left"), ("Used", "used")];
        let out = out.child(row(
            "Show usage as",
            self.options(vec!["usage", "count"], count, &counts, ink, cx),
            ink,
        ));
        if !flag("shown") {
            return out;
        }
        out.child(row(
            "Percentage",
            self.switch("Percentage", vec!["usage", "amount"], flag("amount"), cx),
            ink,
        ))
        .child(row(
            "Account name",
            self.switch(
                "Account name",
                vec!["usage", "account"],
                flag("account"),
                cx,
            ),
            ink,
        ))
        .child(row(
            "Limit name",
            self.switch("Limit name", vec!["usage", "limit"], flag("limit"), cx),
            ink,
        ))
        .child(row(
            "Usage bar",
            self.switch("Usage bar", vec!["usage", "bar"], flag("bar"), cx),
            ink,
        ))
        .child(row(
            "Time until reset",
            self.switch(
                "Time until reset",
                vec!["usage", "resets"],
                flag("resets"),
                cx,
            ),
            ink,
        ))
    }

    pub fn picking(&self, id: &str, label: &str) -> Account {
        let per_chat = |p: &&Value| p["id"] == id && p["per_chat"] == true;
        match self.accounts.list.iter().any(|p| per_chat(&p)) {
            true => Account::Chat(id.into(), Some(label.into())),
            false => Account::Use(id.into(), label.into()),
        }
    }

    fn limits_group(
        &self,
        side: usize,
        provider: &Value,
        mine: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let id = text_of(provider, "id");
        let name = named(provider);
        let place = format!("limits/{id}");
        let open = mine || self.pages.unfolded.contains(&place);
        let mut accounts: Vec<&Value> = rows(&provider["accounts"]).collect();
        let conv = self.conv_at(side);
        let now = text_of(active(provider, conv)?, "label");
        let per_chat = provider["per_chat"] == true;
        let owned = own(provider, conv).is_some();
        let many = accounts.len() > 1;
        accounts.retain(|a| !self.hides(&key(provider, a)));
        if self.hides(&id) || accounts.is_empty() {
            return None;
        }
        accounts.sort_by_key(|a| (a["label"] != now.as_str(), a["pinned"] != true));
        let busy = self.accounts.changing.is_some();
        let press = |name: &'static str, what: Account, cx: &mut Context<Self>| {
            let key = match &what {
                Account::Use(id, label)
                | Account::Chat(id, Some(label))
                | Account::Again(id, label) => format!("{id}-{label}"),
                _ => id.clone(),
            };
            Button::new(SharedString::from(format!("limits-{name}-{key}")))
                .small()
                .label(name)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !matches!(what, Account::Use(..) | Account::Chat(..)) {
                        this.limits = None;
                    }
                    this.at = side;
                    this.act(Act::Account(what.clone()), window, cx)
                }))
        };
        let auto = provider["pinned"] != true;
        let from = id.clone();
        let serving = now.clone();
        let tight = active(provider, conv).and_then(tightest).map(|window| {
            let (share, word) = self.count(window);
            let color = match left(window) <= 10. {
                true => ink.warn,
                false => ink.mute,
            };
            (
                format!("{}, {share:.0}% {word}", text_of(window, "label")),
                color,
            )
        });
        let ring = cx.theme().ring;
        let title = h_flex()
            .id(SharedString::from(place.clone()))
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(8.))
            .child(brands::logo(brands::provider(&id, &name), 15., ink))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .when(!mine, |s| {
                s.child(Self::fold(open))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(ring))
                    .tab_index(0)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.page_fold(place.clone(), cx)))
            })
            .when(!open, |s| {
                s.child(div().flex_1()).children(tight.map(|(said, color)| {
                    div()
                        .flex_none()
                        .text_size(ink.size(13.))
                        .text_color(color)
                        .child(said)
                }))
            });
        let mut out = v_flex().child(
            h_flex()
                .h(ink.row(30.))
                .gap(px(8.))
                .child(title)
                .when(self.accounts.changing.as_ref() == Some(&id), |s| {
                    s.child(spinner(ink.mute))
                })
                .when(owned && open, |s| {
                    s.child(press("Use default", Account::Chat(id.clone(), None), cx).ghost())
                })
                .when(many && !per_chat && open, |s| {
                    s.child(
                        div()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child("Switch automatically"),
                    )
                    .child(
                        Switch::new(SharedString::from(format!("limits-auto-{id}")))
                            .small()
                            .checked(auto)
                            .disabled(busy)
                            .accessibility_label("Switch automatically")
                            .on_change(cx.listener(move |this, on: &bool, window, cx| {
                                let what = match on {
                                    true => Account::Auto(from.clone()),
                                    false => Account::Use(from.clone(), serving.clone()),
                                };
                                this.act(Act::Account(what), window, cx)
                            })),
                    )
                })
                .when(provider["add"] == true && open, |s| {
                    s.child(press("Add", Account::Add(id.clone()), cx).ghost())
                }),
        );
        for account in accounts.into_iter().filter(|_| open) {
            let label = text_of(account, "label");
            let gone = account["signed_out"] == true;
            let state = standing(account, mine && label == now, ink)
                .or_else(|| (label == now).then(|| ("Default".into(), ink.mute)));
            let (name, pick) = match mine || !per_chat {
                true => ("Use", self.picking(&id, &label)),
                false => ("Make default", Account::Use(id.clone(), label.clone())),
            };
            let head = h_flex()
                .min_h(ink.row(30.))
                .gap(px(8.))
                .child(div().flex_none().child(label.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(text_of(account, "plan")),
                )
                .children(state.map(|(said, color)| {
                    div()
                        .flex_none()
                        .text_size(ink.size(13.))
                        .text_color(color)
                        .child(said)
                }))
                .when(gone, |s| {
                    s.child(press(
                        "Sign in",
                        Account::Again(id.clone(), label.clone()),
                        cx,
                    ))
                })
                .when(
                    !gone && label != now && (per_chat || account["pinned"] != true),
                    |s| s.child(press(name, pick, cx)),
                );
            let of = format!("limits-{side}-{}", key(provider, account));
            let windows = rows(&account["windows"]);
            out = out
                .child(head)
                .children(windows.map(|w| self.meter(&of, w, ink, cx)))
                .children(free_limits(account, ink));
        }
        Some(out)
    }

    fn limits_panel(&self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let own = self.metering(side).map(|p| text_of(p, "id"));
        let mut list: Vec<&Value> = self.accounts.list.iter().collect();
        list.sort_by_key(|p| own.as_deref() != p["id"].as_str());
        let mut body = v_flex().gap(ink.gap(8.));
        for provider in list {
            let mine = own.as_deref() == provider["id"].as_str();
            body = body.children(self.limits_group(side, provider, mine, &ink, cx));
        }
        v_flex()
            .w(px(540.))
            .gap(ink.gap(12.))
            .text_size(ink.size(14.))
            .child(
                div()
                    .id("limits-list")
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .children(self.accounts.trouble.clone())
                    .child(div().flex_1())
                    .when(
                        crate::extend::plugins::owned(crate::extend::plugins::Owner::Spend),
                        |s| {
                            s.child(
                                Button::new("limits-spend")
                                    .ghost()
                                    .small()
                                    .label("Spend")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.limits = None;
                                        this.act(Act::Tab(Tab::Spend), window, cx)
                                    })),
                            )
                        },
                    )
                    .child(
                        Button::new("limits-accounts")
                            .ghost()
                            .small()
                            .label("All account settings")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.limits = None;
                                this.act(Act::Tab(Tab::Accounts), window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    pub fn load_accounts(&mut self, cx: &mut Context<Self>) {
        let dir = reading_dir(&self.conv().cwd);
        let of = remote::split(&dir).map(|(machine, _)| machine);
        if self.accounts.of != of {
            self.accounts = Accounts {
                of,
                asked: self.accounts.asked,
                ..Default::default()
            };
        }
        self.accounts.asked += 1;
        self.accounts.loading = true;
        self.accounts.at = Some(Instant::now());
        let asked = self.accounts.asked;
        cx.spawn(async move |this, cx| {
            for live in [false, true] {
                let dir = dir.clone();
                let ask = json!({"type": "accounts", "live": live});
                let said = cx
                    .background_executor()
                    .spawn(async move { query(&dir, &[ask]) })
                    .await;
                let going = this.update(cx, |this, cx| {
                    if this.accounts.asked != asked {
                        return false;
                    }
                    let going = this.hear_accounts(said, true) && !live;
                    this.accounts.loading = going;
                    this.refill(Kinds::Accounts, cx);
                    this.snapshot(cx);
                    cx.notify();
                    going
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn hear_accounts(&mut self, said: Result<(Value, Vec<Value>), String>, whole: bool) -> bool {
        let trouble = match said {
            Err(e) => e,
            Ok((_, answers)) => match answers.first() {
                Some(row) if row["ok"] == true => {
                    let mut said: Vec<Value> = rows(&row["providers"]).cloned().collect();
                    for old in &mut self.accounts.list {
                        if let Some(new) = said.iter_mut().find(|p| p["id"] == old["id"]) {
                            keep_plans(new, old);
                            *old = new.clone();
                        }
                    }
                    if whole {
                        self.accounts.list = said;
                    }
                    self.accounts.trouble = None;
                    return true;
                }
                Some(row) if text_of(row, "error").starts_with("unknown") => OUTDATED.into(),
                Some(row) => text_of(row, "error"),
                None => "Gray did not answer".into(),
            },
        };
        self.accounts.trouble = Some(trouble);
        false
    }

    pub fn account(&mut self, what: Account, window: &mut Window, cx: &mut Context<Self>) {
        let (id, action, value) = match what {
            Account::Leave(id, label) => {
                self.accounts.leaving = Some((id, label));
                return cx.notify();
            }
            Account::Stay => {
                self.accounts.leaving = None;
                return cx.notify();
            }
            Account::Hide(key) => {
                let mut keys = self.prefs.hidden_accounts();
                keys.push(key);
                let act = Act::Set(vec!["accounts", "hidden"], Some(json!(keys)));
                return self.act(act, window, cx);
            }
            Account::Reveal => {
                return self.act(Act::Set(vec!["accounts", "hidden"], None), window, cx);
            }
            Account::Emails(on) => {
                let act = Act::Set(vec!["accounts", "emails"], Some(json!(on)));
                return self.act(act, window, cx);
            }
            Account::Add(id) => return self.ask_account(id, window, cx),
            Account::Provider => {
                self.picking.picker = None;
                self.open_picker(Kinds::Models, window, cx);
                return self.show_lane(OFFERS.into(), window, cx);
            }
            Account::Again(id, label) => {
                return self.sign_in_account(id, label, "login", window, cx);
            }
            Account::Chat(id, label) => {
                let row = json!({"type": "chat_account", "provider": id, "account": label});
                self.send(self.conv().key, "chat_account", row, window, cx);
                return cx.notify();
            }
            Account::Use(id, label) => (id, "use", Some(label)),
            Account::Auto(id) => (id, "auto", None),
            Account::Order(id, order) => (id, "strategy", Some(order.to_string())),
            Account::Remove(id, label) => (id, "remove", Some(label)),
        };
        if self.accounts.changing.is_some() {
            return;
        }
        self.accounts.leaving = None;
        self.accounts.changing = Some(id.clone());
        self.accounts.asked += 1;
        self.accounts.loading = false;
        let dir = reading_dir(&self.conv().cwd);
        let ask = json!({"type": "account", "provider": id, "action": action, "value": value});
        let picks = matches!(action, "use" | "auto");
        let before = self.serving(&id);
        let task = cx
            .background_executor()
            .spawn(async move { query(&dir, &[ask]) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.accounts.changing = None;
                if this.hear_accounts(said, false) {
                    let after = this.serving(&id);
                    if picks && after.is_some() && after != before {
                        this.default_moved(&id, before, window, cx);
                    }
                } else if let Some(trouble) = this.accounts.trouble.take() {
                    crate::app::complain(trouble, window, cx);
                }
                this.load_accounts(cx);
                this.snapshot(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn sign_in_account(
        &mut self,
        id: String,
        label: String,
        verb: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = self.accounts.list.iter().find(|p| p["id"] == id.as_str());
        let name = provider.map_or_else(|| id.clone(), named);
        let run = vec![
            "gray".into(),
            id.clone(),
            "account".into(),
            verb.into(),
            label.clone(),
        ];
        self.start_sign_in(name, run, Some((id, label)), window, cx);
    }

    fn ask_account(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let provider = self.accounts.list.iter().find(|p| p["id"] == id.as_str());
        let Some(provider) = provider else { return };
        let title = format!("Add a {} account", named(provider));
        let taken: Vec<String> = rows(&provider["accounts"])
            .map(|a| text_of(a, "label"))
            .collect();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("work"));
        let me = cx.weak_entity();
        let field = input.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, id, field) = (me.clone(), id.clone(), field.clone());
            let taken = taken.clone();
            alert
                .confirm()
                .title(title.clone())
                .description("Give it a name so you can tell your accounts apart.")
                .child(Input::new(&field))
                .ok_text("Sign in")
                .on_ok(move |_, window, cx| {
                    let typed = field.read(cx).value().to_string();
                    let label = match account_name(&typed, &taken) {
                        Ok(label) => label,
                        Err(why) => {
                            crate::app::complain(why, window, cx);
                            return false;
                        }
                    };
                    let (me, id) = (me.clone(), id.clone());
                    window.defer(cx, move |window, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.sign_in_account(id, label, "add", window, cx)
                        });
                    });
                    true
                })
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    fn serving(&self, id: &str) -> Option<String> {
        let provider = self.accounts.list.iter().find(|p| p["id"] == id)?;
        let mut accounts = rows(&provider["accounts"]);
        let serving = accounts.find(|a| a["serving"] == true)?;
        Some(text_of(serving, "label"))
    }

    fn default_moved(
        &mut self,
        id: &str,
        before: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(provider) = self.accounts.list.iter().find(|p| p["id"] == id).cloned() else {
            return;
        };
        let at = self.at;
        for side in 0..self.talks.len() {
            let conv = self.conv_at(side);
            if conv.blank() || !serves(&provider, &conv.provider) || own(&provider, conv).is_some()
            {
                continue;
            }
            if provider["per_chat"] == true {
                let row = json!({"type": "chat_account", "provider": id, "account": before});
                self.send(conv.key, "chat_account", row, window, cx);
                continue;
            }
            if conv.running {
                continue;
            }
            let cwd = conv.cwd.clone();
            self.open_blank(side, cwd, window, cx);
        }
        self.at = at;
    }

    pub fn account_choices(&self) -> Vec<Choice> {
        let mut out = Vec::new();
        for provider in &self.accounts.list {
            let id = text_of(provider, "id");
            let name = named(provider);
            let pick = |on: bool, title: String, detail: String, act: Account| Choice {
                icon: if on { GIcon::Check } else { GIcon::Bot },
                title,
                detail,
                group: "",
                act: Act::Account(act),
            };
            let accounts: Vec<&Value> = rows(&provider["accounts"]).collect();
            if accounts.len() < 2 {
                continue;
            }
            let per_chat = provider["per_chat"] == true;
            let now = active(provider, self.conv()).map(|a| text_of(a, "label"));
            for account in accounts {
                let label = text_of(account, "label");
                let used = rows(&account["windows"])
                    .filter_map(|w| w["used_percent"].as_f64())
                    .reduce(f64::max);
                let detail = used.map(|u| format!("{u:.0}% used")).unwrap_or_default();
                out.push(pick(
                    now.as_ref() == Some(&label),
                    format!("{name}: {label}"),
                    detail,
                    self.picking(&id, &label),
                ));
            }
            out.push(pick(
                false,
                match per_chat {
                    true => format!("{name}: Default"),
                    false => format!("{name}: Automatic"),
                },
                String::new(),
                match per_chat {
                    true => Account::Chat(id, None),
                    false => Account::Auto(id),
                },
            ));
        }
        if out.is_empty() && !self.accounts.loading {
            out.push(Choice {
                icon: GIcon::Plus,
                title: "Add an account".into(),
                detail: "No other account to switch to".into(),
                group: "",
                act: Act::Tab(Tab::Accounts),
            });
        }
        out
    }

    pub fn accounts_state(&self) -> Value {
        json!({
            "loading": self.accounts.loading,
            "changing": self.accounts.changing,
            "trouble": self.accounts.trouble,
            "list": self.accounts.list,
        })
    }

    fn account_menu(
        &self,
        provider: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let me = cx.weak_entity();
        let id = text_of(provider, "id");
        let pinned = provider["pinned"] == true;
        let order = text_of(provider, "strategy");
        let ahead = rows(&provider["strategies"]).any(|s| s == "auto");
        let emails = self.prefs.emails();
        let mut hideable = vec![(named(provider), id.clone())];
        let shown: Vec<&Value> = rows(&provider["accounts"])
            .filter(|a| !self.hides(&key(provider, a)))
            .collect();
        if shown.len() > 1 {
            hideable.extend(
                shown
                    .into_iter()
                    .map(|a| (text_of(a, "label"), key(provider, a))),
            );
        }
        let dots = Icon::new(GIcon::More).size(px(15.)).text_color(ink.mute);
        Button::new(SharedString::from(format!("accounts-{id}")))
            .ghost()
            .small()
            .child(dots)
            .accessibility_label(format!("{} options", named(provider)))
            .tooltip(format!("{} options", named(provider)))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |name: SharedString, act: Account| {
                    let me = me.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let act = Act::Account(act.clone());
                        let _ = me.update(cx, |this, cx| this.act(act, window, cx));
                    })
                };
                let by = |name: &'static str, to: &'static str| {
                    item(name.into(), Account::Order(id.clone(), to)).checked(order == to)
                };
                let menu = menu
                    .item(
                        item("Switch automatically".into(), Account::Auto(id.clone()))
                            .checked(!pinned),
                    )
                    .when(!order.is_empty(), |menu| {
                        menu.separator()
                            .when(ahead, |menu| {
                                menu.item(by("Switch before a limit is reached", "auto"))
                            })
                            .item(by("Use in order", "fill_first"))
                            .item(by("Use least used first", "least_used"))
                    });
                let menu = hideable.iter().fold(menu.separator(), |menu, (name, key)| {
                    menu.item(item(
                        format!("Hide {name}").into(),
                        Account::Hide(key.clone()),
                    ))
                });
                menu.separator()
                    .item(item("Show emails".into(), Account::Emails(!emails)).checked(emails))
            })
    }

    fn account_row(
        &self,
        provider: &Value,
        account: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = text_of(provider, "id");
        let label = text_of(account, "label");
        let busy = self.accounts.changing.is_some();
        let press = |name: &'static str, what: Account, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("{name}-{id}-{label}")))
                .small()
                .label(name)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Account(what.clone()), window, cx)
                }))
        };
        let leaving = self.accounts.leaving == Some((id.clone(), label.clone()));
        let email = match self.prefs.emails() {
            true => text_of(account, "email"),
            false => String::new(),
        };
        let who = [email, text_of(account, "plan")];
        let who: Vec<String> = who.into_iter().filter(|s| !s.is_empty()).collect();
        let head = h_flex()
            .min_h(ink.row(34.))
            .gap(px(10.))
            .child(div().flex_none().child(label.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(who.join(", ")),
            );
        let head = match leaving {
            true => head
                .child(press("Cancel", Account::Stay, cx))
                .child(press("Remove", Account::Remove(id.clone(), label.clone()), cx).danger()),
            false => head
                .children(standing(account, account["serving"] == true, ink).map(
                    |(said, color)| {
                        div()
                            .flex_none()
                            .text_size(ink.size(13.))
                            .text_color(color)
                            .child(said)
                    },
                ))
                .when(account["signed_out"] == true, |s| {
                    let again = Account::Again(id.clone(), label.clone());
                    s.child(press("Sign in", again, cx))
                })
                .when(
                    account["serving"] != true
                        && account["signed_out"] != true
                        && account["pinned"] != true,
                    |s| {
                        let name = match provider["per_chat"] == true {
                            true => "Make default",
                            false => "Use",
                        };
                        s.child(press(name, Account::Use(id.clone(), label.clone()), cx))
                    },
                )
                .child(
                    press("Remove", Account::Leave(id.clone(), label.clone()), cx)
                        .ghost()
                        .text_color(ink.mute),
                ),
        };
        let error = plainly(text_of(account, "error"));
        let of = format!("accounts-{}", key(provider, account));
        v_flex()
            .py(ink.gap(8.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(head)
            .children(rows(&account["windows"]).map(|w| self.meter(&of, w, ink, cx)))
            .children(free_limits(account, ink))
            .when(
                !error.is_empty() && account["signed_out"] != true && !waits(account),
                |s| {
                    s.child(
                        div()
                            .text_size(ink.size(13.))
                            .text_color(ink.warn)
                            .child(error),
                    )
                },
            )
    }

    fn account_group(
        &self,
        provider: &Value,
        linked: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> (Option<Div>, usize) {
        let id = text_of(provider, "id");
        let shown: Vec<&Value> = rows(&provider["accounts"])
            .filter(|a| !self.hides(&key(provider, a)))
            .collect();
        let all = rows(&provider["accounts"]).count();
        if self.hides(&id) || all > 0 && shown.is_empty() {
            return (None, all.max(1));
        }
        let hidden = all - shown.len();
        let plugin = self
            .plugin_page
            .plugins
            .iter()
            .find(|p| p.name == owner(provider));
        let link = plugin.filter(|_| linked).map(|p| {
            let act = Act::Plugin(p.name.clone());
            Button::new(SharedString::from(format!("accounts-plugin-{id}")))
                .ghost()
                .small()
                .text_color(ink.mute)
                .label("Plugin")
                .accessibility_label(format!("Open the {} plugin", p.title))
                .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
        });
        let name = named(provider);
        let busy = self.accounts.loading || self.accounts.changing.as_ref() == Some(&id);
        let error = plainly(text_of(provider, "error"));
        let mut out = v_flex()
            .child(
                h_flex()
                    .pt(ink.gap(24.))
                    .pb(ink.gap(4.))
                    .gap(px(10.))
                    .child(brands::logo(brands::provider(&id, &name), 18., ink))
                    .child(
                        div()
                            .flex_1()
                            .text_size(ink.size(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .when(busy, |s| s.child(spinner(ink.mute)))
                    .children(link)
                    .child(self.account_menu(provider, ink, cx)),
            )
            .when(!error.is_empty(), |s| {
                s.child(div().text_color(ink.warn).child(error))
            });
        if all == 0 && !busy {
            let act = joins(provider);
            out = out.child(
                h_flex()
                    .py(ink.gap(8.))
                    .gap(px(10.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .child(div().flex_1().text_color(ink.mute).child("No accounts yet"))
                    .child(
                        Button::new(SharedString::from(format!("accounts-add-{id}")))
                            .small()
                            .label("Add")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            })),
                    ),
            );
        }
        for account in shown {
            out = out.child(self.account_row(provider, account, ink, cx));
        }
        if all > 0 && provider["add"] == true {
            let add = Account::Add(id.clone());
            out = out.child(
                h_flex().pt(ink.gap(8.)).child(
                    Button::new(SharedString::from(format!("accounts-more-{id}")))
                        .small()
                        .icon(GIcon::Plus)
                        .label("Add account")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(Act::Account(add.clone()), window, cx)
                        })),
                ),
            );
        }
        (Some(out), hidden)
    }

    fn reveal(&self, hidden: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        (hidden > 0).then(|| {
            h_flex().pt(ink.gap(24.)).child(
                Button::new("accounts-reveal")
                    .ghost()
                    .small()
                    .text_color(ink.mute)
                    .label(format!("Show {hidden} hidden"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(Act::Account(Account::Reveal), window, cx)
                    })),
            )
        })
    }

    pub fn plugin_accounts(&self, plugin: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex();
        let mut hidden = 0;
        for provider in self.accounts.list.iter().filter(|p| owner(p) == plugin) {
            let (group, more) = self.account_group(provider, false, ink, cx);
            out = out.children(group);
            hidden += more;
        }
        out.children(self.reveal(hidden, ink, cx))
    }

    pub fn sign_in(&self, plugin: &str) -> Option<Act> {
        let Some(provider) = self.accounts.list.iter().find(|p| owner(p) == plugin) else {
            let mut offers = self.offers().filter(|o| o["needs"] == "sign_in");
            let id = offers.find_map(|o| {
                let id = text_of(o, "id");
                (id.split(':').next() == Some(plugin)).then_some(id)
            });
            return id.map(Act::Connect);
        };
        if provider["ambient"] == true || !text_of(provider, "error").is_empty() {
            return None;
        }
        let mut accounts = rows(&provider["accounts"]);
        let first = accounts.next();
        match first {
            None => Some(joins(provider)),
            Some(first) => rows(&provider["accounts"])
                .all(|a| a["signed_out"] == true)
                .then(|| {
                    let label = text_of(first, "label");
                    Act::Account(Account::Again(text_of(provider, "id"), label))
                }),
        }
    }

    fn api_keys(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let keys: Vec<&Value> = self
            .providers()
            .filter(|p| p["connected"] == true && p["kind"] != "plugin")
            .collect();
        let titled = keys.iter().all(|p| p["kind"] == "key");
        let rows: Vec<Div> =
            keys.into_iter()
                .map(|p| {
                    let (id, name) = (text_of(p, "id"), text_of(p, "name"));
                    let retry = p["models"].as_array().is_some_and(Vec::is_empty).then(|| {
                        let act = Act::RefreshModels(id.clone());
                        Button::new(SharedString::from(format!("retry-{id}")))
                            .ghost()
                            .small()
                            .label("Retry loading models")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                    });
                    let leave = (p["removable"] == true).then(|| {
                        let act = Act::Disconnect(id.clone());
                        Button::new(SharedString::from(format!("key-{id}")))
                            .ghost()
                            .small()
                            .label("Disconnect")
                            .accessibility_label(format!("Disconnect {name}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                    });
                    let title = h_flex()
                        .gap(px(10.))
                        .child(brands::logo(brands::provider(&id, &name), 18., ink))
                        .child(name);
                    headed(title, h_flex().children(retry).children(leave), ink)
                })
                .collect();
        let title = if titled { "API keys" } else { "Providers" };
        (!rows.is_empty()).then(|| v_flex().child(section(title, ink)).children(rows))
    }

    pub fn accounts_tab(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex().pt(ink.gap(8.));
        let mut hidden = 0;
        for provider in &self.accounts.list {
            let (group, more) = self.account_group(provider, true, ink, cx);
            out = out.children(group);
            hidden += more;
        }
        let keys = self.api_keys(ink, cx);
        let empty = self.accounts.list.is_empty() && keys.is_none();
        out = out.children(self.reveal(hidden, ink, cx)).children(keys);
        out = out.when(self.has_offers() || !empty, |s| {
            s.child(
                h_flex().pt(ink.gap(28.)).child(
                    Button::new("accounts-provider")
                        .icon(GIcon::Plus)
                        .label("Add provider")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(Act::Account(Account::Provider), window, cx)
                        })),
                ),
            )
        });
        if let Some(trouble) = &self.accounts.trouble {
            return out.child(
                div()
                    .py(ink.gap(28.))
                    .text_color(ink.warn)
                    .child(trouble.clone())
                    .when(trouble == OUTDATED && self.accounts.of.is_none(), |s| {
                        s.child(
                            h_flex()
                                .pt(ink.gap(12.))
                                .child(self.update_button(cx).outline()),
                        )
                    }),
            );
        }
        out.when(empty, |s| {
            s.child(nothing(self.no_accounts(), ink))
                .when(!self.accounts.loading, |s| {
                    s.child(crate::config::settings::browse(cx))
                })
        })
        .children(self.fallback_section(ink, cx))
    }

    fn no_accounts(&self) -> &'static str {
        match self.accounts.loading {
            true => "Loading accounts",
            false => "No accounts yet",
        }
    }
}
