use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{IconNamed, Sizable, h_flex, v_flex};
use gpui_kit::*;
use serde_json::Value;
use std::time::{Duration, Instant};

use crate::app::Gray;
use crate::brands;
use crate::icons::GIcon;
use crate::theme::{Ink, ink, px};
use crate::view::whole_only;

const HUGE: f64 = 80_000.;

fn named(model: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    model.hash(&mut hasher);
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
        c => short(c / 1_000_000., "M"),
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
                let outer = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.46;
                let inner = outer * 0.66;
                let steps = 28usize;
                let draw_arc = |window: &mut Window, end: f32, color: Hsla| {
                    let segs = ((steps as f32) * end).ceil().max(1.) as usize;
                    let start_a = -std::f32::consts::FRAC_PI_2;
                    let total_a = std::f32::consts::TAU * end;
                    for i in 0..segs {
                        let a0 = start_a + total_a * (i as f32 / segs as f32);
                        let a1 = start_a + total_a * ((i + 1) as f32 / segs as f32);
                        let pts = [
                            point(
                                gpui_kit::px(cx + a0.cos() * outer),
                                gpui_kit::px(cy + a0.sin() * outer),
                            ),
                            point(
                                gpui_kit::px(cx + a1.cos() * outer),
                                gpui_kit::px(cy + a1.sin() * outer),
                            ),
                            point(
                                gpui_kit::px(cx + a1.cos() * inner),
                                gpui_kit::px(cy + a1.sin() * inner),
                            ),
                            point(
                                gpui_kit::px(cx + a0.cos() * inner),
                                gpui_kit::px(cy + a0.sin() * inner),
                            ),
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
            && (self.warm_for == 0 || self.until > known)
        {
            self.warm_for = named(model);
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
        let left = span(self.left().filter(|_| self.renewed > 0)?);
        let times = match self.renewed {
            1 => "once".into(),
            n => format!("{n} times"),
        };
        Some(format!("Kept warm {times}, {left} left"))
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

    pub fn step(&mut self, row: &Value, model: &str) {
        self.limits(row);
        self.warm_for = named(model);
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

    pub fn cold(&self, model: &str) -> Option<String> {
        let moved = self.warm_for != 0 && self.warm_for != named(model);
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

    pub fn rows(&self) -> Vec<(&'static str, String)> {
        if !self.known() {
            return Vec::new();
        }
        let context = format!("{} of {}", tokens(self.used), tokens(self.window));
        let mut rows = vec![
            ("Context", context),
            (
                "Used",
                match self.full() * 100. {
                    full if full > 0. && full < 1. => "<1%".into(),
                    full => format!("{full:.0}%"),
                },
            ),
        ];
        rows.extend(self.cached.map(|c| ("Cached", format!("{c:.1}%"))));
        if self.misses > 0 {
            rows.push(("Cache misses", self.misses.to_string()));
            let cost = match self.rebilled >= 0.01 {
                true => format!(" (~{})", dollars(self.rebilled)),
                false => String::new(),
            };
            rows.push(("Billed again", format!("{}{cost}", tokens(self.missed))));
        }
        rows.extend(self.left().map(|s| ("Cache expires in", span(s))));
        rows.extend(self.cost.map(|c| ("Cost", dollars(c))));
        rows
    }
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
        let kept = conv.usage.kept();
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
        let pct = (full * 100.).round() as u32;
        let context = format!("{} / {}", tokens(usage.used), tokens(usage.window));
        let figure = || h_flex().flex_none().h_full().px(px(7.)).text_color(on.mute);
        let timer = usage.left().map(|left| {
            figure()
                .gap(px(5.))
                .child(brands::mark(GIcon::Clock.path(), 12., on).text_color(on.mute))
                .child(span(left))
        });
        let trigger = Button::new(("usage", side))
            .ghost()
            .small()
            .rounded(on.round)
            .text_size(on.size(12.))
            .text_color(on.mute)
            .flex_shrink_1()
            .min_w_0()
            .px(px(1.))
            .tooltip(format!("{pct}% context used · Click for breakdown"))
            .child(
                whole_only(on.row(24.))
                    .justify_end()
                    .child(
                        figure()
                            .gap(px(6.))
                            .text_color(color)
                            .child(ring(full as f32, on.mute.opacity(0.35), fill_color))
                            .child(context),
                    )
                    .children(
                        usage
                            .cached
                            .map(|c| figure().child(format!("{c:.1}% cached"))),
                    )
                    .children(timer),
            );
        Some(
            Popover::new(("usage-detail", side))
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
                .content(move |_, _, cx| {
                    let ink = ink(cx);
                    v_flex()
                        .min_w(px(200.))
                        .gap(ink.gap(6.))
                        .text_size(ink.size(14.))
                        .children(rows.iter().map(|(name, value)| {
                            h_flex()
                                .justify_between()
                                .gap(px(24.))
                                .child(div().text_color(ink.mute).child(*name))
                                .child(value.clone())
                        }))
                })
                .into_any_element(),
        )
    }
}
