use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use chrono::{Datelike, Duration, Local, NaiveDate};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Gray, Tab, reading_dir};
use crate::art::brands;
use crate::art::charts;
use crate::art::dither::{self, Moves, Paint};
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::config::settings::{nothing, section};
use crate::look::theme::{Ink, px};
use crate::models::names;
use crate::models::usage::tokens;
use crate::system::engine::query;
use crate::system::remote;
use crate::view::spinner;

const RANGES: [(&str, &str, i64); 4] = [
    ("7 days", "7", 7),
    ("30 days", "30", 30),
    ("90 days", "90", 90),
    ("All", "all", 0),
];
const BY: [(&str, &str); 2] = [("Model", "model"), ("Account", "account")];
const OUTDATED: &str = "Update Gray to see what your chats used.";
const LISTED: usize = 12;
const WEEKS: i64 = 53;
const DAYS_AS_BARS: i64 = 45;

type Seen = Rc<Cell<Bounds<Pixels>>>;

#[derive(Clone, Default)]
struct Sum {
    cost: f64,
    priced: u64,
    tokens: u64,
    cached: u64,
    input: u64,
    output: u64,
    turns: u64,
    helpers: f64,
}

struct Used {
    day: NaiveDate,
    model: String,
    provider: String,
    provider_name: String,
    account: String,
    plan: Option<bool>,
    sum: Sum,
}

#[derive(Default)]
pub struct Spend {
    of: PathBuf,
    rows: Vec<Used>,
    left: u64,
    read: bool,
    loading: bool,
    all: bool,
    trouble: Option<String>,
    bar: Option<usize>,
    day: Option<NaiveDate>,
    bars: Seen,
    year: Seen,
}

impl Sum {
    fn add(&mut self, other: &Sum) {
        self.cost += other.cost;
        self.priced += other.priced;
        self.tokens += other.tokens;
        self.cached += other.cached;
        self.input += other.input;
        self.output += other.output;
        self.turns += other.turns;
        self.helpers += other.helpers;
    }

    fn of<'a>(rows: impl IntoIterator<Item = &'a Used>) -> Self {
        let mut sum = Self::default();
        for row in rows {
            sum.add(&row.sum);
        }
        sum
    }

    fn unpriced(&self) -> bool {
        self.priced == 0 && self.cost == 0. && self.tokens > 0
    }
}

fn used(row: &Value) -> Option<Used> {
    let count = |key: &str| row[key].as_u64().unwrap_or_default();
    let (input, output) = (count("input_tokens"), count("output_tokens"));
    let cost = row["cost_usd"].as_f64();
    let all = input + output;
    Some(Used {
        day: text_of(row, "day").parse().ok()?,
        model: text_of(row, "model"),
        provider: text_of(row, "provider"),
        provider_name: text_of(row, "provider_name"),
        account: text_of(row, "account"),
        plan: row["plan"].as_bool(),
        sum: Sum {
            cost: cost.unwrap_or_default(),
            priced: if cost.is_some() { all } else { 0 },
            tokens: all,
            cached: count("cache_read_tokens"),
            input,
            output,
            turns: count("turns"),
            helpers: match row["helper"] == true {
                true => cost.unwrap_or_default(),
                false => 0.,
            },
        },
    })
}

fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn dollars(cost: f64) -> String {
    match cost {
        0. => "$0".into(),
        c if c < 0.01 => "under $0.01".into(),
        c if c < 100. => format!("${c:.2}"),
        c => format!("${}", grouped(c.round() as u64)),
    }
}

fn worth(sum: &Sum) -> String {
    match sum.unpriced() {
        true => "No price".into(),
        false => dollars(sum.cost),
    }
}

fn many(count: u64, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{} {one}s", grouped(n)),
    }
}

fn short(day: NaiveDate) -> String {
    day.format("%b %-d").to_string()
}

struct Bar {
    said: String,
    sum: Sum,
}

