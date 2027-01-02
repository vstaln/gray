use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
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
use crate::config::basics;
use crate::config::prefs::gray_home;
use crate::config::settings::row;
use crate::look::theme::{Ink, ink, px};
use crate::system::remote;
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
    measured: bool,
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
            let measured = row["context_measured"] == true;
            if measured {
                self.used = used;
                self.measured = true;
            } else if !self.measured || self.used <= 0. {
                self.used = used;
            }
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
            self.measured = false;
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
            self.measured = true;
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
        self.window > 0.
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

    pub fn used(&self) -> f64 {
        self.used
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
    let lookup = |name: &str| {
        sizes
            .get(name)
            .or_else(|| sizes.get(&name.to_lowercase()))
            .copied()
            .filter(|size| *size > 0)
    };
    fn strip_variant(name: &str) -> Option<&str> {
        const SUFFIXES: &[&str] = &[
            "-none", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-fast",
        ];
        SUFFIXES.iter().find_map(|s| name.strip_suffix(s))
    }
    let suffix = model.rsplit_once('/').map(|(_, name)| name);
    let candidates = [
        Some(model),
        strip_variant(model),
        suffix,
        suffix.and_then(strip_variant),
    ];
    candidates.into_iter().flatten().find_map(lookup)
}

fn parse_budget(raw: &str, low: u64, full: u64) -> Option<Option<u64>> {
    let text = raw.trim().to_lowercase();
    if text.is_empty() || matches!(text.as_str(), "max" | "maximum" | "auto") {
        return Some(None);
    }
    let text = text.replace([',', '_', ' '], "");
    let parsed = if let Some(m) = text.strip_suffix('m') {
        m.parse::<f64>().ok().map(|n| n * 1_000_000.)
    } else if let Some(k) = text.strip_suffix('k') {
        k.parse::<f64>().ok().map(|n| n * 1_000.)
    } else {
        text.parse::<f64>()
            .ok()
            .map(|n| if n < 2_000. { n * 1_000. } else { n })
    }?;
    if !parsed.is_finite() || parsed <= 0. {
        return None;
    }
    let clamped = (parsed.round() as u64).clamp(low, full);
    Some((clamped < full).then_some(clamped))
}

#[derive(Clone)]
struct ScrubDrag(SharedString);

struct Dial {
    state: Entity<SliderState>,
    input: Entity<InputState>,
    value: u64,
    synced: u64,
    sliding: bool,
    editing: bool,
    scrub: Option<(f32, u64, bool)>,
    wheel_rem: f32,
    _heard: Subscription,
    _typed: Subscription,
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

