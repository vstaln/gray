use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use chrono::{
    DateTime, Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc,
};

use crate::rule::Rule;
use crate::text::{line, squeeze};

type Said = (Vec<(String, String)>, String);
type Turn = (NaiveDateTime, i32, i32);
type Fields = HashMap<String, Vec<Said>>;

pub struct Event {
    pub begin: DateTime<Local>,
    pub end: DateTime<Local>,
    pub whole: bool,
    pub note: Option<String>,
    pub unplaced: bool,
    pub title: String,
    pub place: String,
}

#[derive(Default)]
struct Zone {
    shifts: Vec<Shift>,
    known: RefCell<HashMap<i32, Vec<Turn>>>,
}

struct Shift {
    start: NaiveDateTime,
    from: i32,
    to: i32,
    rule: Option<Rule>,
    more: Vec<NaiveDateTime>,
}

pub struct Calendar {
    pub events: Vec<Fields>,
    zones: HashMap<String, Zone>,
}

#[derive(Clone, PartialEq)]
enum When {
    Day(NaiveDate),
    At(NaiveDateTime, Place),
}

#[derive(Clone, PartialEq)]
enum Place {
    Here,
    Utc,
    Zone(String),
}

fn field(row: &str) -> Option<(String, Said)> {
    let mut quoted = false;
    let end = row.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (top, value) = (&row[..end], &row[end + 1..]);
    let mut options = top.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    let name = options.next()?.to_uppercase();
    let options = options.filter_map(|option| option.split_once('='));
    let options = options.map(|(key, value)| (key.to_uppercase(), value.trim_matches('"').into()));
    Some((name, (options.collect(), value.into())))
}

fn time(value: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()
}

fn shift(fields: &Fields) -> Option<Shift> {
    let first = |name: &str| fields.get(name).map(|said| said[0].1.as_str());
    let offset = |name: &str| {
        let value = first(name)?;
        let part = |at: usize| {
            value
                .get(at..at + 2)
                .map_or(Some(0), |n| n.parse::<i32>().ok())
        };
        let amount = part(1)? * 3600 + part(3)? * 60 + part(5)?;
        Some(if value.starts_with('-') {
            -amount
        } else {
            amount
        })
    };
    let to = offset("TZOFFSETTO")?;
    let more = fields.get("RDATE").into_iter().flatten();
    Some(Shift {
        start: first("DTSTART")
            .and_then(time)
            .unwrap_or(NaiveDate::MIN.into()),
        from: offset("TZOFFSETFROM").unwrap_or(to),
        to,
        rule: first("RRULE").and_then(Rule::parse),
        more: more
            .flat_map(|(_, value)| value.split(',').filter_map(time))
            .collect(),
    })
}

impl Zone {
    fn of_year(&self, year: i32) -> Vec<Turn> {
        if let Some(known) = self.known.borrow().get(&year) {
            return known.clone();
        }
        let mut out = Vec::new();
        for one in &self.shifts {
            let mut days = vec![one.start];
            days.extend(&one.more);
            if let Some(rule) = &one.rule {
                let until = rule
                    .until
                    .as_deref()
                    .and_then(|until| until.get(..4)?.parse().ok());
                let last = until.map_or(year, |until: i32| until.min(year));
                let day = |year, month, day| NaiveDate::from_ymd_opt(year, month, day);
                if let (Some(since), Some(until)) = (day(last - 1, 1, 1), day(last, 12, 31)) {
                    let found = rule.days(one.start.date(), since, until);
                    days.extend(found.iter().map(|day| day.and_time(one.start.time())));
                }
            }
            out.extend(days.into_iter().map(|at| (at, one.from, one.to)));
        }
        out.sort();
        self.known.borrow_mut().insert(year, out.clone());
        out
    }

    fn offset(&self, at: NaiveDateTime) -> i32 {
        let shifts = self.of_year(at.year());
        match shifts.iter().rev().find(|(start, ..)| *start <= at) {
            Some((start, from, to)) => {
                let skipped = TimeDelta::seconds((to - from).max(0).into());
                if at - *start < skipped { *from } else { *to }
            }
            None => shifts.first().map_or(0, |(_, from, _)| *from),
        }
    }
}

pub fn midnight(on: NaiveDate) -> DateTime<Local> {
    here(on.and_time(NaiveTime::MIN))
}

