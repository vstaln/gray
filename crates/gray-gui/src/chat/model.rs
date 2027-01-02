use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::http_client::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::IMAGES;
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::chat::shell::{self, Deeds, Verb};
use crate::code::git::Marks;
use crate::view::first_line;

mod steady;
mod tally;
mod tool;
mod turn;

pub use steady::Steady;
pub use tally::{Tally, files_of, rows};
use tally::{pictures_of, unlisted};
pub use tool::base;
pub(crate) use tool::compared;
use tool::{DRAFT, args_of, exit_of, partial};

const LISTED: &str = "Attached files:\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Clone)]
pub struct Picture {
    pub path: PathBuf,
    pub size: (f32, f32),
}

pub struct Tool {
    pub id: String,
    pub name: String,
    pub args: Value,
    pub output: String,
    pub exit: Option<String>,
    pub failed: bool,
    pub done: bool,
    pub elapsed_ms: Option<u64>,
    pub began: u64,
    pub tail: Vec<String>,
    pub images: Vec<Picture>,
    /// When the pictures came in while the app watched.
    pub seen: Option<Instant>,
    deeds: Option<Deeds>,
    pub draft: bool,
}

pub enum Kind {
    User {
        text: String,
        files: Vec<PathBuf>,
    },
    Thinking(String),
    Text(String),
    Tool(Tool),
    Notice {
        level: Level,
        text: String,
    },
    Card(crate::chat::command_ui::CardSpec),
    Compacted(Shrunk),
    Goal(GoalNote),
    Fresh,
    Report(Report),
    Relay {
        from: String,
        name: Option<String>,
        text: String,
        files: Vec<PathBuf>,
    },
}

fn bracketed_number(line: &str) -> Option<&str> {
    let (open, close) = match line.as_bytes().first().copied() {
        Some(b'[') => ('[', ']'),
        Some(b'(') => ('(', ')'),
        _ => return None,
    };
    let rest = line.strip_prefix(open)?;
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if after.len() == rest.len() {
        return None;
    }
    after.strip_prefix(close)?.strip_prefix(' ')
}

fn numbered(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == line.len() {
        return None;
    }
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

pub fn choice(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let bullet = ["- ", "* ", "\u{2022} "];
    if let Some(rest) = bullet.iter().find_map(|b| line.strip_prefix(b)) {
        let rest = rest.trim_start();
        return Some(
            bracketed_number(rest)
                .or_else(|| numbered(rest))
                .unwrap_or(rest),
        );
    }
    bracketed_number(line).or_else(|| numbered(line))
}

pub fn option_parts(text: &str) -> (&str, bool) {
    const TAG: &str = "(recommended)";
    let trimmed = text.trim();
    if trimmed.len() > TAG.len()
        && trimmed.is_char_boundary(TAG.len())
        && trimmed[..TAG.len()].eq_ignore_ascii_case(TAG)
    {
        let rest = trimmed[TAG.len()..].trim_start();
        if !rest.is_empty() {
            return (rest, true);
        }
    }
    if trimmed.len() > TAG.len() {
        let cut = trimmed.len() - TAG.len();
        if trimmed.is_char_boundary(cut) && trimmed[cut..].eq_ignore_ascii_case(TAG) {
            let rest = trimmed[..cut].trim_end();
            if !rest.is_empty() {
                return (rest, true);
            }
        }
    }
    (trimmed, false)
}

fn asks(line: &str) -> bool {
    let line = line.trim_end_matches(['*', '_', ' ']);
    if !line.ends_with(':') {
        return line
            .split_whitespace()
            .any(|word| word.trim_end_matches(['*', '_', '"', ')']).ends_with('?'));
    }
    let picks = [
        "answer", "choose", "choice", "choices", "decide", "decision", "option", "options", "pick",
        "prefer",
    ];
    line.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| picks.contains(&word))
}

pub struct QuestionOffer {
    pub prompt: String,
    pub choices: Vec<String>,
}

pub struct Offer {
    pub item: usize,
    pub asked: String,
    pub questions: Vec<QuestionOffer>,
}

