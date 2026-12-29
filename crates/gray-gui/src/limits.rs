use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::accounts;
use crate::app::{Act, Gray, Kinds};
use crate::dither::{self, Moves, Paint};
use crate::model::{self, Hit, Kind, Level, Moved, SWITCHED, Turn};
use crate::theme::{Ink, px};

const HIT: [&str; 2] = [
    "\u{2717} Model limit reached",
    "\u{2717} Usage limit reached",
];
const CONTINUING: &str = "\u{203b} Continuing ";
const TOOK_OVER: &str = "Limit reached. Continuing with ";
const GO_ON: &str = "Continue where you left off.";

pub fn reached(text: &str) -> bool {
    HIT.iter().any(|head| text.starts_with(head))
}

pub struct Limit {
    secs: u64,
    carries_on: bool,
}

pub fn parse(text: &str) -> Option<Limit> {
    if !reached(text) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let after = |mark: &str| lower.find(mark).map(|at| &lower[at + mark.len()..]);
    let exact = after("reset_in=").and_then(|rest| {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        rest[..digits].parse().ok()
    });
    let secs = exact.or_else(|| after("resets in ").map(seconds))?;
    (secs > 0).then(|| Limit {
        secs,
        carries_on: text.contains(CONTINUING),
    })
}

fn seconds(said: &str) -> u64 {
    let mut rest = said.trim_start_matches(['~', ' ']);
    let mut total = 0;
    loop {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Ok(count) = rest[..digits].parse::<u64>() else {
            break;
        };
        rest = rest[digits..].trim_start();
        let letters = rest.len() - rest.trim_start_matches(|c: char| c.is_alphabetic()).len();
        let each = match rest[..letters].chars().next() {
            Some('d') => 86_400,
            Some('h') => 3_600,
            Some('m') => 60,
            Some('s') => 1,
            _ => break,
        };
        total += count.saturating_mul(each);
        rest = rest[letters..].trim_start_matches([',', ' ']);
    }
    total
}

pub fn carried_on(turns: &mut [Turn], said: &str) -> bool {
    if !said.starts_with(CONTINUING) {
        return false;
    }
    let recent = turns.iter_mut().rev().take(2);
    for item in recent.flat_map(|t| t.items.iter_mut().rev()) {
        if let Kind::Notice { text, .. } = &mut item.kind
            && parse(text).is_some_and(|l| !l.carries_on)
        {
            text.push('\n');
            text.push_str(said);
            return true;
        }
    }
    false
}

pub fn took_over(session: Option<&str>, turns: &mut [Turn], said: &str) -> bool {
    let Some(name) = said.strip_prefix(TOOK_OVER) else {
        return false;
    };
    let hit = turns.iter_mut().rev().take(2).find(|t| t.broke());
    let Some((turn, last)) = hit.and_then(|t| Some((t.started, t.items.last_mut()?))) else {
        return false;
    };
    last.kind = Kind::Notice {
        level: Level::Info,
        text: format!("{SWITCHED}{}", name.trim_end().trim_end_matches('.')),
    };
    if let Some((path, mut saved)) = session.and_then(kept) {
        saved.retain(|row| row["at"] != turn || row["moved"].is_string());
        write(path, &saved);
    }
    true
}

fn goes_on(turn: &Turn) -> bool {
    matches!(
        turn.items.first().map(|i| &i.kind),
        Some(Kind::User { text, files }) if files.is_empty() && text.trim() == GO_ON
    )
}

pub fn go_on(session: Option<&str>, turns: &mut [Turn], next: &mut Turn) {
    let Some(before) = turns.last_mut().filter(|_| goes_on(next)) else {
        return;
    };
    let switched = before
        .items
        .pop_if(|i| matches!(&i.kind, Kind::Notice { text, .. } if text.starts_with(SWITCHED)));
    let Some(switched) = switched else {
        return;
    };
    before.failed = false;
    if let Some((path, mut saved)) = session.and_then(kept)
        && let Kind::Notice { text, .. } = &switched.kind
    {
        saved.push(json!({"at": next.started, "text": text}));
        write(path, &saved);
    }
    next.items[0] = switched;
}