fn here(at: NaiveDateTime) -> DateTime<Local> {
    let later = |hours| {
        Local
            .from_local_datetime(&(at + TimeDelta::hours(hours)))
            .earliest()
    };
    Local
        .from_local_datetime(&at)
        .earliest()
        .or_else(|| later(1))
        .unwrap_or_else(|| Utc.from_utc_datetime(&at).into())
}

fn length(said: &str) -> TimeDelta {
    let (mut total, mut number) = (0i64, 0i64);
    for c in said.trim_start_matches(['+', '-']).chars() {
        if let Some(digit) = c.to_digit(10) {
            number = number
                .saturating_mul(10)
                .saturating_add(digit.into())
                .min(10_000_000);
            continue;
        }
        total += number
            * match c {
                'W' => 604_800,
                'D' => 86_400,
                'H' => 3600,
                'M' => 60,
                'S' => 1,
                _ => 0,
            };
        number = 0;
    }
    TimeDelta::seconds(if said.starts_with('-') { 0 } else { total })
}

fn words(event: &Fields, name: &str) -> String {
    let said = event.get(name).map_or("", |said| &said[0].1);
    let (mut out, mut slash) = (String::new(), false);
    for c in said.chars() {
        match c {
            '\\' if !slash => slash = true,
            'n' | 'N' if slash => (slash, _) = (false, out.push(' ')),
            c => (slash, _) = (false, out.push(c)),
        }
    }
    line(&squeeze(&out), 200)
}

impl Calendar {
    pub fn parse(text: &str) -> Self {
        let mut rows: Vec<String> = Vec::new();
        for row in text.lines() {
            match (row.strip_prefix([' ', '\t']), rows.last_mut()) {
                (Some(more), Some(last)) => last.push_str(more),
                _ => rows.push(row.into()),
            }
        }
        let (mut events, mut zones) = (Vec::new(), HashMap::<String, Zone>::new());
        let (mut inside, mut zone) = (Vec::<String>::new(), String::new());
        let mut now = Fields::new();
        for (name, said) in rows.iter().filter_map(|row| field(row)) {
            let kind = said.1.trim().to_uppercase();
            match name.as_str() {
                "BEGIN" => {
                    if matches!(kind.as_str(), "VEVENT" | "STANDARD" | "DAYLIGHT") {
                        now.clear();
                    }
                    inside.push(kind);
                }
                "END" => {
                    inside.pop();
                    match kind.as_str() {
                        "VEVENT" => events.push(std::mem::take(&mut now)),
                        "STANDARD" | "DAYLIGHT" => {
                            zones
                                .entry(zone.clone())
                                .or_default()
                                .shifts
                                .extend(shift(&now));
                        }
                        _ => {}
                    }
                }
                _ => match inside.last().map(String::as_str) {
                    Some("VEVENT" | "STANDARD" | "DAYLIGHT") => {
                        now.entry(name).or_default().push(said);
                    }
                    Some("VTIMEZONE") if name == "TZID" => zone = said.1,
                    _ => {}
                },
            }
        }
        zones.retain(|_, zone| !zone.shifts.is_empty());
        Self { events, zones }
    }

    fn when(&self, options: &[(String, String)], value: &str) -> Option<When> {
        let value = value.trim();
        let option = |name: &str| options.iter().find(|(key, _)| key == name).map(|(_, v)| v);
        if value.len() == 8 || option("VALUE").is_some_and(|kind| kind == "DATE") {
            let day = NaiveDate::parse_from_str(value.get(..8)?, "%Y%m%d").ok()?;
            return Some(When::Day(day));
        }
        let place = match option("TZID") {
            _ if value.ends_with('Z') => Place::Utc,
            Some(zone) if matches!(zone.as_str(), "UTC" | "Etc/UTC" | "GMT") => Place::Utc,
            Some(zone) => Place::Zone(zone.clone()),
            None => Place::Here,
        };
        Some(When::At(time(value)?, place))
    }

    fn all(&self, event: &Fields, name: &str) -> Vec<When> {
        let said = event.get(name).into_iter().flatten();
        said.flat_map(|(options, value)| value.split(',').map(move |one| (options, one)))
            .filter_map(|(options, one)| self.when(options, one))
            .collect()
    }

    fn local(&self, when: &When) -> DateTime<Local> {
        match when {
            When::Day(day) => midnight(*day),
            When::At(at, Place::Utc) => Utc.from_utc_datetime(at).into(),
            When::At(at, Place::Zone(name)) if self.zones.contains_key(name) => {
                let offset = TimeDelta::seconds(self.zones[name].offset(*at).into());
                Utc.from_utc_datetime(&(*at - offset)).into()
            }
            When::At(at, _) => here(*at),
        }
    }