fn bars(rows: &[&Used], from: NaiveDate, today: NaiveDate) -> Vec<Bar> {
    let long = (today - from).num_days() + 1;
    let step = match long {
        d if d <= DAYS_AS_BARS => 1,
        ..=400 => 7,
        _ => 28,
    };
    let count = (long + step - 1) / step;
    let first = today - Duration::days(count * step - 1);
    let mut out: Vec<Bar> = (0..count)
        .map(|i| {
            let start = first + Duration::days(i * step);
            let said = match step {
                1 => start.format("%a, %b %-d").to_string(),
                _ => format!(
                    "{} to {}",
                    short(start.max(from)),
                    short(start + Duration::days(step - 1))
                ),
            };
            Bar {
                said,
                sum: Sum::default(),
            }
        })
        .collect();
    for row in rows {
        let at = (row.day - first).num_days() / step;
        if let Some(bar) = usize::try_from(at).ok().and_then(|at| out.get_mut(at)) {
            bar.sum.add(&row.sum);
        }
    }
    out
}

fn first_week(today: NaiveDate) -> NaiveDate {
    let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
    monday - Duration::days((WEEKS - 1) * 7)
}

fn shades(days: &BTreeMap<NaiveDate, Sum>) -> impl Fn(f64) -> u8 {
    let mut busy: Vec<f64> = days.values().map(|s| s.tokens as f64).collect();
    busy.retain(|t| *t > 0.);
    busy.sort_by(f64::total_cmp);
    let at = |part: usize| busy.get(busy.len() * part / 4).copied().unwrap_or(f64::MAX);
    let marks = [at(1), at(2), at(3)];
    let most = busy.last().copied().unwrap_or(f64::MAX);
    move |tokens| match tokens {
        0. => 0,
        t if t >= most => 4,
        t => 1 + marks.iter().filter(|mark| t > **mark).count() as u8,
    }
}

fn streaks(days: &BTreeMap<NaiveDate, Sum>, today: NaiveDate) -> (u64, u64) {
    let (mut best, mut run) = (0, 0);
    let mut last: Option<NaiveDate> = None;
    for day in days.iter().filter(|(_, s)| s.tokens > 0).map(|(d, _)| *d) {
        run = match last {
            Some(last) if day - last == Duration::days(1) => run + 1,
            _ => 1,
        };
        best = best.max(run);
        last = Some(day);
    }
    let going = last.is_some_and(|last| today - last <= Duration::days(1));
    (if going { run } else { 0 }, best)
}

