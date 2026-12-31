use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Choice, Gray, Kinds, reading_dir};
use crate::art::brands;
use crate::chat::model::text_of;
use crate::look::theme::{Ink, px};
use crate::system::engine::query;
use crate::system::remote;

#[derive(Default)]
pub struct Fallbacks {
    of: Option<String>,
    list: Vec<Value>,
    asked: usize,
    ready: bool,
}

#[derive(Clone)]
pub enum Fallback {
    Add(String, String),
    Raise(usize),
    Remove(usize),
}

impl Gray {
    pub fn load_fallbacks(&mut self, cx: &mut Context<Self>) {
        let dir = reading_dir(&self.conv().cwd);
        let of = remote::split(&dir).map(|(machine, _)| machine);
        if self.fallbacks.of != of {
            self.fallbacks = Fallbacks {
                of,
                asked: self.fallbacks.asked,
                ..Default::default()
            };
        }
        self.ask_fallbacks(json!({"type": "fallbacks"}), cx);
    }

    fn ask_fallbacks(&mut self, ask: Value, cx: &mut Context<Self>) {
        self.fallbacks.asked += 1;
        let asked = self.fallbacks.asked;
        let dir = reading_dir(&self.conv().cwd);
        let task = cx
            .background_executor()
            .spawn(async move { query(&dir, &[ask]) });
        cx.spawn(async move |this, cx| {
            let said = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.fallbacks.asked != asked {
                    return;
                }
                let models = said
                    .ok()
                    .and_then(|(_, rows)| rows.first()?["models"].as_array().cloned());
                match models {
                    Some(models) => {
                        this.fallbacks.list = models;
                        this.fallbacks.ready = true;
                    }
                    None if this.fallbacks.ready => {
                        this.fallbacks.ready = false;
                        this.load_fallbacks(cx);
                    }
                    None => {}
                }
                this.snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn change_fallbacks(&mut self, what: Fallback, cx: &mut Context<Self>) {
        if !self.fallbacks.ready {
            return;
        }
        let list = &mut self.fallbacks.list;
        match what {
            Fallback::Add(provider, model) => {
                list.push(json!({"provider": provider, "model": model}));
            }
            Fallback::Raise(at) if at > 0 && at < list.len() => list.swap(at, at - 1),
            Fallback::Remove(at) if at < list.len() => {
                list.remove(at);
            }
            _ => return,
        }
        let ask = json!({"type": "fallbacks", "models": list});
        self.ask_fallbacks(ask, cx);
        cx.notify();
    }

    pub fn fallback_choices(&self, cx: &App) -> Vec<Choice> {
        let listed = |provider: &str, model: &str| {
            let mut list = self.fallbacks.list.iter();
            list.any(|f| f["provider"] == provider && f["model"] == model)
        };
        self.choices(Kinds::Models, cx)
            .into_iter()
            .filter_map(|mut choice| {
                let Act::Model(provider, model) = choice.act else {
                    return None;
                };
                if listed(&provider, &model) || self.lent().any(|p| p["id"] == provider.as_str()) {
                    return None;
                }
                choice.act = Act::Fallback(Fallback::Add(provider, model));
                Some(choice)
            })
            .collect()
    }

    pub fn fallbacks_state(&self) -> Value {
        json!(self.fallbacks.list)
    }

    pub fn fallback_section(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        if !self.fallbacks.ready {
            return None;
        }
        let press = |name: String, act: Act, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("fallback-{name}")))
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
        };
        let known = self.choices(Kinds::Models, cx);
        let mut out = v_flex().pt(ink.gap(32.)).child(
            h_flex()
                .pb(ink.gap(4.))
                .child(
                    div()
                        .flex_1()
                        .text_size(ink.size(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("When a limit is reached"),
                )
                .child(press("add".into(), Act::Pick(Kinds::Fallbacks), cx).label("Add model")),
        );
        for (at, row) in self.fallbacks.list.iter().enumerate() {
            let (provider, model) = (text_of(row, "provider"), text_of(row, "model"));
            let same =
                |c: &&Choice| matches!(&c.act, Act::Model(p, m) if *p == provider && *m == model);
            let found = known.iter().find(same);
            let (title, from) = match found {
                Some(c) => (c.title.clone(), c.detail.clone()),
                None => (model, provider.clone()),
            };
            out = out.child(
                h_flex()
                    .h(ink.row(40.))
                    .gap(px(10.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .child(brands::logo(brands::provider(&provider, &from), 16., ink))
                    .child(div().text_size(ink.size(14.)).child(title))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(from),
                    )
                    .child(
                        press(format!("up-{at}"), Act::Fallback(Fallback::Raise(at)), cx)
                            .label("Move up")
                            .disabled(at == 0),
                    )
                    .child(
                        press(
                            format!("remove-{at}"),
                            Act::Fallback(Fallback::Remove(at)),
                            cx,
                        )
                        .label("Remove")
                        .text_color(ink.mute),
                    ),
            );
        }
        Some(out)
    }
}