    fn starts(
        &self,
        event: &Fields,
        start: &When,
        since: NaiveDate,
        until: NaiveDate,
    ) -> Option<Vec<When>> {
        let Some(said) = event.get("RRULE") else {
            return Some(vec![start.clone()]);
        };
        let rule = Rule::parse(&said[0].1)?;
        let end = match &rule.until {
            Some(end) => Some(self.when(&[], end)?),
            None => None,
        };
        let first = match start {
            When::Day(day) => *day,
            When::At(at, _) => at.date(),
        };
        let days = rule
            .days(first, since, until)
            .into_iter()
            .map(|day| match start {
                When::Day(_) => When::Day(day),
                When::At(at, place) => When::At(day.and_time(at.time()), place.clone()),
            });
        let inside = |one: &When| match (one, &end) {
            (_, None) => true,
            (When::Day(day), Some(When::Day(end))) => day <= end,
            (When::At(at, _), Some(When::Day(end))) => at.date() <= *end,
            (one, Some(end)) => self.local(one) <= self.local(end),
        };
        Some(days.filter(inside).collect())
    }

    pub fn happens(&self, since: NaiveDate, until: NaiveDate) -> Vec<Event> {
        let (from, to) = (midnight(since), midnight(until));
        let mut moved = HashMap::<String, HashSet<DateTime<Local>>>::new();
        for event in &self.events {
            for when in self.all(event, "RECURRENCE-ID") {
                moved
                    .entry(words(event, "UID"))
                    .or_default()
                    .insert(self.local(&when));
            }
        }
        let mut out = Vec::new();
        for event in &self.events {
            let Some(start) = self.all(event, "DTSTART").into_iter().next() else {
                continue;
            };
            if words(event, "STATUS") == "CANCELLED" {
                continue;
            }
            let whole = matches!(start, When::Day(_));
            let lasts = match (self.all(event, "DTEND").first(), event.get("DURATION")) {
                (Some(end), _) => (self.local(end) - self.local(&start)).max(TimeDelta::zero()),
                (None, Some(said)) => length(&said[0].1),
                (None, None) => TimeDelta::days(whole.into()),
            };
            let early = Days::new(lasts.num_days() as u64 + 2);
            let mut note = match &start {
                When::At(_, Place::Zone(zone)) if !self.zones.contains_key(zone) => Some(format!(
                    "its time zone, {}, is unknown here",
                    line(zone, 60)
                )),
                _ => None,
            };
            let mut starts = vec![start.clone()];
            let mut unplaced = false;
            if !event.contains_key("RECURRENCE-ID") {
                match self.starts(event, &start, since - early, until + Days::new(1)) {
                    Some(found) => starts = found,
                    None => {
                        let odd = "repeats in a way that can't be read here, so check the calendar";
                        (note, unplaced) = (Some(odd.into()), true);
                    }
                }
                starts.extend(self.all(event, "RDATE"));
                let mut less: HashSet<_> = self
                    .all(event, "EXDATE")
                    .iter()
                    .map(|when| self.local(when))
                    .collect();
                less.extend(moved.get(&words(event, "UID")).into_iter().flatten());
                starts.retain(|one| !less.contains(&self.local(one)));
            }
            let title = Some(words(event, "SUMMARY")).filter(|title| !title.is_empty());
            let title = title.unwrap_or_else(|| "(no title)".into());
            let mut add = |begin, end, whole, unplaced| {
                let place = words(event, "LOCATION");
                let (note, title) = (note.clone(), title.clone());
                out.push(Event {
                    begin,
                    end,
                    whole,
                    note,
                    unplaced,
                    title,
                    place,
                });
            };
            if unplaced && !starts.iter().any(|one| self.local(one) >= from) {
                add(from, from, true, true);
            }
            let mut told = HashSet::new();
            for one in &starts {
                let begin = self.local(one);
                let end = match one {
                    When::Day(day) => {
                        let days = (lasts.num_hours() + 12) / 24;
                        midnight(*day + Days::new(days.max(1) as u64))
                    }
                    When::At(..) => begin + lasts,
                };
                if begin < to && (end > from || begin >= from) && told.insert(begin) {
                    add(begin, end, whole, false);
                }
            }
        }
        out
    }
}
