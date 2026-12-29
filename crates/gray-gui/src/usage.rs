use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::app::{Act, Gray, complain};
use crate::basics;
use crate::prefs::gray_home;
use crate::remote;
use crate::settings::row;
use crate::theme::{Ink, ink, px};
use crate::view::whole_only;

const WINDOW: &str = "context_memory";
const COMPACT_AT: &str = "compact_memory";
const HUGE: f64 = 80_000.;

fn named(provider: &str, model: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    (provider, model).hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Default)]
pub struct Usage {
    warm_for: u64,
    lapsed: bool,
    misses: usize,
    missed: f64,
    rebilled: f64,
    used: f64,
    window: f64,
    cached: Option<f64>,
    cost: Option<f64>,
    keeps: Duration,
    until: Option<Instant>,
    shown: Option<u64>,
    renewed: u32,
}

pub fn tokens(count: f64) -> String {
    let short = |n: f64, unit: &str| match (n * 10.).round() / 10. {
        n if n.fract() == 0. => format!("{n:.0}{unit}"),
        n => format!("{n:.1}{unit}"),
    };
    match count {
        c if c < 1000. => format!("{c:.0}"),
        c if c < 999_950. => short(c / 1000., "k"),
        c if c < 999_950_000. => short(c / 1_000_000., "M"),
        c if c < 999_950_000_000. => short(c / 1e9, "B"),
        c if c < 999_950_000_000_000. => short(c / 1e12, "T"),
        c => short(c / 1e15, "Q"),
    }
}

fn dollars(cost: f64) -> String {
    match cost {
        c if c < 0.01 => "under $0.01".into(),
        c => format!("${c:.2}"),
    }
}

fn span(secs: u64) -> String {
    match secs {
        s if s >= 60 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

fn ring(fraction: f32, track: Hsla, fill: Hsla) -> Div {
    let frac = fraction.clamp(0., 1.);
    div().flex_none().size(px(14.)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                let outer = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5;
                let inner = outer * 0.68;
                let corner = |side: usize| {
                    let turn = std::f32::consts::FRAC_PI_3 * side as f32;
                    (turn.sin(), -turn.cos())
                };
                let draw_arc = |window: &mut Window, end: f32, color: Hsla| {
                    for side in 0..6 {
                        let part = (end * 6. - side as f32).min(1.);
                        if part <= 0. {
                            break;
                        }
                        let (from, to) = (corner(side), corner(side + 1));
                        let to = (
                            from.0 + (to.0 - from.0) * part,
                            from.1 + (to.1 - from.1) * part,
                        );
                        let at = |(x, y): (f32, f32), far: f32| {
                            point(gpui_kit::px(cx + x * far), gpui_kit::px(cy + y * far))
                        };
                        let pts = [
                            at(from, outer),
                            at(to, outer),
                            at(to, inner),
                            at(from, inner),
                        ];
                        let mut path = PathBuilder::fill();
                        path.add_polygon(&pts, true);
                        if let Ok(built) = path.build() {
                            window.paint_path(built, color);
                        }
                    }
                };
                draw_arc(window, 1.0, track);
                if frac > 0.005 {
                    draw_arc(window, frac, fill);
                }
            },
        )
        .size_full(),
    )
}

impl Usage {
    fn limits(&mut self, row: &Value) {
        if let Some(window) = row["context_window"].as_f64() {
            self.window = window;
        }
        if let Some(keeps) = row["cache_ttl_ms"].as_u64() {
            self.keeps = Duration::from_millis(keeps);
        }
    }

    pub fn read(&mut self, status: &Value) {
        self.limits(status);
        self.look(&status["last_turn_usage"]);
        self.fill(status);
        if status["totals"].is_object() {
            self.expire(status);
            let cost = status["totals"]["cost_usd"].as_f64();
            self.cost = cost.filter(|c| *c > 0.).or(self.cost);
        }
    }

    pub fn saved(&mut self, history: &Value) {
        self.limits(history);
        self.fill(history);
        let known = self.until.map(|until| until + Duration::from_secs(2));
        self.expire(history);
        if let Some(model) = history["model"].as_str()
            && let Some(provider) = history["provider_id"].as_str()
            && (self.warm_for == 0 || self.until > known)
        {
            self.warm_for = named(provider, model);
        }
        self.lapsed = history["cache_left_ms"].is_null();
    }