fn offered(item: usize, text: &str) -> Option<Offer> {
    let all: Vec<&str> = text.lines().collect();
    let mut end = all.len();
    let mut questions = Vec::new();
    let mut last_prompt_end = 0usize;
    let fits = |said: &String| {
        !said.is_empty()
            && said.chars().count() <= 240
            && !said.ends_with('?')
            && !said.starts_with(['/', '!', '@', '$'])
    };
    loop {
        let mut cursor = end;
        while cursor > 0 && all[cursor - 1].trim().is_empty() {
            cursor -= 1;
        }
        let mut found = Vec::new();
        while cursor > 0 {
            let line = all[cursor - 1].trim_end();
            if line.trim().is_empty() {
                let mut peek = cursor - 1;
                while peek > 0 && all[peek - 1].trim().is_empty() {
                    peek -= 1;
                }
                if peek > 0
                    && choice(all[peek - 1].trim_end())
                        .is_some_and(|s| !s.trim_end().ends_with('?'))
                {
                    cursor = peek;
                    continue;
                }
                break;
            }
            match choice(line) {
                Some(said) if !said.trim_end().ends_with('?') => {
                    found.push(said.replace("**", "").replace('`', "").trim().to_string());
                    cursor -= 1;
                }
                _ => break,
            }
        }
        if !(2..=6).contains(&found.len()) || !found.iter().all(fits) {
            break;
        }
        while cursor > 0 && all[cursor - 1].trim().is_empty() {
            cursor -= 1;
        }
        if cursor == 0 {
            break;
        }
        let prompt_end = cursor - 1;
        let mut prompt_start = prompt_end;
        while prompt_start > 0 {
            let prev = all[prompt_start - 1].trim();
            if prev.is_empty() || choice(prev).is_some() {
                break;
            }
            prompt_start -= 1;
        }
        let prompt = all[prompt_start..=prompt_end]
            .iter()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join(" ");
        if !asks(&prompt) {
            break;
        }
        found.reverse();
        if questions.is_empty() {
            last_prompt_end = prompt_end;
        }
        questions.push(QuestionOffer {
            prompt: prompt.replace("**", "").replace('`', "").trim().to_string(),
            choices: found,
        });
        end = prompt_start;
    }
    if questions.is_empty() {
        return None;
    }
    questions.reverse();
    let asked = match questions.len() {
        1 => all[..=last_prompt_end].join("\n"),
        _ => {
            let mut keep = end;
            while keep > 0 && all[keep - 1].trim().is_empty() {
                keep -= 1;
            }
            all[..keep].join("\n")
        }
    };
    Some(Offer {
        item,
        asked,
        questions,
    })
}

pub struct Report {
    pub name: String,
    pub text: String,
    pub files: Vec<PathBuf>,
    pub failed: bool,
    pub event: bool,
    pub summary: String,
    pub took: u64,
}

impl Report {
    pub fn stopped(&self) -> bool {
        self.text.trim_start().starts_with("stopped by request")
    }
}