impl Gray {
    pub fn load_spend(&mut self, cx: &mut Context<Self>) {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Spend) {
            self.spend.loading = false;
            return;
        }
        let dir = reading_dir(&self.conv().cwd);
        if self.spend.of != dir {
            self.spend = Spend {
                of: dir.clone(),
                ..Spend::default()
            };
        }
        if std::mem::replace(&mut self.spend.loading, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let from = dir.clone();
                let said = cx
                    .background_executor()
                    .spawn(async move { query(&from, &[json!({"type": "spend"})]) })
                    .await;
                let more = this.update(cx, |this, cx| {
                    if this.spend.of != dir {
                        return false;
                    }
                    let wanted = this.settings == Some(Tab::Spend);
                    let more = this.hear_spend(said) && wanted;
                    this.spend.loading = more;
                    cx.notify();
                    more
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn hear_spend(&mut self, said: Result<(Value, Vec<Value>), String>) -> bool {
        let spend = &mut self.spend;
        spend.trouble = None;
        match said {
            Err(e) => spend.trouble = Some(e),
            Ok((_, answers)) => match answers.first() {
                Some(row) if row["ok"] == true => {
                    let rows = row["rows"].as_array();
                    spend.rows = rows.into_iter().flatten().filter_map(used).collect();
                    spend.left = row["left"].as_u64().unwrap_or_default();
                    spend.read = true;
                    return spend.left > 0;
                }
                Some(row) if text_of(row, "error").starts_with("unknown") => {
                    spend.trouble = Some(OUTDATED.into());
                }
                Some(row) => spend.trouble = Some(text_of(row, "error")),
                None => spend.trouble = Some("Gray did not answer".into()),
            },
        }
        false
    }

    fn who(&self, row: &Used) -> String {
        let name = row.provider_name.split(" (").next().unwrap_or_default();
        let name = name.strip_suffix(" subscription").unwrap_or(name);
        let name = match (name.is_empty(), row.provider.is_empty()) {
            (false, _) => name.to_string(),
            (true, true) => "Not recorded".into(),
            (true, false) => row.provider.clone(),
        };
        match row.account.is_empty() {
            true => name,
            false => format!("{name}, {}", row.account),
        }
    }

    fn strokes(&self, ink: &Ink, cx: &App) -> Paint {
        Paint {
            ends: self.ends(ink, cx),
            unlit: ink.mute.opacity(0.22),
            solid: !self.prefs.dithered(),
        }
    }

    fn growing(&self, ink: &Ink) -> Moves {
        match ink.moves {
            true => Moves::Grow,
            false => Moves::Never,
        }
    }

    pub fn spend_tab(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let spend = &self.spend;
        if let Some(trouble) = &spend.trouble {
            return div()
                .py(ink.gap(28.))
                .text_color(ink.warn)
                .child(trouble.clone())
                .when(trouble == OUTDATED && !remote::far(&spend.of), |s| {
                    s.child(
                        h_flex()
                            .pt(ink.gap(12.))
                            .child(self.update_button(cx).outline()),
                    )
                });
        }
        if !spend.read {
            return h_flex()
                .py(ink.gap(28.))
                .gap(px(10.))
                .text_color(ink.mute)
                .child(spinner(ink.mute))
                .child("Reading your chats");
        }
        let today = Local::now().date_naive();
        let range = self
            .prefs
            .word(&["spend", "range"], &["30", "7", "90", "all"]);
        let long = RANGES.iter().find(|r| r.1 == range).map_or(30, |r| r.2);
        let first = spend.rows.iter().map(|r| r.day).min().unwrap_or(today);
        let from = match long {
            0 => first,
            days => today - Duration::days(days - 1),
        };
        let rows: Vec<&Used> = spend.rows.iter().filter(|r| r.day >= from).collect();
        let picks = RANGES.map(|(name, value, _)| (name, value));
        let head = h_flex()
            .pt(ink.gap(24.))
            .flex_wrap()
            .justify_between()
            .gap(px(12.))
            .child(self.options(vec!["spend", "range"], range, &picks, ink, cx))
            .when(spend.loading, |s| {
                s.child(
                    h_flex()
                        .gap(px(8.))
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(spinner(ink.mute))
                        .when(spend.left > 0, |s| {
                            s.child(format!("{} to read", many(spend.left, "more chat")))
                        }),
                )
            });
        let out = v_flex().child(head);
        if rows.is_empty() {
            return out
                .child(nothing("Nothing used in this time", ink))
                .child(self.year(today, ink, cx));
        }
        let priced = !Sum::of(rows.iter().copied()).unpriced();
        let bars = priced.then(|| self.skyline(&rows, from, today, ink, cx));
        out.child(self.total(&rows, ink))
            .children(bars)
            .child(self.counts(&rows, ink))
            .child(self.shares(&rows, ink, cx))
            .child(self.year(today, ink, cx))
    }

    fn total(&self, rows: &[&Used], ink: &Ink) -> Div {
        let sum = Sum::of(rows.iter().copied());
        if sum.unpriced() {
            return div()
                .pt(ink.gap(26.))
                .text_color(ink.text)
                .child("No cost is shown, because these models have no known price.");
        }
        let part = |plan: Option<bool>| {
            let of = rows.iter().copied().filter(|r| r.plan == plan);
            Sum::of(of).cost
        };
        let mut said = Vec::new();
        let plans = part(Some(true));
        if plans > 0. {
            said.push(format!(
                "{} of it is covered by subscriptions and was not charged per use.",
                dollars(plans)
            ));
        }
        let keys = part(Some(false));
        if keys > 0. {
            said.push(format!(
                "About {} ran on API keys. The provider's bill is the exact figure.",
                dollars(keys)
            ));
        }
        let unknown = part(None);
        if unknown > 0. {
            said.push(format!(
                "{} is from older chats that did not record how they were paid for.",
                dollars(unknown)
            ));
        }
        let unpriced = sum.tokens - sum.priced;
        if unpriced > 0 {
            said.push(format!(
                "{} tokens are left out, because their models have no known price.",
                tokens(unpriced as f64)
            ));
        }
        v_flex()
            .pt(ink.gap(26.))
            .child(
                div()
                    .text_size(ink.size(40.))
                    .line_height(ink.size(46.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(worth(&sum)),
            )
            .child(
                div()
                    .text_color(ink.text)
                    .child("Estimate of what this would cost at today's API prices"),
            )
            .children(said.into_iter().map(|line| {
                div()
                    .pt(ink.gap(2.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(line)
            }))
    }

    fn skyline(
        &self,
        rows: &[&Used],
        from: NaiveDate,
        today: NaiveDate,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let bars = bars(rows, from, today);
        let most = bars.iter().map(|b| b.sum.cost).fold(0., f64::max).max(0.01);
        let heights: Vec<f32> = bars.iter().map(|b| (b.sum.cost / most) as f32).collect();
        let count = bars.len();
        let over = self.spend.bar.filter(|i| *i < count);
        let id = format!("spend-{count}-{from}");
        let seen = self.spend.bars.clone();
        let chart = charts::skyline(
            SharedString::from(id),
            heights,
            over,
            self.strokes(ink, cx),
            ink.text,
            self.growing(ink),
            seen.clone(),
        );
        let line = match over.and_then(|i| bars.get(i)) {
            Some(bar) => h_flex()
                .justify_between()
                .child(div().text_color(ink.text).child(bar.said.clone()))
                .child(format!(
                    "{}, {} tokens, {}",
                    worth(&bar.sum),
                    tokens(bar.sum.tokens as f64),
                    many(bar.sum.turns, "turn")
                )),
            None => h_flex().justify_between().child(short(from)).child("Today"),
        };
        v_flex()
            .pt(ink.gap(22.))
            .child(
                div()
                    .id("spend-bars")
                    .relative()
                    .w_full()
                    .h(px(150.))
                    .child(chart)
                    .on_mouse_move(cx.listener(move |this, moved: &MouseMoveEvent, _, cx| {
                        let area = seen.get();
                        let along = (moved.position.x - area.origin.x) / area.size.width;
                        let at = (along * count as f32).floor().max(0.) as usize;
                        let at = Some(at.min(count.saturating_sub(1)));
                        if this.spend.bar != at {
                            this.spend.bar = at;
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|this, on: &bool, _, cx| {
                        if !on && this.spend.bar.take().is_some() {
                            cx.notify();
                        }
                    })),
            )
            .child(
                line.pt(ink.gap(8.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute),
            )
    }

    fn counts(&self, rows: &[&Used], ink: &Ink) -> Div {
        let sum = Sum::of(rows.iter().copied());
        let share = |part: f64, all: f64| match all > 0. {
            true => format!("{:.0}%", part / all * 100.),
            false => "0%".into(),
        };
        let figures = [
            (tokens(sum.input as f64), "tokens sent"),
            (share(sum.cached as f64, sum.input as f64), "from cache"),
            (tokens(sum.output as f64), "tokens written"),
            (grouped(sum.turns), "turns"),
            (share(sum.helpers, sum.cost), "of cost by subagents"),
        ];
        let shown = figures.len() - usize::from(sum.unpriced());
        h_flex()
            .pt(ink.gap(22.))
            .flex_wrap()
            .gap_x(px(36.))
            .gap_y(ink.gap(14.))
            .children(figures.into_iter().take(shown).map(|(figure, about)| {
                v_flex()
                    .child(
                        div()
                            .text_size(ink.size(17.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(figure),
                    )
                    .child(
                        div()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(about),
                    )
            }))
    }

    fn shares(&self, rows: &[&Used], ink: &Ink, cx: &mut Context<Self>) -> Div {
        let by = self.prefs.word(&["spend", "by"], &["model", "account"]);
        let mut sums: HashMap<String, (String, (Sum, &Used))> = HashMap::new();
        for row in rows {
            let (key, name) = match by {
                "account" => (self.who(row), self.who(row)),
                _ => {
                    let name = self.model_called(&row.model, &row.provider);
                    let name = name.strip_suffix(" 1M").map_or(name.clone(), String::from);
                    let name = match name.is_empty() {
                        true => "Unknown model".into(),
                        false => name,
                    };
                    (names::same_model(&name), name)
                }
            };
            let entry = sums
                .entry(key)
                .or_insert_with(|| (name.clone(), (Sum::default(), row)));
            entry.0 = name.min(std::mem::take(&mut entry.0));
            entry.1.0.add(&row.sum);
        }
        let mut list: Vec<(String, (Sum, &Used))> = sums.into_values().collect();
        list.sort_by(|(a, (x, _)), (b, (y, _))| {
            let by_cost = y.cost.total_cmp(&x.cost);
            by_cost.then(y.tokens.cmp(&x.tokens)).then(a.cmp(b))
        });
        let bare = Sum::of(rows.iter().copied()).unpriced();
        let size = |sum: &Sum| match bare {
            true => sum.tokens as f64,
            false => sum.cost,
        };
        let most = list.first().map_or(1., |(_, (s, _))| size(s).max(0.01));
        let rest = list.len().saturating_sub(LISTED);
        let all = self.spend.all;
        let listed = if all { list.len() } else { LISTED };
        let mut paint = self.strokes(ink, cx);
        paint.ends.1 = paint.ends.0;
        let lines =
            list.into_iter().take(listed).map(|(name, (sum, row))| {
                let brand = match by {
                    "account" => brands::provider(&row.provider, &row.provider_name),
                    _ => brands::model(&row.model, &name, &row.provider),
                };
                let id = format!("share-{by}-{name}");
                h_flex()
                    .min_h(ink.row(32.))
                    .gap(px(12.))
                    .child(brands::logo(brand, 15., ink))
                    .child(div().w(px(180.)).min_w(px(80.)).truncate().child(name))
                    .child(div().relative().flex_1().min_w(px(40.)).h(px(10.)).child(
                        dither::gauge(
                            SharedString::from(id),
                            (size(&sum) / most) as f32,
                            paint,
                            self.growing(ink),
                        ),
                    ))
                    .when(!bare, |s| {
                        s.child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .text_right()
                                .when(sum.priced == 0, |s| s.text_color(ink.mute))
                                .child(worth(&sum)),
                        )
                    })
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_right()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(tokens(sum.tokens as f64)),
                    )
            });
        v_flex()
            .child(
                h_flex()
                    .justify_between()
                    .items_end()
                    .child(section("Where it went", ink))
                    .child(self.options(vec!["spend", "by"], by, &BY, ink, cx)),
            )
            .children(lines)
            .when(rest > 0, |s| {
                s.child(
                    h_flex().pt(ink.gap(6.)).child(
                        h_flex()
                            .id("spend-all")
                            .h(ink.row(28.))
                            .gap(px(6.))
                            .cursor_pointer()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .hover(|s| s.text_color(ink.text))
                            .child(match all {
                                true => "Show fewer".into(),
                                false => format!("Show {rest} more"),
                            })
                            .child(
                                Icon::new(match all {
                                    true => GIcon::ChevronUp,
                                    false => GIcon::ChevronDown,
                                })
                                .size(px(13.)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.spend.all = !this.spend.all;
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    fn year(&self, today: NaiveDate, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let first = first_week(today);
        let mut days: BTreeMap<NaiveDate, Sum> = BTreeMap::new();
        for row in self.spend.rows.iter().filter(|r| r.day >= first) {
            days.entry(row.day).or_default().add(&row.sum);
        }
        let shade = shades(&days);
        let long = (today - first).num_days() + 1;
        let cells: Vec<u8> = (0..long)
            .map(|i| {
                let day = first + Duration::days(i);
                days.get(&day).map_or(0, |s| shade(s.tokens as f64))
            })
            .collect();
        let over = self.spend.day;
        let at = over.map(|day| (day - first).num_days() as usize);
        let seen = self.spend.year.clone();
        let chart = charts::year(
            "spend-year",
            cells,
            at,
            self.strokes(ink, cx),
            ink.text,
            self.growing(ink),
            seen.clone(),
        );
        let months = (0..WEEKS).filter_map(|week| {
            let monday = first + Duration::days(week * 7);
            let new = week == 0 || (monday - Duration::days(7)).month() != monday.month();
            (new && week > 0 && week < WEEKS - 2).then(|| {
                div()
                    .absolute()
                    .left(relative(week as f32 / WEEKS as f32))
                    .child(monday.format("%b").to_string())
            })
        });
        let (now, best) = streaks(&days, today);
        let bare = Sum::of(&self.spend.rows).unpriced();
        let line = match over {
            Some(day) => {
                let said = day.format("%A, %b %-d").to_string();
                let sum = days.get(&day).cloned().unwrap_or_default();
                let what = match sum.turns {
                    0 => "Nothing".into(),
                    turns => {
                        let used = tokens(sum.tokens as f64);
                        let used = format!("{used} tokens, {}", many(turns, "turn"));
                        match bare {
                            true => used,
                            false => format!("{}, {used}", worth(&sum)),
                        }
                    }
                };
                h_flex()
                    .justify_between()
                    .child(div().text_color(ink.text).child(said))
                    .child(what)
            }
            None if now == best && now > 1 => h_flex().child(format!(
                "{} in a row, your longest run yet",
                many(now, "day")
            )),
            None => h_flex()
                .justify_between()
                .child(format!("{} in a row now", many(now, "day")))
                .child(format!("Longest run: {}", many(best, "day"))),
        };
        v_flex()
            .child(section("The last year", ink))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(ink.size(20.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .children(months),
            )
            .child(
                div()
                    .id("spend-days")
                    .relative()
                    .mt(px(4.))
                    .w_full()
                    .child(chart)
                    .on_mouse_move(cx.listener(move |this, moved: &MouseMoveEvent, _, cx| {
                        let day = charts::year_cell(seen.get(), moved.position)
                            .map(|i| first + Duration::days(i as i64))
                            .filter(|day| *day <= today);
                        if this.spend.day != day {
                            this.spend.day = day;
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|this, on: &bool, _, cx| {
                        if !on && this.spend.day.take().is_some() {
                            cx.notify();
                        }
                    })),
            )
            .child(
                line.pt(ink.gap(8.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute),
            )
    }

    pub fn spend_state(&self) -> Value {
        let rows: Vec<&Used> = self.spend.rows.iter().collect();
        let sum = Sum::of(rows.iter().copied());
        json!({
            "loading": self.spend.loading,
            "left": self.spend.left,
            "rows": rows.len(),
            "cost": sum.cost,
            "tokens": sum.tokens,
            "trouble": self.spend.trouble,
        })
    }
}
