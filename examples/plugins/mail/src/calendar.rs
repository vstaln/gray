use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{Days, Local, NaiveDate};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ics::{Calendar, Event, midnight};
use crate::mail::{WARNING, number};
use crate::store::{fresh, put, settings};
use crate::text::quote;

const AGE: Duration = Duration::from_secs(15 * 60);

pub fn fetch(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("gray-mail/0.1")
        .build()
        .into();
    let read = || {
        let mut said = agent.get(url).call()?;
        said.body_mut()
            .with_config()
            .limit(20_000_000)
            .lossy_utf8(true)
            .read_to_string()
    };
    let text = read().map_err(|e| match e {
        ureq::Error::StatusCode(code) => {
            format!("the calendar's address answered {code}. It may have been reset")
        }
        e => format!("the calendar did not answer: {e}"),
    })?;
    match text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("BEGIN:VCALENDAR")
    {
        true => Ok(text),
        false => Err("that address holds no calendar".into()),
    }
}

fn kept(url: &str) -> Result<String, String> {
    let sum = Sha256::digest(url);
    let name: String = sum[..6].iter().map(|byte| format!("{byte:02x}")).collect();
    let name = format!("calendar-{name}.ics");
    if let Some(text) = fresh(&name, AGE) {
        return Ok(text);
    }
    let text = fetch(url)?;
    put(&name, &text)?;
    Ok(text)
}

pub fn agenda(since: NaiveDate, days: u64) -> Result<(Vec<Event>, Vec<String>), String> {
    let urls = settings().calendars;
    if urls.is_empty() {
        return Err(
            "no calendar is set up. The user can run `gray mail setup` in a terminal. \
                    Never ask for its address in a chat."
                .into(),
        );
    }
    let (mut out, mut bad) = (Vec::new(), Vec::new());
    for url in &urls {
        match kept(url) {
            Ok(text) => out.extend(Calendar::parse(&text).happens(since, since + Days::new(days))),
            Err(e) => bad.push(e),
        }
    }
    if bad.len() == urls.len() {
        return Err(bad.join("; "));
    }
    out.sort_by(|a, b| (a.begin, !a.whole, &a.title).cmp(&(b.begin, !b.whole, &b.title)));
    Ok((out, bad))
}

pub fn hours(event: &Event) -> String {
    let (begin, end) = (event.begin, event.end);
    let time = if event.unplaced {
        String::new()
    } else if event.whole {
        let last = end.date_naive() - Days::new(1);
        match last <= begin.date_naive() {
            true => "all day".into(),
            false => format!(
                "all day, {} to {}",
                begin.format("%d %b"),
                last.format("%d %b")
            ),
        }
    } else if begin == end {
        begin.format("%H:%M").to_string()
    } else if begin.date_naive() == end.date_naive() {
        format!("{} to {}", begin.format("%H:%M"), end.format("%H:%M"))
    } else {
        format!(
            "{} to {}",
            begin.format("%d %b %H:%M"),
            end.format("%d %b %H:%M")
        )
    };
    let parts = [
        Some(time).filter(|time| !time.is_empty()),
        event.note.clone(),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

pub fn listing(args: &Value) -> Result<String, String> {
    let since = match args["day"].as_str().map(str::trim) {
        None | Some("" | "today") => Local::now().date_naive(),
        Some(day) => day
            .parse::<NaiveDate>()
            .map_err(|_| "give the --day as 2027-01-31")?,
    };
    let days = number(&args["days"], 1, 92) as u64;
    let (events, bad) = agenda(since, days)?;
    let mut rows = BTreeMap::<NaiveDate, Vec<String>>::new();
    for event in &events {
        let mut text = event.title.clone();
        if !event.place.is_empty() {
            text += &format!(", {}", event.place);
        }
        let on = event.begin.date_naive().max(since);
        rows.entry(on)
            .or_default()
            .push(format!("{}\n{}", hours(event), quote(&text)));
    }
    let mut out = Vec::new();
    if rows.is_empty() {
        let last = since + Days::new(days - 1);
        out.push(match days {
            1 => format!("No events on {since}."),
            _ => format!("No events from {since} to {last}."),
        });
    } else {
        out.push(WARNING.into());
    }
    for (on, some) in rows {
        out.push(format!("{}\n{}", on.format("%A %d %B %Y"), some.join("\n")));
    }
    out.extend(
        bad.iter()
            .map(|one| format!("One calendar is missing here: {one}")),
    );
    Ok(out.join("\n\n"))
}

pub fn on(event: &Event, day: NaiveDate) -> bool {
    event.begin.date_naive() <= day && (event.end > midnight(day) || event.begin >= midnight(day))
}