    pub fn fill(&mut self, row: &Value) {
        if let Some(used) = row["context_used"].as_f64() {
            self.used = used;
        }
    }

    pub fn expire(&mut self, row: &Value) {
        if let Some(left) = row["cache_left_ms"].as_u64() {
            self.until = Some(Instant::now() + Duration::from_millis(left));
        }
    }

    pub fn renew(&mut self, row: &Value) {
        self.renewed += 1;
        self.expire(row);
    }

    fn kept(&self) -> Option<String> {
        self.left().filter(|_| self.renewed > 0)?;
        let times = match self.renewed {
            1 => "once".into(),
            n => format!("{n} times"),
        };
        Some(format!("Kept warm {times}"))
    }

    pub fn compacted(&mut self, row: &Value) {
        if let Some(used) = row["tokens_after"].as_f64() {
            self.used = used;
        }
    }

    pub fn look(&mut self, usage: &Value) {
        let count = |key: &str| usage[key].as_f64().unwrap_or_default();
        let used = count("input_tokens");
        if used <= 0. {
            return;
        }
        let read = count("cache_read_input_tokens").max(count("cached_tokens"));
        let told = usage["cache_reported"] == true || read + count("cache_write_input_tokens") > 0.;
        self.cached = told.then_some(read / used * 100.);
    }

    pub fn step(&mut self, row: &Value, provider: &str, model: &str) {
        self.limits(row);
        self.warm_for = named(provider, model);
        self.lapsed = false;
        self.renewed = 0;
        let usage = &row["usage"];
        let count = |key: &str| usage[key].as_f64().unwrap_or_default();
        let sent = count("input_tokens") + count("output_tokens");
        let used = if sent > 0. {
            sent
        } else {
            count("total_tokens")
        };
        if used > 0. {
            self.used = used;
        }
        self.look(usage);
        if let Some(tokens) = row["cache_miss"]["tokens"].as_f64() {
            self.misses += 1;
            self.missed += tokens;
            self.rebilled += row["cache_miss"]["cost_usd"].as_f64().unwrap_or_default();
        }
        self.until = self
            .cached
            .filter(|_| !self.keeps.is_zero())
            .map(|_| Instant::now() + self.keeps);
    }

    pub fn known(&self) -> bool {
        self.used > 0. && self.window > 0.
    }

    pub fn full(&self) -> f64 {
        self.used / self.window
    }

    pub fn carried(&self) -> f64 {
        match self.cached.is_some() || self.lapsed {
            true => self.used,
            false => 0.,
        }
    }

    pub fn cold(&self, provider: &str, model: &str) -> Option<String> {
        let moved = self.warm_for != 0 && self.warm_for != named(provider, model);
        let kept = self.cached.is_some() || self.lapsed;
        let cold = kept && (moved || self.left().is_none());
        let why = match moved {
            true => "New model, nothing cached.",
            false => "Not cached anymore.",
        };
        (cold && self.used >= HUGE).then(|| {
            format!(
                "{why} Sending bills up to {} tokens again.",
                tokens(self.used)
            )
        })
    }

    fn left(&self) -> Option<u64> {
        let left = self.until?.saturating_duration_since(Instant::now());
        Some(left.as_secs()).filter(|s| *s > 0)
    }

    pub fn ticked(&mut self) -> bool {
        let now = self.left().map(|s| if s >= 60 { s / 60 * 60 } else { s });
        std::mem::replace(&mut self.shown, now) != now
    }

    pub fn lapsed(&mut self) -> bool {
        self.until
            .take_if(|until| *until <= Instant::now())
            .is_some()
    }