pub fn counting(turns: &[Turn]) -> bool {
    let recent = turns.iter().rev().take(2);
    recent
        .flat_map(|t| &t.items)
        .any(|i| matches!(&i.kind, Kind::Notice { text, .. } if parse(text).is_some()))
}

const NEAR_MS: u64 = 30_000;

fn kept(session: &str) -> Option<(PathBuf, Vec<Value>)> {
    if session.contains(['/', '\\', '.']) {
        return None;
    }
    let path = crate::data_dir()
        .join("limits")
        .join(format!("{session}.json"));
    let saved = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    Some((path, saved.unwrap_or_default()))
}

fn said(turn: &Turn) -> Option<&String> {
    turn.items.iter().find_map(|i| match &i.kind {
        Kind::Notice { text, .. } if parse(text).is_some() => Some(text),
        _ => None,
    })
}

pub fn note(turns: &mut [Turn], provider: &str) {
    if let Some(turn) = turns.last_mut()
        && let Some(limit) = turn.items.last().and_then(|i| match &i.kind {
            Kind::Notice { text, .. } => parse(text),
            _ => None,
        })
    {
        turn.limited = Some(Hit {
            provider: provider.to_string(),
            back: model::now() / 1000 + limit.secs,
        });
    }
}

pub fn moved(session: Option<&str>, turn: &Turn) {
    if let Some((path, mut saved)) = session.and_then(kept)
        && let Some(moved) = &turn.moved
    {
        saved.push(json!({"at": turn.started, "moved": moved.said, "cold": moved.cold}));
        write(path, &saved);
    }
}

pub fn remember(session: Option<&str>, turns: &[Turn]) {
    let Some((path, mut saved)) = session.and_then(kept) else {
        return;
    };
    let Some((turn, text)) = turns.iter().rev().take(2).find_map(|t| Some((t, said(t)?))) else {
        return;
    };
    let duration = turn
        .duration
        .unwrap_or_else(|| model::now().saturating_sub(turn.started));
    saved.retain(|row| row["at"] != turn.started || row["moved"].is_string());
    let mut row = json!({"at": turn.started, "duration": duration, "text": text});
    if let Some(hit) = &turn.limited {
        row["provider"] = json!(hit.provider);
        row["back"] = json!(hit.back);
    }
    saved.push(row);
    write(path, &saved);
}

fn write(path: PathBuf, saved: &[Value]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(saved) {
        let _ = std::fs::write(path, bytes);
    }
}

pub fn restore(session: Option<&str>, turns: &mut [Turn]) {
    let Some((_, saved)) = session.and_then(kept) else {
        return;
    };
    for row in saved {
        if let (Some(at), Some(said)) = (row["at"].as_u64(), row["moved"].as_str()) {
            let near = turns
                .iter_mut()
                .filter(|t| t.started.abs_diff(at) < NEAR_MS)
                .min_by_key(|t| t.started.abs_diff(at));
            if let Some(turn) = near {
                turn.moved = Some(Moved {
                    said: said.to_string(),
                    cold: row["cold"].as_f64().unwrap_or_default(),
                });
            }
            continue;
        }
        let (Some(at), Some(text)) = (row["at"].as_u64(), row["text"].as_str()) else {
            continue;
        };
        let switched = text.starts_with(SWITCHED);
        let near = turns
            .iter_mut()
            .filter(|t| !switched || goes_on(t))
            .filter(|t| t.started.abs_diff(at) < NEAR_MS)
            .min_by_key(|t| t.started.abs_diff(at));
        if switched {
            if let Some(turn) = near {
                turn.items[0].kind = Kind::Notice {
                    level: Level::Info,
                    text: text.to_string(),
                };
            }
        } else if let Some(turn) = near.filter(|t| said(t).is_none()) {
            turn.duration = turn.duration.or_else(|| row["duration"].as_u64());
            turn.limited = row["back"].as_u64().map(|back| Hit {
                provider: model::text_of(&row, "provider"),
                back,
            });
            turn.push(Kind::Notice {
                level: Level::Error,
                text: text.to_string(),
            });
        }
    }
}