pub struct Item {
    pub born: Option<Instant>,
    pub kind: Kind,
    pub open: Option<bool>,
    pub whole: bool,
    pub spread: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fold {
    Hidden,
    Folded,
    Listed,
    Open,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Steps {
    pub thinking: Fold,
    pub tools: Fold,
    pub hidden: u8,
}

pub const COMMANDS: u8 = 1;
pub const READS: u8 = 2;
pub const SEARCHES: u8 = 4;
pub const EDITS: u8 = 8;
pub const OTHERS: u8 = 16;
const GLIMPSE: usize = 3;

impl Steps {
    pub fn of(self, item: &Item) -> Option<Fold> {
        match &item.kind {
            Kind::Thinking(_) => Some(self.thinking),
            Kind::Tool(tool) if tool.kinds() & !self.hidden == 0 => Some(Fold::Hidden),
            Kind::Tool(_) => Some(self.tools),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Edited {
    pub files: Vec<(String, usize, usize)>,
    pub all: bool,
}

#[derive(Default)]
pub struct Turn {
    pub items: Vec<Item>,
    pub started: u64,
    pub duration: Option<u64>,
    pub running: bool,
    pub confirmed: bool,
    pub interrupted: bool,
    pub failed: bool,
    pub open: Option<bool>,
    pub before: Option<Marks>,
    pub changed: Option<usize>,
    pub edited: Edited,
    pub compacting: bool,
    pub limited: Option<Hit>,
    pub moved: Option<Moved>,
    pub heard: u64,
    pub steady: RefCell<Steady>,
    text_sealed: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub provider: String,
    pub model: String,
    pub name: String,
    #[serde(default)]
    pub level: String,
}

impl Stop {
    pub fn tuned(&self, to: &Self) -> bool {
        (&self.provider, &self.model) == (&to.provider, &to.model) && self.level != to.level
    }

    pub fn pace(&self) -> &str {
        match self.level.as_str() {
            "" => "Standard",
            level => level,
        }
    }
}

pub struct Moved {
    pub said: String,
    pub cold: f64,
    pub path: Vec<Stop>,
}

pub struct Hit {
    pub provider: String,
    pub back: u64,
}

#[derive(Default)]
pub struct Shrunk {
    pub before: f64,
    pub after: f64,
    pub summary: String,
}

impl Shrunk {
    pub fn read(row: &Value) -> Self {
        Self {
            before: row["tokens_before"].as_f64().unwrap_or_default(),
            after: row["tokens_after"].as_f64().unwrap_or_default(),
            summary: text_of(row, "summary").trim().to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Head(usize),
    Group(usize, usize),
    Item(usize, usize),
    Foot(usize),
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

pub fn clock(at: u64) -> String {
    let local = |ms: u64| {
        chrono::DateTime::from_timestamp_millis(ms as i64).map(|t| t.with_timezone(&chrono::Local))
    };
    let Some((at, now)) = local(at).zip(local(now())) else {
        return String::new();
    };
    let same = at.date_naive() == now.date_naive();
    at.format(if same { "%H:%M" } else { "%-d %b, %H:%M" })
        .to_string()
}

pub fn took(ms: u64) -> String {
    match ms / 1000 {
        s if s < 60 => format!("{}s", s.max(1)),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

pub fn ago(at: u64) -> String {
    let minutes = now().saturating_sub(at) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        1440..43200 => format!("{}d", minutes / 1440),
        _ => format!("{}mo", minutes / 43200),
    }
}

pub fn day(at: u64) -> &'static str {
    let date = |ms: u64| {
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .map(|t| t.with_timezone(&chrono::Local).date_naive())
    };
    match date(now()).zip(date(at)).map(|(a, b)| (a - b).num_days()) {
        Some(..=0) => "Today",
        Some(1) => "Yesterday",
        Some(2..=6) => "Last 7 days",
        _ => "Older",
    }
}

pub fn text_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

const CANCELLED: &str = "cancelled by user";

impl Item {
    fn new(kind: Kind) -> Self {
        Self {
            born: Some(Instant::now()),
            kind,
            open: None,
            whole: false,
            spread: None,
        }
    }

    pub fn asks(&self) -> bool {
        matches!(
            self.kind,
            Kind::User { .. } | Kind::Report(_) | Kind::Relay { .. }
        )
    }

    fn resumed(&self) -> bool {
        matches!(&self.kind, Kind::Notice { text, .. } if is_resume(text))
    }

    fn same_notice(&self, other: &Self) -> bool {
        matches!((&self.kind, &other.kind),
            (Kind::Notice { text: a, .. }, Kind::Notice { text: b, .. }) if a == b)
    }

    fn report(&self) -> Option<&Report> {
        match &self.kind {
            Kind::Report(report) if !report.event => Some(report),
            _ => None,
        }
    }

    fn is_work(&self) -> bool {
        matches!(self.kind, Kind::Thinking(_) | Kind::Tool(_))
    }
}

#[derive(Clone)]
pub struct GoalNote {
    pub title: String,
    pub count: Option<(u32, u32)>,
    pub id: String,
}

impl GoalNote {
    pub fn read(text: &str) -> Option<Self> {
        let count = |said: &str| {
            let (done, total) = said.split_once('/')?;
            Some((done.parse().ok()?, total.parse().ok()?))
        };
        let note = |title: &str, count, id: &str| {
            Some(Self {
                title: title.trim().into(),
                count,
                id: id.into(),
            })
        };
        let text = text.trim();
        if let Some(said) = text.strip_prefix("goal \u{b7} ") {
            let (title, last) = said.rsplit_once(" \u{b7} ")?;
            return note(title, Some(count(last)?), "");
        }
        let rest = text.strip_prefix("Goal")?;
        let (head, body) = match rest.split_once('\n') {
            Some((head, body)) => (head, Some(body)),
            None => (rest, None),
        };
        let Some(body) = body else {
            let (meter, title) = head.split_once(": ")?;
            let meter = match meter {
                "" => None,
                said => Some(count(said.strip_prefix(' ')?)?),
            };
            return note(title, meter, "");
        };
        let (meter, status) = head.split_once("  ").unwrap_or((head, ""));
        let meter = match meter {
            "" => None,
            said => Some(count(said.strip_prefix(' ')?)?),
        };
        let id = status.rsplit(' ').next().unwrap_or_default();
        let rows: Vec<&str> = body.lines().map(str::trim).collect();
        match rows[..] {
            [title] if status.is_empty() => note(title, meter, ""),
            [title, "Drafting the checklist\u{2026}"] if id.starts_with("g-") => {
                note(title, meter, id)
            }
            ["Auto-continue is back on."] if id.starts_with("g-") => note("", meter, id),
            _ => None,
        }
    }

    pub fn repeat(turns: &mut Vec<Turn>, note: &Self) -> bool {
        let ends = |turn: &Turn| matches!(turn.items.last().map(|i| &i.kind), Some(Kind::Goal(_)));
        if turns.last().is_some_and(|t| t.items.is_empty())
            && turns.iter().rev().nth(1).is_some_and(ends)
        {
            turns.pop();
        }
        let last = turns.last_mut().and_then(|t| t.items.last_mut());
        match last.map(|i| &mut i.kind) {
            Some(Kind::Goal(old)) => {
                *old = note.clone();
                true
            }
            _ => false,
        }
    }
}

pub fn unmarked(text: String, files: usize) -> String {
    let mut out = text;
    for _ in 0..files {
        let Some(at) = out.find("[image: ") else {
            break;
        };
        let Some(end) = out[at..].find(']') else {
            break;
        };
        out.replace_range(at..=at + end, "");
        out = out.trim().to_string();
    }
    out
}

const LIMIT_PROMPT: &str = "Your usage limit has reset. Continue the task where you left off.";
pub const RESET: &str = "Limit reset, continuing";
pub const RESUMED: &str = "Continued by the ";
pub const SWITCHED: &str = "Limit reached, continuing with ";

pub fn is_resume(text: &str) -> bool {
    text == RESET || text.starts_with(RESUMED) || text.starts_with(SWITCHED)
}

pub fn woken(label: &str) -> Option<String> {
    let label = label.trim();
    let slug = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    match label {
        "" => None,
        "essentials" => Some(RESET.into()),
        name if name.chars().all(slug) => Some(format!("{RESUMED}{name} plugin")),
        _ => None,
    }
}

pub fn still(turns: &mut [Turn]) {
    for item in turns.iter_mut().flat_map(|turn| &mut turn.items) {
        item.born = None;
    }
}

pub fn from_history(items: &[Value]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut closed = true;
    for item in items {
        let at = item["at"].as_u64().unwrap_or_default();
        let kind = item["kind"].as_str().unwrap_or_default();
        let steering = !closed
            && turns
                .last()
                .and_then(|t| t.items.last())
                .is_some_and(|i| matches!(i.kind, Kind::Tool(_)) || i.asks());
        let opens = match kind {
            "user" | "report" | "relay" => !steering,
            "notice" => closed,
            "turn_end" => false,
            _ => turns.is_empty(),
        };
        if opens {
            turns.push(Turn::new(at));
        }
        let Some(turn) = turns.last_mut() else {
            continue;
        };
        closed = false;
        match kind {
            "user" | "report" | "relay" => {
                turn.ask(item);
                let len = turns.len();
                if len >= 2 {
                    let same = match (&turns[len - 2].items[..], &turns[len - 1].items[..]) {
                        (
                            [
                                Item {
                                    kind: Kind::Notice { text: a, .. },
                                    ..
                                },
                            ],
                            [
                                Item {
                                    kind: Kind::Notice { text: b, .. },
                                    ..
                                },
                            ],
                        ) => a == b && is_resume(a),
                        _ => false,
                    };
                    if same {
                        turns.pop();
                    }
                }
            }
            "thinking" => {
                turn.push(Kind::Thinking(text_of(item, "text").trim().to_string()));
            }
            "text" => turn.push(Kind::Text(text_of(item, "text").trim().to_string())),
            "tool" => turn.tool(item),
            "notice" => {
                let text = text_of(item, "text");
                match GoalNote::read(&text) {
                    Some(note) => {
                        if !GoalNote::repeat(&mut turns, &note)
                            && let Some(turn) = turns.last_mut()
                        {
                            turn.push(Kind::Goal(note));
                        }
                    }
                    None => turn.push(Kind::Notice {
                        level: Level::Info,
                        text: woken(&text).unwrap_or(text),
                    }),
                }
            }
            "compacted" => turn.push(Kind::Compacted(Shrunk::read(item))),
            "turn_end" => {
                turn.duration = item["duration_ms"].as_u64();
                turn.interrupted = item["interrupted"] == true;
                closed = true;
            }
            _ => {}
        }
    }
    turns
}
