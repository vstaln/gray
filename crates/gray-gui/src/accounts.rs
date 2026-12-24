use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Choice, Gray, Kinds, reading_dir};
use crate::brands;
use crate::engine::query;
use crate::icons::GIcon;
use crate::model::text_of;
use crate::remote;
use crate::settings::nothing;
use crate::theme::{Ink, px};
use crate::view::spinner;

#[derive(Default)]
pub struct Accounts {
    of: Option<String>,
    list: Vec<Value>,
    asked: usize,
    pub loading: bool,
    changing: Option<String>,
    leaving: Option<(String, String)>,
    trouble: Option<String>,
}

#[derive(Clone, PartialEq)]
pub enum Account {
    Use(String, String),
    Auto(String),
    Order(String, &'static str),
    Leave(String, String),
    Remove(String, String),
    Stay,
    Add(String),
    Again(String, String),
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn named(provider: &Value) -> String {
    let name = text_of(provider, "name");
    let name = name.split(" (").next().unwrap_or_default();
    name.strip_suffix(" subscription").unwrap_or(name).into()
}

fn until(at: &Value) -> Option<String> {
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

fn standing(account: &Value, ink: &Ink) -> Option<(String, Hsla)> {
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
    (account["serving"] == true).then(|| ("In use".into(), ink.text))
}

fn gauge(window: &Value, ink: &Ink) -> Div {
    let used = window["used_percent"]
        .as_f64()
        .unwrap_or(0.)
        .clamp(0., 100.) as f32;
    let full = if used >= 90. { ink.warn } else { ink.text };
    h_flex()
        .h(ink.row(24.))
        .gap(px(12.))
        .text_size(ink.size(13.))
        .text_color(ink.mute)
        .child(
            div()
                .w(px(150.))
                .flex_none()
                .truncate()
                .child(text_of(window, "label")),
        )
        .child(
            div().flex_1().h(px(4.)).rounded(px(2.)).bg(ink.pick).child(
                div()
                    .h_full()
                    .rounded(px(2.))
                    .w(relative(used / 100.))
                    .bg(full),
            ),
        )
        .child(
            div()
                .w(px(76.))
                .flex_none()
                .text_right()
                .child(format!("{used:.0}% used")),
        )
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_right()
                .children(until(&window["resets_at"]).map(|left| format!("resets in {left}"))),
        )
}

impl Gray {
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
                Some(row) if text_of(row, "error").starts_with("unknown") => {
                    "Update Gray to manage accounts here.".into()
                }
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
            Account::Add(id) => {
                let line = format!("gray {id} account add ");
                return self.type_in_terminal(line, window, cx);
            }
            Account::Again(id, label) => {
                let label = remote::quote(&label);
                let line = format!("gray {id} account login {label}\r");
                return self.type_in_terminal(line, window, cx);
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
        let task = cx
            .background_executor()
            .spawn(async move { query(&dir, &[ask]) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.accounts.changing = None;
                if !this.hear_accounts(said, false)
                    && let Some(trouble) = this.accounts.trouble.take()
                {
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
            for account in accounts {
                let label = text_of(account, "label");
                let used = rows(&account["windows"])
                    .filter_map(|w| w["used_percent"].as_f64())
                    .reduce(f64::max);
                let detail = used.map(|u| format!("{u:.0}% used")).unwrap_or_default();
                out.push(pick(
                    account["serving"] == true,
                    format!("{name}: {label}"),
                    detail,
                    Account::Use(id.clone(), label),
                ));
            }
            out.push(pick(
                false,
                format!("{name}: Automatic"),
                String::new(),
                Account::Auto(id),
            ));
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
        let addable = provider["add"] == true;
        let dots = Icon::new(GIcon::More).size(px(15.)).text_color(ink.mute);
        Button::new(SharedString::from(format!("accounts-{id}")))
            .ghost()
            .small()
            .child(dots)
            .accessibility_label(format!("{} options", named(provider)))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |name: &'static str, act: Account| {
                    let me = me.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let act = Act::Account(act.clone());
                        let _ = me.update(cx, |this, cx| this.act(act, window, cx));
                    })
                };
                let by = |name, to: &'static str| {
                    item(name, Account::Order(id.clone(), to)).checked(order == to)
                };
                let menu = menu
                    .item(item("Switch automatically", Account::Auto(id.clone())).checked(!pinned))
                    .when(!order.is_empty(), |menu| {
                        menu.separator()
                            .item(by("Use in order", "fill_first"))
                            .item(by("Use least used first", "least_used"))
                    });
                match addable {
                    true => menu
                        .separator()
                        .item(item("Add account", Account::Add(id.clone()))),
                    false => menu,
                }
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
        let who = [text_of(account, "email"), text_of(account, "plan")];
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
                    .child(who.join(" · ")),
            );
        let head = match leaving {
            true => head
                .child(press("Cancel", Account::Stay, cx))
                .child(press("Remove", Account::Remove(id.clone(), label.clone()), cx).danger()),
            false => head
                .children(standing(account, ink).map(|(said, color)| {
                    div()
                        .flex_none()
                        .text_size(ink.size(13.))
                        .text_color(color)
                        .child(said)
                }))
                .when(account["signed_out"] == true, |s| {
                    let again = Account::Again(id.clone(), label.clone());
                    s.child(press("Sign in", again, cx))
                })
                .when(
                    account["serving"] != true && account["signed_out"] != true,
                    |s| s.child(press("Use", Account::Use(id.clone(), label.clone()), cx)),
                )
                .child(
                    press("Remove", Account::Leave(id.clone(), label.clone()), cx)
                        .ghost()
                        .text_color(ink.mute),
                ),
        };
        let error = text_of(account, "error");
        v_flex()
            .py(ink.gap(8.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(head)
            .children(rows(&account["windows"]).map(|w| gauge(w, ink)))
            .when(!error.is_empty() && account["signed_out"] != true, |s| {
                s.child(
                    div()
                        .text_size(ink.size(13.))
                        .text_color(ink.warn)
                        .child(error),
                )
            })
    }

    pub fn accounts_tab(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex().pt(ink.gap(8.));
        for provider in &self.accounts.list {
            let id = text_of(provider, "id");
            let name = named(provider);
            let busy = self.accounts.loading || self.accounts.changing.as_ref() == Some(&id);
            let error = text_of(provider, "error");
            out = out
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
                        .child(self.account_menu(provider, ink, cx)),
                )
                .when(!error.is_empty(), |s| {
                    s.child(div().text_color(ink.warn).child(error))
                });
            for account in rows(&provider["accounts"]) {
                out = out.child(self.account_row(provider, account, ink, cx));
            }
        }
        if let Some(trouble) = &self.accounts.trouble {
            return out.child(
                div()
                    .py(ink.gap(28.))
                    .text_color(ink.warn)
                    .child(trouble.clone()),
            );
        }
        out.when(self.accounts.list.is_empty(), |s| {
            s.child(nothing(self.no_accounts(), ink))
        })
    }

    fn no_accounts(&self) -> &'static str {
        match self.accounts.loading {
            true => "Loading accounts",
            false => "No accounts yet. Install a subscription plugin to add one.",
        }
    }
}