fn clock(at: u64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(at as i64, 0)?.with_timezone(&chrono::Local);
    let far = at.signed_duration_since(chrono::Local::now()).num_hours() >= 24;
    let shown = match far {
        true => at.format("on %b %-d at %H:%M"),
        false => at.format("at %H:%M"),
    };
    Some(shown.to_string())
}

impl Gray {
    pub fn limit_card(
        &self,
        side: usize,
        t: usize,
        i: usize,
        limit: &Limit,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let turn = &self.conv_at(side).turns[t];
        let lasted = turn.duration.unwrap_or_else(|| match turn.running {
            true => model::now().saturating_sub(turn.started),
            false => 0,
        });
        let (id, back) = match &turn.limited {
            Some(hit) => (hit.provider.as_str(), hit.back),
            None => ("", (turn.started + lasted) / 1000 + limit.secs),
        };
        let provider = self.limited(side, id, back);
        let title = match &provider.name {
            Some(name) => format!("{name} limit reached"),
            None => "Usage limit reached".into(),
        };
        let left = accounts::until(&back.into());
        let line = match (&left, clock(back)) {
            (Some(_), Some(at)) => {
                let then = match limit.carries_on {
                    true => {
                        " Gray will continue by itself then, or sooner if another account is free."
                    }
                    false => "",
                };
                format!("Back {at}.{then}")
            }
            _ => "The limit has reset.".into(),
        };
        let remains = back.saturating_sub(model::now() / 1000) as f32;
        let waited = 1. - remains / limit.secs.max(1) as f32;
        let id = |what: &str| SharedString::from(format!("limit-{what}-{side}-{t}-{i}"));
        let button = |what: &str, label: SharedString| {
            Button::new(id(what))
                .ghost()
                .small()
                .rounded(ink.round)
                .label(label)
        };
        v_flex()
            .w_full()
            .px(px(18.))
            .py(ink.gap(14.))
            .gap(ink.gap(10.))
            .rounded(ink.round)
            .bg(ink.frame)
            .text_size(ink.size(14.))
            .line_height(ink.size(22.))
            .child(
                h_flex()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .children(left.clone().map(|left| div().flex_none().child(left))),
            )
            .when(left.is_some(), |s| {
                s.child(div().relative().w_full().h(px(16.)).child(dither::gauge(
                    id("wait"),
                    waited.clamp(0., 1.),
                    Paint {
                        ends: self.ends(ink, cx),
                        unlit: ink.mute.opacity(0.22),
                        solid: !self.prefs.dithered(),
                    },
                    match ink.moves {
                        true => Moves::Follow,
                        false => Moves::Never,
                    },
                )))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_x(px(16.))
                    .gap_y(ink.gap(6.))
                    .text_color(ink.mute)
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(line)
                            .children(provider.sooner.map(|said| div().child(said))),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .mx(px(-8.))
                            .gap(px(4.))
                            .child(button("model", "Change model".into()).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.at = side;
                                    this.act(Act::Pick(Kinds::Models), window, cx)
                                },
                            )))
                            .when_some(provider.switch, |s, (from, to)| {
                                s.child(button("account", format!("Use {to}").into()).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.at = side;
                                        let what = this.picking(&from, &to);
                                        this.act(Act::Account(what), window, cx)
                                    }),
                                ))
                            })
                            .child(button("limits", "See limits".into()).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.show_limits(side, cx);
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .into_any_element()
    }
}
