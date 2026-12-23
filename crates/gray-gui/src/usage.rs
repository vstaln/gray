use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::*;
use serde_json::Value;

use crate::app::Gray;
use crate::theme::{Ink, ink, px};

#[derive(Clone, Copy, Default)]
pub struct Usage {
    used: f64,
    window: f64,
    cached: Option<f64>,
    cost: Option<f64>,
}

fn tokens(count: f64) -> String {
    match count {
        c if c < 1000. => format!("{c:.0}"),
        c if c < 999_500. => format!("{:.0}k", c / 1000.),
        c => format!("{:.1}m", c / 1_000_000.),
    }
}

fn dollars(cost: f64) -> String {
    match cost {
        c if c < 0.01 => "under $0.01".into(),
        c => format!("${c:.2}"),
    }
}

impl Usage {
    pub fn read(status: &Value) -> Option<Self> {
        let totals = &status["totals"];
        Some(Self {
            used: status["context_used"].as_f64()?,
            window: status["context_window"].as_f64().filter(|w| *w > 0.)?,
            cached: totals["cache_hit_pct"].as_f64(),
            cost: totals["cost_usd"].as_f64().filter(|c| *c > 0.),
        })
    }

    pub fn full(&self) -> f64 {
        self.used / self.window
    }

    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let context = format!("{} of {}", tokens(self.used), tokens(self.window));
        let mut rows = vec![("Context", context)];
        rows.extend(self.cached.map(|c| ("From cache", format!("{c:.0}%"))));
        rows.extend(self.cost.map(|c| ("Cost", dollars(c))));
        rows
    }
}

impl Gray {
    pub fn usage(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let usage = self.conv_at(side).usage?;
        let rows = usage.rows();
        let color = if usage.full() > 0.85 {
            on.warn
        } else {
            on.mute
        };
        let figure = Button::new(("usage", side))
            .ghost()
            .small()
            .rounded(on.round)
            .text_size(on.size(12.))
            .text_color(color)
            .label(format!("{:.0}% full", usage.full() * 100.));
        Some(
            Popover::new(("usage-detail", side))
                .anchor(Anchor::BottomRight)
                .rounded(on.round)
                .trigger(figure)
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