    pub fn status_line(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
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
                .children(self.wakes_chip(side, on, cx))
                .into_any_element(),
        )
    }

    pub fn usage(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let mut usage = conv.usage;
        if usage.window <= 0. && !conv.model.is_empty() {
            let fallback = if remote::far(&conv.cwd) {
                most(&conv.model).unwrap_or(256_000)
            } else {
                let model = conv.limits_key();
                let saved = (!model.is_empty())
                    .then(|| size(basics::saved(WINDOW)?.get(&model)?))
                    .flatten();
                saved.or_else(|| most(&conv.model)).unwrap_or(256_000)
            };
            usage.window = fallback as f64;
        }
        if !usage.known() {
            return None;
        }
        let cold = usage.cold(&conv.provider, &conv.model);
        let mut rows = usage.rows();
        if let Some(said) = &cold {
            rows.insert(0, said.clone());
        }
        let full = usage.full();
        let color = if full > 0.95 {
            on.del
        } else if full > 0.80 || cold.is_some() {
            on.warn
        } else {
            on.mute
        };
        let fill_color = if full > 0.95 {
            on.del
        } else if full > 0.80 || cold.is_some() {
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
            .flex_none()
            .px(px(1.))
            .child(
                figure()
                    .h(on.row(24.))
                    .gap(px(6.))
                    .text_color(color)
                    .child(ring(full as f32, on.mute.opacity(0.35), fill_color))
                    .child(context),
            );
        let me = cx.weak_entity();
        let mut trigger_style = StyleRefinement::default().flex();
        trigger_style.flex_shrink = Some(0.);
        let detail = Popover::new(("usage-detail", side))
            .anchor(Anchor::BottomRight)
            .rounded(on.round)
            .trigger(trigger)
            .trigger_style(trigger_style)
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
                .flex_none()
                .when(self.detail != Some(side), |s| {
                    s.tooltip(move |window, cx| {
                        let rows = rows.clone();
                        Tooltip::element(move |_, cx| figures(&rows, &ink(cx)))
                            .px(px(14.))
                            .py(px(10.))
                            .build(window, cx)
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
        low: u64,
        full: u64,
        now: Option<u64>,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = |n: Option<u64>| n.map_or(usual.clone(), |n| tokens(n as f64));
        let label = |said: String| {
            div()
                .w(px(112.))
                .text_right()
                .text_color(ink.mute)
                .child(said)
        };
        if full <= low {
            return label(name(None)).into_any_element();
        }
        let cur = now.unwrap_or(full).clamp(low, full);
        let id = SharedString::from(format!("{key}-{model}-{low}-{full}"));
        let model = model.to_string();
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| None::<Dial>);
        if kept.read(cx).is_none() {
            let state = cx.new(|_| {
                SliderState::new()
                    .max(full as f32)
                    .min(low as f32)
                    .step(1_000.)
                    .default_value(cur as f32)
            });
            let input = cx.new(|cx| InputState::new(window, cx));
            let model_s = model.clone();
            let kept_s = kept.clone();
            let heard = cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                let value = match event {
                    SliderEvent::Change(v) => {
                        let n = (v.end().round() as u64).clamp(low, full);
                        kept_s.update(cx, |d, _| {
                            if let Some(d) = d {
                                d.sliding = true;
                                d.value = n;
                            }
                        });
                        cx.notify();
                        return;
                    }
                    SliderEvent::Release(v) => (v.end().round() as u64).clamp(low, full),
                };
                state.update(cx, |s, cx| s.set_value(value as f32, window, cx));
                kept_s.update(cx, |d, _| {
                    if let Some(d) = d {
                        d.sliding = false;
                        d.value = value;
                        d.synced = value;
                    }
                });
                this.budget(key, &model_s, (value < full).then_some(value), window, cx);
            });
            let model_i = model.clone();
            let kept_i = kept.clone();
            let typed = cx.subscribe_in(
                &input,
                window,
                move |this, input, ev, window, cx| match ev {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        let editing = kept_i.read(cx).as_ref().is_some_and(|d| d.editing);
                        if !editing {
                            return;
                        }
                        let raw = input.read(cx).value().to_string();
                        kept_i.update(cx, |d, _| {
                            if let Some(d) = d {
                                d.editing = false;
                            }
                        });
                        if let Some(picked) = parse_budget(&raw, low, full) {
                            let val = picked.unwrap_or(full);
                            kept_i.update(cx, |d, cx| {
                                if let Some(d) = d {
                                    d.sliding = false;
                                    d.value = val;
                                    d.synced = val;
                                    d.state
                                        .update(cx, |s, cx| s.set_value(val as f32, window, cx));
                                }
                            });
                            this.budget(key, &model_i, picked, window, cx);
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            );
            let dial = Dial {
                state,
                input,
                value: cur,
                synced: cur,
                sliding: false,
                editing: false,
                scrub: None,
                wheel_rem: 0.,
                _heard: heard,
                _typed: typed,
            };
            kept.update(cx, |kept, _| *kept = Some(dial));
        }
        let info = kept.update(cx, |kept, cx| {
            let dial = kept.as_mut()?;
            if dial.synced != cur {
                dial.synced = cur;
                dial.sliding = false;
                if dial.scrub.is_none() && !dial.editing && dial.value != cur {
                    dial.value = cur;
                    dial.state
                        .update(cx, |s, cx| s.set_value(cur as f32, window, cx));
                }
            } else if !dial.sliding && dial.scrub.is_none() && !dial.editing && dial.value != cur {
                dial.value = cur;
                dial.state
                    .update(cx, |s, cx| s.set_value(cur as f32, window, cx));
            }
            Some((
                dial.state.clone(),
                dial.input.clone(),
                dial.value,
                dial.editing,
                dial.scrub.is_some(),
            ))
        });
        let Some((state, input, shown_val, editing, scrubbing)) = info else {
            return label(name(now)).into_any_element();
        };
        let ring = cx.theme().ring;
        let said = name((shown_val < full).then_some(shown_val));
        let drag_id = id.clone();
        let kept_wheel = kept.clone();
        let model_wheel = model.clone();
        let kept_key = kept.clone();
        let model_key = model.clone();
        let kept_down = kept.clone();
        let kept_move = kept.clone();
        let kept_up = kept.clone();
        let model_up = model.clone();
        let kept_up_out = kept.clone();
        let model_up_out = model.clone();
        let drag_id_move = drag_id.clone();

        let readout: AnyElement = if editing {
            let kept_esc = kept.clone();
            div()
                .w(px(112.))
                .rounded(ink.round)
                .bg(ink.frame)
                .px(px(4.))
                .on_key_down(cx.listener(move |_, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        kept_esc.update(cx, |d, _| {
                            if let Some(d) = d {
                                d.editing = false;
                            }
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(Input::new(&input).appearance(false).xsmall())
                .into_any_element()
        } else {
            div()
                .id((id.clone(), 1usize))
                .w(px(112.))
                .px(px(6.))
                .py(px(2.))
                .rounded(ink.round)
                .text_right()
                .cursor_col_resize()
                .text_color(if scrubbing { ink.text } else { ink.mute })
                .when(scrubbing, |s| s.bg(ink.frame))
                .hover(|s| s.bg(ink.frame).text_color(ink.text))
                .tooltip(|window, cx| {
                    Tooltip::new("Drag or scroll to adjust (Alt: 0.1k, Shift: 10k) · Click to type")
                        .build(window, cx)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, ev: &MouseDownEvent, _, cx| {
                        kept_down.update(cx, |d, _| {
                            if let Some(d) = d {
                                d.scrub = Some((f32::from(ev.position.x), d.value, false));
                            }
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_drag(ScrubDrag(drag_id), |_, _, _, cx| cx.new(|_| Empty))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        let finish = kept_up.update(cx, |d, cx| {
                            let d = d.as_mut()?;
                            let (_, _, moved) = d.scrub.take()?;
                            if moved {
                                d.sliding = false;
                                d.synced = d.value;
                                return Some(Ok(d.value));
                            }
                            d.editing = true;
                            let initial = tokens(d.value as f64);
                            d.input.update(cx, |inp, cx| {
                                inp.set_value(initial.clone(), window, cx);
                                inp.set_selected_range(0..initial.len(), cx);
                                inp.focus(window, cx);
                            });
                            Some(Err(()))
                        });
                        if let Some(Ok(val)) = finish {
                            this.budget(key, &model_up, (val < full).then_some(val), window, cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        let finish = kept_up_out.update(cx, |d, _| {
                            let d = d.as_mut()?;
                            let (_, _, moved) = d.scrub.take()?;
                            if moved {
                                d.sliding = false;
                                d.synced = d.value;
                                Some(d.value)
                            } else {
                                None
                            }
                        });
                        if let Some(val) = finish {
                            this.budget(
                                key,
                                &model_up_out,
                                (val < full).then_some(val),
                                window,
                                cx,
                            );
                        }
                        cx.notify();
                    }),
                )
                .child(said)
                .into_any_element()
        };

        h_flex()
            .id(id)
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .on_drag_move(
                cx.listener(move |_, drag: &DragMoveEvent<ScrubDrag>, window, cx| {
                    if drag.drag(cx).0 != drag_id_move {
                        return;
                    }
                    let mods = drag.event.modifiers;
                    let (step, px_per_step): (i64, f32) = if mods.alt {
                        (100, 2.)
                    } else if mods.shift {
                        (10_000, 4.)
                    } else {
                        (500, 2.)
                    };
                    kept_move.update(cx, |d, cx| {
                        let Some(d) = d.as_mut() else { return };
                        let Some((start_x, start_val, moved)) = &mut d.scrub else {
                            return;
                        };
                        let dx = f32::from(drag.event.position.x) - *start_x;
                        if dx.abs() >= 3. {
                            *moved = true;
                        }
                        if !*moved {
                            return;
                        }
                        let delta = (dx / px_per_step).round() as i64 * step;
                        let next =
                            (*start_val as i64 + delta).clamp(low as i64, full as i64) as u64;
                        if next != d.value {
                            d.value = next;
                            d.state
                                .update(cx, |s, cx| s.set_value(next as f32, window, cx));
                        }
                    });
                    cx.notify();
                }),
            )
            .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, window, cx| {
                let dy = f32::from(ev.delta.pixel_delta(gpui_kit::px(20.)).y);
                let dx = f32::from(ev.delta.pixel_delta(gpui_kit::px(20.)).x);
                let primary = if dy.abs() >= dx.abs() { dy } else { dx };
                if primary == 0. {
                    return;
                }
                let step: i64 = if ev.modifiers.alt {
                    100
                } else if ev.modifiers.shift {
                    10_000
                } else {
                    1_000
                };
                let next = kept_wheel.update(cx, |d, cx| {
                    let d = d.as_mut()?;
                    if d.editing {
                        return None;
                    }
                    d.wheel_rem += primary / 20.;
                    let ticks = d.wheel_rem.trunc() as i64;
                    if ticks == 0 {
                        return None;
                    }
                    d.wheel_rem -= ticks as f32;
                    let next =
                        (d.value as i64 + ticks * step).clamp(low as i64, full as i64) as u64;
                    d.sliding = false;
                    d.value = next;
                    d.synced = next;
                    d.state
                        .update(cx, |s, cx| s.set_value(next as f32, window, cx));
                    Some(next)
                });
                if let Some(val) = next {
                    this.budget(key, &model_wheel, (val < full).then_some(val), window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if kept_key.read(cx).as_ref().is_some_and(|d| d.editing) {
                    return;
                }
                let step: u64 = if event.keystroke.modifiers.alt {
                    100
                } else if event.keystroke.modifiers.shift {
                    10_000
                } else {
                    1_000
                };
                let cur = kept_key.read(cx).as_ref().map_or(cur, |d| d.value);
                let to = match event.keystroke.key.as_str() {
                    "left" | "down" => cur.saturating_sub(step).max(low),
                    "right" | "up" => cur.saturating_add(step).min(full),
                    "home" => low,
                    "end" => full,
                    _ => return,
                };
                cx.stop_propagation();
                if to != cur {
                    kept_key.update(cx, |d, cx| {
                        if let Some(d) = d {
                            d.sliding = false;
                            d.value = to;
                            d.synced = to;
                            d.state
                                .update(cx, |s, cx| s.set_value(to as f32, window, cx));
                        }
                    });
                    this.budget(key, &model_key, (to < full).then_some(to), window, cx);
                }
            }))
            .child(
                div()
                    .w(px(200.))
                    .px(px(8.))
                    .child(Slider::new(&state).bg(ink.text).text_color(ink.text)),
            )
            .child(readout)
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
            let limit = most.unwrap_or_else(|| window.unwrap_or(256_000).max(256_000));
            let usual = match most {
                Some(most) => format!("Maximum, {}", tokens(most as f64)),
                None => "Maximum".into(),
            };
            let size = self.budget_dial(
                WINDOW, &model, usual, 10_000, limit, window, &ink, shown, cx,
            );
            let compact_at = at.map(|at| {
                self.budget_dial(
                    COMPACT_AT,
                    &model,
                    "Auto".into(),
                    10_000,
                    full,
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
        if self.metered(side) && self.prefs.limits_shown() {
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
        let size_arg = size.map_or("auto".into(), |n| n.to_string());
        let mut told = Vec::new();
        for conv in &mut self.convs {
            if remote::far(&conv.cwd) || conv.limits_key() != model {
                continue;
            }
            if key == WINDOW {
                let full = size.or_else(|| most(&conv.model)).unwrap_or(256_000);
                conv.usage.window = full as f64;
                if conv.live() {
                    if conv.running {
                        conv.pending_context = Some(size_arg.clone());
                        conv.late = None;
                    } else {
                        conv.pending_context = None;
                        conv.late = None;
                        told.push(conv.key);
                    }
                }
                continue;
            }
            let used = conv.live() && conv.worked;
            conv.stale |= conv.live();
            if used {
                conv.late = Some("Compact at");
            }
        }
        if key == WINDOW
            && let Some(usual) = self.usual.get_mut(&None)
        {
            let usual_key = usual["limits_key"].as_str().unwrap_or_default();
            let usual_model = usual["model"].as_str().unwrap_or_default();
            let usual_provider = usual["provider_id"].as_str().unwrap_or_default();
            let matches = usual_key == model
                || (usual_key.is_empty()
                    && !usual_provider.is_empty()
                    && format!("plugin:{usual_provider}|{usual_model}") == model);
            if matches {
                let full = size.or_else(|| most(usual_model)).unwrap_or(256_000);
                usual["context_window"] = json!(full);
            }
        }
        for chat in told {
            let row = json!({"type": "command", "line": format!("/context {size_arg}")});
            self.send(chat, "context", row, window, cx);
        }
        cx.notify();
    }
}