    pub fn rows(&self) -> Vec<String> {
        if !self.known() {
            return Vec::new();
        }
        let share = match self.full() * 100. {
            full if full > 0. && full < 1. => "<1%".into(),
            full => format!("{full:.0}%"),
        };
        let (used, window) = (tokens(self.used), tokens(self.window));
        let mut rows = vec![format!("{used} of {window} ({share})")];
        rows.extend(self.cached.map(|c| format!("{c:.0}% from cache")));
        rows.extend(self.left().map(|s| format!("Cache expires in {}", span(s))));
        rows.extend(self.cost.map(|c| format!("Cost {}", dollars(c))));
        if self.misses > 0 {
            let many = if self.misses == 1 { "miss" } else { "misses" };
            let cost = match self.rebilled >= 0.01 {
                true => format!(", about {}", dollars(self.rebilled)),
                false => String::new(),
            };
            rows.push(format!("{} cache {many}{cost}", self.misses));
        }
        rows
    }
}

fn size(saved: &Value) -> Option<u64> {
    saved.as_u64().or_else(|| {
        let text = saved.as_str()?.trim().to_lowercase();
        match text.strip_suffix('k') {
            Some(short) => Some((short.parse::<f64>().ok()? * 1000.) as u64),
            None => text.parse().ok(),
        }
    })
}

fn most(model: &str) -> Option<u64> {
    type Known = (Option<SystemTime>, HashMap<String, u64>);
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let path = gray_home().join("models.json");
    let written = path.metadata().and_then(|m| m.modified()).ok();
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.as_ref().is_none_or(|(at, _)| *at != written) {
        let read = std::fs::read(&path).unwrap_or_default();
        *known = Some((written, serde_json::from_slice(&read).unwrap_or_default()));
    }
    let (_, sizes) = known.as_ref()?;
    let names = [Some(model), model.rsplit_once('/').map(|(_, name)| name)];
    let mut found = names
        .into_iter()
        .flatten()
        .filter_map(|name| sizes.get(name).or_else(|| sizes.get(&name.to_lowercase())));
    found.next().copied().filter(|size| *size > 0)
}

fn stops(low: u64, full: u64, now: Option<u64>) -> Vec<Option<u64>> {
    let step = if full > 400_000 { 50_000 } else { 10_000 };
    let mut stops: Vec<u64> = (low..full).step_by(step).collect();
    stops.extend(now.filter(|n| !stops.contains(n)));
    stops.sort_unstable();
    stops.into_iter().map(Some).chain([None]).collect()
}

struct Dial {
    state: Entity<SliderState>,
    at: usize,
    _heard: Subscription,
}

fn figures(rows: &[String], ink: &Ink) -> Div {
    v_flex()
        .gap(ink.gap(4.))
        .text_size(ink.size(14.))
        .children(rows.iter().enumerate().map(|(i, said)| {
            div()
                .when(i > 0, |s| s.text_color(ink.mute))
                .child(said.clone())
        }))
}

impl Gray {
    pub fn limits_piece(
        &self,
        side: usize,
        on: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chip = self.limits_chip(side, on, cx)?;
        let mut piece = whole_only(on.row(28.))
            .justify_end()
            .child(h_flex().flex_none().h_full().child(chip));
        piece.style().flex_shrink = Some(1000.);
        Some(piece.into_any_element())
    }

