use chrono::{Datelike, Days, NaiveDate, Weekday};

pub struct Rule {
    often: Often,
    step: i64,
    count: u32,
    pub until: Option<String>,
    days: Vec<(i32, Weekday)>,
    month_days: Vec<i32>,
    months: Vec<u32>,
    places: Vec<i32>,
    week: Weekday,
}

#[derive(PartialEq)]
enum Often {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

fn weekday(name: &str) -> Option<Weekday> {
    let names = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    Weekday::try_from(names.iter().position(|one| *one == name)? as u8).ok()
}

fn numbers<T: std::str::FromStr>(said: &str) -> Option<Vec<T>> {
    said.split(',').map(|n| n.trim().parse().ok()).collect()
}

fn month_days(on: NaiveDate) -> i32 {
    on.num_days_in_month().into()
}

impl Rule {
    pub fn parse(said: &str) -> Option<Self> {
        let mut rule = Self {
            often: Often::Daily,
            step: 1,
            count: 0,
            until: None,
            days: Vec::new(),
            month_days: Vec::new(),
            months: Vec::new(),
            places: Vec::new(),
            week: Weekday::Mon,
        };
        let mut often = None;
        for (name, value) in said
            .to_uppercase()
            .split(';')
            .filter_map(|part| part.split_once('='))
        {
            match name.trim() {
                "FREQ" => {
                    often = Some(match value {
                        "DAILY" => Often::Daily,
                        "WEEKLY" => Often::Weekly,
                        "MONTHLY" => Often::Monthly,
                        "YEARLY" => Often::Yearly,
                        _ => return None,
                    })
                }
                "INTERVAL" => rule.step = value.parse::<i64>().ok()?.max(1),
                "COUNT" => rule.count = value.parse().ok()?,
                "UNTIL" => rule.until = Some(value.into()),
                "BYDAY" => {
                    for day in value.split(',').map(str::trim) {
                        let (nth, name) = day.split_at_checked(day.len().checked_sub(2)?)?;
                        let nth = if nth.is_empty() { 0 } else { nth.parse().ok()? };
                        rule.days.push((nth, weekday(name)?));
                    }
                }
                "BYMONTHDAY" => rule.month_days = numbers(value)?,
                "BYMONTH" => rule.months = numbers(value)?,
                "BYSETPOS" => rule.places = numbers(value)?,
                "WKST" => rule.week = weekday(value)?,
                "BYWEEKNO" | "BYYEARDAY" | "BYHOUR" | "BYMINUTE" | "BYSECOND" => return None,
                _ => {}
            }
        }
        rule.often = often?;
        Some(rule)
    }

    fn falls(&self, first: NaiveDate, on: NaiveDate) -> bool {
        let (last, day) = (month_days(on), on.day() as i32);
        let named = |on: Weekday| self.days.iter().any(|(_, day)| *day == on);
        if !self.months.is_empty() && !self.months.contains(&on.month())
            || !self.month_days.is_empty()
                && !self
                    .month_days
                    .iter()
                    .any(|d| day == if *d > 0 { *d } else { last + 1 + d })
        {
            return false;
        }
        let months = i64::from(on.year() - first.year()) * 12 + i64::from(on.month())
            - i64::from(first.month());
        match self.often {
            Often::Daily => {
                return (on - first).num_days() % self.step == 0
                    && (self.days.is_empty() || named(on.weekday()));
            }
            Often::Weekly => {
                let start = |on: NaiveDate| on.week(self.week).first_day();
                return (start(on) - start(first)).num_days() / 7 % self.step == 0
                    && if self.days.is_empty() {
                        on.weekday() == first.weekday()
                    } else {
                        named(on.weekday())
                    };
            }
            Often::Monthly if months % self.step != 0 => return false,
            Often::Yearly
                if i64::from(on.year() - first.year()) % self.step != 0
                    || self.months.is_empty() && on.month() != first.month() =>
            {
                return false;
            }
            _ => {}
        }
        if !self.days.is_empty() {
            let (nth, back) = ((day - 1) / 7 + 1, -((last - day) / 7 + 1));
            return self
                .days
                .iter()
                .any(|(n, one)| *one == on.weekday() && (*n == 0 || *n == nth || *n == back));
        }
        !self.month_days.is_empty() || on.day() == first.day()
    }

    fn has(&self, first: NaiveDate, on: NaiveDate) -> bool {
        if !self.falls(first, on) {
            return false;
        }
        if self.places.is_empty() || matches!(self.often, Often::Daily | Often::Weekly) {
            return true;
        }
        let same: Vec<_> = (1..=on.num_days_in_month().into())
            .filter_map(|day| on.with_day(day))
            .filter(|day| self.falls(first, *day))
            .collect();
        self.places.iter().any(|place| {
            let at = if *place > 0 {
                place - 1
            } else {
                same.len() as i32 + place
            };
            usize::try_from(at).is_ok_and(|at| same.get(at) == Some(&on))
        })
    }

    pub fn days(&self, first: NaiveDate, since: NaiveDate, until: NaiveDate) -> Vec<NaiveDate> {
        let mut on = if self.count > 0 {
            first
        } else {
            first.max(since)
        };
        let (mut given, mut out) = (0, Vec::new());
        while on <= until && (self.count == 0 || given < self.count) {
            if on == first || self.has(first, on) {
                given += 1;
                if on >= since {
                    out.push(on);
                }
            }
            let Some(next) = on.checked_add_days(Days::new(1)) else {
                break;
            };
            on = next;
        }
        out
    }
}
