use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeDelta, Timelike};
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray};
use crate::art::icons::GIcon;
use crate::chat::flash;
use crate::chat::model;

#[derive(Clone, Copy)]
pub struct Nap {
    pub until: u64,
    since: u64,
}

pub type Naps = BTreeMap<String, Nap>;

pub fn read(saved: &Value) -> Naps {
    let rows = saved.as_object().into_iter().flatten();
    rows.filter_map(|(id, row)| {
        let nap = Nap {
            until: row[0].as_u64()?,
            since: row[1].as_u64()?,
        };
        Some((id.clone(), nap))
    })
    .collect()
}

pub fn written(naps: &Naps) -> Value {
    let rows = naps
        .iter()
        .map(|(id, nap)| (id.clone(), json!([nap.until, nap.since])));
    Value::Object(rows.collect())
}

fn at(day: DateTime<Local>, hour: u32) -> Option<DateTime<Local>> {
    let time = NaiveTime::from_hms_opt(hour, 0, 0)?;
    day.date_naive()
        .and_time(time)
        .and_local_timezone(Local)
        .earliest()
}

fn choices(now: DateTime<Local>) -> Vec<(&'static str, DateTime<Local>)> {
    let later = match now.hour() < 17 {
        true => at(now, 18),
        false => Some(now + TimeDelta::hours(3)).filter(|t| t.date_naive() == now.date_naive()),
    };
    let ahead = |days| now.checked_add_days(Days::new(days));
    let monday = 7 - u64::from(now.weekday().num_days_from_monday());
    [
        ("Later today", later),
        ("Tomorrow", ahead(1).and_then(|d| at(d, 9))),
        ("Next week", ahead(monday).and_then(|d| at(d, 9))),
    ]
    .into_iter()
    .filter_map(|(name, when)| Some((name, when?)))
    .collect()
}

pub fn until(ms: u64) -> String {
    let Some(when) = DateTime::from_timestamp_millis(ms as i64) else {
        return "Snoozed".into();
    };
    let (when, today) = (when.with_timezone(&Local), Local::now().date_naive());
    match (when.date_naive() - today).num_days() {
        ..=0 => when.format("Today %H:%M").to_string(),
        1 => when.format("Tomorrow %H:%M").to_string(),
        _ => when.format("%a %-d %b, %H:%M").to_string(),
    }
}

pub fn items(
    menu: PopupMenu,
    me: &WeakEntity<Gray>,
    id: &str,
    asleep: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let pick = |me: &WeakEntity<Gray>, label: String, id: &str, when: Option<u64>| {
        let (me, id) = (me.clone(), id.to_string());
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let act = Act::Snooze(id.clone(), when);
            let _ = me.update(cx, |this, cx| this.act(act, window, cx));
        })
    };
    if asleep {
        return menu.item(pick(me, "Unsnooze".into(), id, None).icon(GIcon::Clock));
    }
    let (me, id) = (me.clone(), id.to_string());
    menu.submenu_with_icon(
        Some(Icon::new(GIcon::Clock)),
        "Snooze",
        window,
        cx,
        move |menu, _, _| {
            choices(Local::now())
                .into_iter()
                .fold(menu, |menu, (name, when)| {
                    let ms = when.timestamp_millis() as u64;
                    let label = format!("{name}, {}", when.format("%a %H:%M"));
                    menu.item(pick(&me, label, &id, Some(ms)))
                })
        },
    )
}

impl Gray {
    pub fn snooze(&mut self, id: String, when: Option<u64>, cx: &mut Context<Self>) {
        match when {
            Some(until_ms) => {
                let nap = Nap {
                    until: until_ms,
                    since: model::now(),
                };
                self.archived.remove(&id);
                self.snoozed.insert(id, nap);
                flash::show(format!("Snoozed until {}", until(until_ms)), cx);
            }
            None => {
                self.snoozed.remove(&id);
                flash::show("Unsnoozed", cx);
            }
        }
        self.save_window(cx);
    }

    pub fn bring_back(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(id) = self.known(key).and_then(|c| c.session.clone()) else {
            return;
        };
        let archived = self.archived.remove(&id);
        if self.snoozed.remove(&id).is_some() || archived {
            self.save_window(cx);
        }
    }

    pub fn wake_snoozed(&mut self, cx: &mut Context<Self>) -> bool {
        let now = model::now();
        let woken: Vec<String> = self
            .snoozed
            .iter()
            .filter(|(id, nap)| {
                let mine = self.of_session(id);
                let asking = mine.is_some_and(|c| c.ask.is_some());
                let working =
                    mine.is_some_and(|c| c.running) || self.open_elsewhere(id) == Some(true);
                let spoke = self
                    .sessions
                    .iter()
                    .any(|s| s.id == **id && s.at > nap.since);
                nap.until <= now || asking || !working && spoke
            })
            .map(|(id, _)| id.clone())
            .collect();
        if woken.is_empty() {
            return false;
        }
        for id in woken {
            self.snoozed.remove(&id);
            self.unread.insert(id);
        }
        self.save_window(cx);
        self.sync(cx);
        self.keep(cx);
        true
    }
}