    pub fn status_line(&self, side: usize, on: &Ink) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let statuses: Vec<&str> = conv
            .statuses
            .iter()
            .filter(|(key, _)| !self.stripped(side, key) && !conv.jobs.lists(key))
            .map(|(_, text)| text.as_str())
            .collect();
        let quiet = !conv.running && statuses.is_empty() && conv.wake.is_none();
        let kept = conv.usage.kept().filter(|_| quiet);
        if statuses.is_empty() && conv.wake.is_none() && kept.is_none() {
            return None;
        }
        Some(
            h_flex()
                .h(on.row(26.))
                .px(px(6.))
                .gap(px(14.))
                .text_size(on.size(12.))
                .text_color(on.mute)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(8.))
                        .truncate()
                        .child(statuses.join("   ")),
                )
                .children(kept.map(|k| div().flex_none().px(px(8.)).child(k)))
                .children(conv.wake.clone().map(|w| div().px(px(8.)).child(w)))
                .into_any_element(),
        )
    }

    pub fn usage(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let usage = self.conv_at(side).usage;
        if !usage.known() {
            return None;
        }
        let rows = usage.rows();
        let full = usage.full();
        let color = if full > 0.95 {
            on.del
        } else if full > 0.80 {
            on.warn
        } else {
            on.mute
        };
        let fill_color = if full > 0.95 {
            on.del
        } else if full > 0.80 {
            on.warn
        } else {
            on.text.opacity(0.75)
        };
        let context = format!("{} / {}", tokens(usage.used), tokens(usage.window));
        let figure = || h_flex().flex_none().h_full().px(px(7.)).text_color(on.mute);
        let trigger = Button::new(("usage", side))
            .ghost()
            .small()
            .rounded(on.round)
            .text_size(on.size(12.))
            .text_color(on.mute)
            .flex_shrink_1()
            .min_w_0()
            .px(px(1.))
            .child(
                whole_only(on.row(24.)).justify_end().child(
                    figure()
                        .gap(px(6.))
                        .text_color(color)
                        .child(ring(full as f32, on.mute.opacity(0.35), fill_color))
                        .child(context),
                ),
            );
        let me = cx.weak_entity();
        let detail = Popover::new(("usage-detail", side))
            .anchor(Anchor::BottomRight)
            .rounded(on.round)
            .trigger(trigger)
            .trigger_style(StyleRefinement::default().flex().min_w_0())
            .open(self.detail == Some(side))
            .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                this.detail = open.then_some(side);
                if !open {
                    this.refocus(window, cx);
                }
                cx.notify();
            }))
            .content(move |_, window, cx| match me.upgrade() {
                Some(gray) => gray.update(cx, |gray, cx| gray.context_card(side, window, cx)),
                None => div().into_any_element(),
            });
        Some(
            div()
                .id(("usage-tip", side))
                .min_w_0()
                .when(self.detail != Some(side), |s| {
                    s.tooltip(move |window, cx| {
                        let rows = rows.clone();
                        Tooltip::element(move |_, cx| figures(&rows, &ink(cx))).build(window, cx)
                    })
                })
                .child(detail)
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn budget_dial(
        &self,
        key: &'static str,
        model: &str,
        usual: String,
        stops: Vec<Option<u64>>,
        now: Option<u64>,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let last = stops.len() - 1;
        let at = stops.iter().position(|n| *n == now).unwrap_or(last);
        let name = |n: Option<u64>| n.map_or(usual.clone(), |n| tokens(n as f64));
        let label = |said: String| {
            div()
                .w(px(112.))
                .text_right()
                .text_color(ink.mute)
                .child(said)
        };
        if last == 0 {
            return label(name(None)).into_any_element();
        }
        let id = SharedString::from(format!("{key}{model}{stops:?}"));
        let model = model.to_string();
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| None::<Dial>);
        if kept.read(cx).is_none() {
            let state = cx.new(|_| {
                let fresh = SliderState::new().max(last as f32);
                fresh.default_value(at as f32)
            });
            let stops = stops.clone();
            let model = model.clone();
            let heard = cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                let SliderEvent::Release(value) = event else {
                    return;
                };
                let to = (value.end().round() as usize).min(last);
                state.update(cx, |s, cx| s.set_value(to as f32, window, cx));
                this.budget(key, &model, stops[to], window, cx);
            });
            let dial = Dial {
                state,
                at,
                _heard: heard,
            };
            kept.update(cx, |kept, _| *kept = Some(dial));
        }
        let state = kept.update(cx, |kept, cx| {
            let dial = kept.as_mut()?;
            if std::mem::replace(&mut dial.at, at) != at {
                dial.state
                    .update(cx, |s, cx| s.set_value(at as f32, window, cx));
            }
            Some(dial.state.clone())
        });
        let Some(state) = state else {
            return label(name(now)).into_any_element();
        };
        let shown = (state.read(cx).value().end().round() as usize).min(last);
        let ring = cx.theme().ring;
        let said = name(stops[shown]);
        h_flex()
            .id(id)
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let to = match event.keystroke.key.as_str() {
                    "left" | "down" => at.saturating_sub(1),
                    "right" | "up" => (at + 1).min(last),
                    "home" => 0,
                    "end" => last,
                    _ => return,
                };
                cx.stop_propagation();
                if to != at {
                    this.budget(key, &model, stops[to], window, cx);
                }
            }))
            .child(
                div()
                    .w(px(200.))
                    .px(px(8.))
                    .child(Slider::new(&state).bg(ink.text).text_color(ink.text)),
            )
            .child(label(said))
            .into_any_element()
    }

    fn context_card(&self, side: usize, shown: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let idle = !conv.running && conv.compacting.is_none() && !conv.turns.is_empty();
        let compact = Button::new("compact-now")
            .outline()
            .small()
            .label("Compact now")
            .disabled(!idle)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.detail = None;
                this.act(Act::Slash("compact".into()), window, cx)
            }));
        let mut body = v_flex()
            .w(px(480.))
            .text_size(ink.size(14.))
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .child(figures(&conv.usage.rows(), &ink))
                    .child(compact),
            )
            .child(div().mt(ink.gap(12.)).h(px(1.)).bg(ink.line));
        if !remote::far(&conv.cwd) {
            let most = most(&conv.model);
            let model = conv.limits_key();
            let kept = |key: &str| size(basics::saved(key)?.get(&model)?);
            let window = kept(WINDOW);
            let window = window.filter(|w| most.is_none_or(|most| *w < most));
            let full = window.or(most).unwrap_or(conv.usage.window as u64);
            let at = kept(COMPACT_AT);
            let limit = most.unwrap_or(256_000);
            let usual = match most {
                Some(most) => format!("Maximum, {}", tokens(most as f64)),
                None => "Maximum".into(),
            };
            let windows = stops(50_000, limit, window);
            let size = self.budget_dial(WINDOW, &model, usual, windows, window, &ink, shown, cx);
            let compact_at = at.map(|at| {
                let ats = stops(50_000, full, Some(at));
                self.budget_dial(
                    COMPACT_AT,
                    &model,
                    "Auto".into(),
                    ats,
                    Some(at),
                    &ink,
                    shown,
                    cx,
                )
            });
            body = body
                .child(row("Context size", size, &ink))
                .children(compact_at.map(|dial| row("Compact at", dial, &ink)))
                .when_some(conv.late, |s, late| {
                    s.child(
                        div()
                            .pt(ink.gap(8.))
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(format!("{late} changes in this chat after a restart.")),
                    )
                });
        }
        body = body
            .child(
                div()
                    .pt(ink.gap(14.))
                    .text_color(ink.mute)
                    .child("Beside the message box"),
            )
            .child(row(
                "Context use",
                self.switch(
                    "Context use",
                    vec!["show", "context"],
                    self.prefs.shows("context"),
                    cx,
                ),
                &ink,
            ));
        if self.metered(side) {
            let on = |key: &str| self.prefs.flag(&["usage", key], true);
            let parts = [
                ("Subscription use", "shown"),
                ("Account name", "account"),
                ("Time until reset", "resets"),
            ];
            let kept = if on("shown") { parts.len() } else { 1 };
            body = body.children(parts[..kept].iter().map(|(name, key)| {
                row(
                    *name,
                    self.switch(name, vec!["usage", key], on(key), cx),
                    &ink,
                )
            }));
        }
        body.into_any_element()
    }

    pub fn budget(
        &mut self,
        key: &'static str,
        model: &str,
        size: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = basics::put_in(key, model, size.map(|n| json!(n))) {
            return complain(e, window, cx);
        }
        let mut told = Vec::new();
        for conv in &mut self.convs {
            if remote::far(&conv.cwd) || conv.limits_key() != model {
                continue;
            }
            let used = conv.live() && conv.worked;
            conv.stale |= conv.live();
            if used && (key != WINDOW || conv.running) {
                conv.late = Some(match key {
                    WINDOW => "Context size",
                    _ => "Compact at",
                });
                continue;
            }
            if key == WINDOW {
                if let Some(full) = size.or_else(|| most(&conv.model)) {
                    conv.usage.window = full as f64;
                }
                if used {
                    told.push(conv.key);
                }
            }
        }
        let size = size.map_or("auto".into(), |n| n.to_string());
        for chat in told {
            let row = json!({"type": "command", "line": format!("/context {size}")});
            self.send(chat, "context", row, window, cx);
        }
        cx.notify();
    }
}
