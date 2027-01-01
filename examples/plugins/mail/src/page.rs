use std::time::Duration;

use chrono::{DateTime, Days, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::calendar::{agenda, hours, on};
use crate::mail::{Mail, search};
use crate::store::{fresh, put, settings};

#[derive(Serialize, Deserialize, Default)]
struct Unread {
    mails: Vec<Mail>,
    count: usize,
    trouble: Option<String>,
}

fn unread() -> Unread {
    let kept = fresh("unread.json", Duration::from_secs(5 * 60));
    if let Some(kept) = kept.and_then(|kept| serde_json::from_str(&kept).ok()) {
        return kept;
    }
    let said = match search(&json!({"unread": true, "days": 7, "limit": 15})) {
        Ok((mails, count)) => Unread {
            mails,
            count,
            trouble: None,
        },
        Err(e) => Unread {
            trouble: Some(e),
            ..Unread::default()
        },
    };
    if let Ok(text) = serde_json::to_string(&said) {
        let _ = put("unread.json", &text);
    }
    said
}

fn name(from: &str) -> &str {
    let name = from
        .split('<')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('"');
    if name.is_empty() { from } else { name }
}

fn short(at: i64) -> String {
    let Some(at) = DateTime::from_timestamp(at, 0).filter(|_| at != 0) else {
        return "no date".into();
    };
    let at = at.with_timezone(&Local);
    let today = at.date_naive() == Local::now().date_naive();
    at.format(if today { "%H:%M" } else { "%a %H:%M" })
        .to_string()
}

fn warning(id: String, text: &str) -> Value {
    json!({"id": id, "title": text, "tone": "warn"})
}

pub fn page() -> Value {
    let about = settings();
    if about.mail.is_none() && about.calendars.is_empty() {
        let setup = json!({"label": "Set up", "terminal": "gray mail setup", "primary": true});
        return json!({"version": 1, "actions": [setup], "sections": [{"rows": [],
            "empty": "Connect a mailbox, a calendar or both. Gray can only read them."}]});
    }
    let mail = std::thread::spawn(move || about.mail.is_some().then(unread));
    let (mut sections, today) = (Vec::new(), Local::now().date_naive());
    if !about.calendars.is_empty() {
        let (events, bad) = agenda(today, 2).unwrap_or_else(|e| (Vec::new(), vec![e]));
        let known = bad.len() < about.calendars.len();
        for (title, day) in [("Today", today), ("Tomorrow", today + Days::new(1))] {
            let some = events
                .iter()
                .filter(|event| on(event, day))
                .take(30)
                .enumerate();
            let rows: Vec<_> = some
                .map(|(n, event)| {
                    let parts = [hours(event), event.place.clone()];
                    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
                    json!({"id": format!("{title}{n}"), "title": event.title,
                           "detail": parts.join(", ")})
                })
                .collect();
            if known {
                sections.push(json!({"title": title, "rows": rows, "empty": "Nothing planned."}));
            }
        }
        let bad = bad
            .iter()
            .enumerate()
            .map(|(n, one)| warning(format!("bad{n}"), one));
        let bad: Vec<_> = bad.collect();
        if !bad.is_empty() {
            sections.push(json!({"title": "Calendar", "rows": bad}));
        }
    }
    let mut badge = 0;
    if let Ok(Some(said)) = mail.join() {
        badge = said.count;
        let rows: Vec<_> = match &said.trouble {
            Some(trouble) => vec![warning("mail".into(), trouble)],
            None => said
                .mails
                .iter()
                .map(|mail| {
                    json!({"id": mail.id, "title": mail.subject,
                           "detail": format!("{}, {}", name(&mail.from), short(mail.at))})
                })
                .collect(),
        };
        let empty = "Nothing unread.";
        sections.push(json!({"title": "Unread this week", "rows": rows, "empty": empty}));
    }
    json!({"version": 1, "badge": badge, "sections": sections, "actions": [
        {"label": "Brief me", "draft": "Brief me on today: my events, and the unread mail that \
            needs an answer, most urgent first."},
        {"label": "Change accounts", "terminal": "gray mail setup"}]})
}
