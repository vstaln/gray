use std::path::{Path, PathBuf};
use std::time::Instant;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::http_client::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::IMAGES;
use crate::git::Marks;
use crate::icons::GIcon;
use crate::shell::{self, Deeds, Verb};
use crate::view::first_line;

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
    Card(crate::command_ui::CardSpec),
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

fn choice(line: &str) -> Option<&str> {
    let bullet = ["- ", "* ", "\u{2022} "];
    if let Some(rest) = bullet.iter().find_map(|b| line.strip_prefix(b)) {
        return Some(rest);
    }
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == line.len() {
        return None;
    }
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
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

pub struct Offer {
    pub item: usize,
    pub asked: String,
    pub said: Vec<String>,
}

fn offered(item: usize, text: &str) -> Option<Offer> {
    let all: Vec<&str> = text.lines().collect();
    let mut lines = all.iter().enumerate().rev();
    let mut found = Vec::new();
    let (last, asked) = loop {
        let (at, line) = lines.next()?;
        match line.trim_end() {
            "" => continue,
            line => match choice(line) {
                Some(said) => {
                    found.push(said.replace("**", "").replace('`', "").trim().to_string())
                }
                None => break (at, line),
            },
        }
    };
    let asks = asks(asked);
    let fits = |said: &String| {
        !said.is_empty()
            && said.chars().count() <= 120
            && !said.ends_with('?')
            && !said.starts_with(['/', '!', '@', '$'])
    };
    if !asks || !(2..=6).contains(&found.len()) || !found.iter().all(fits) {
        return None;
    }
    found.reverse();
    Some(Offer {
        item,
        asked: all[..=last].join("\n"),
        said: found,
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

impl Tool {
    pub fn read(v: &Value) -> Self {
        let mut tool = Self {
            id: text_of(v, "id"),
            name: text_of(v, "name"),
            args: args_of(&v["args"]),
            output: text_of(v, "output"),
            exit: exit_of(&v["exit"]),
            failed: v["is_error"] == true && !text_of(v, "output").starts_with(CANCELLED),
            done: false,
            elapsed_ms: v["elapsed_ms"].as_u64(),
            began: v["at"].as_u64().unwrap_or_else(now),
            tail: Vec::new(),
            images: pictures_of(&v["images"]),
            deeds: None,
            draft: false,
        };
        tool.deeds = tool.done_by();
        tool.tidy();
        tool
    }

    fn tidy(&mut self) {
        let wrote = self.deeds.iter().flatten();
        let mut wrote = wrote.filter(|(verb, _)| matches!(verb, Verb::Edit | Verb::Write));
        if !self.shell()
            && self.output.starts_with("@@ -")
            && wrote.next().is_some()
            && let Some(tidy) = tidied(&self.output)
        {
            self.output = tidy;
        }
    }

    pub fn title(&self) -> String {
        let name = self.name.rsplit("__").next().unwrap_or(&self.name);
        match name {
            "bash" | "shell" => return "Run".into(),
            _ => {}
        }
        if name.is_empty() {
            return "Tool".into();
        }
        crate::shell::title(name)
    }

    fn stopped(&self) -> bool {
        self.done && self.output.starts_with(CANCELLED)
    }

    pub fn said(&self) -> &str {
        let mut output = self.output.trim_matches('\n').trim_end();
        if self.stopped() {
            output = output[CANCELLED.len()..].trim_start_matches('\n');
            if output.starts_with("exit ") {
                output = output.split_once('\n').map_or("", |(_, rest)| rest);
            }
        }
        let (first, rest) = output.split_once('\n').unwrap_or((output, ""));
        let plain = !first.contains("; skipped:") && !first.contains("(showing first");
        match !self.images.is_empty() && first.starts_with("Shown: ") && plain {
            true => rest.trim_start_matches('\n'),
            false => output,
        }
    }

    pub fn shell(&self) -> bool {
        self.title() == "Run" && !self.subject().is_empty()
    }

    pub fn handoff(&self) -> Option<shell::Handoff> {
        shell::handoff(&self.subject()).filter(|_| self.shell())
    }

    fn done_by(&self) -> Option<Deeds> {
        let subject = self.subject();
        if subject.is_empty() {
            return None;
        }
        if self.shell() {
            return shell::deeds(&subject);
        }
        let name = self.name.rsplit("__").next().unwrap_or(&self.name);
        let line = subject.lines().next().unwrap_or_default().trim();
        let (verb, what) = match name.to_lowercase().as_str() {
            "edit" | "edit_file" | "multiedit" | "multi_edit" | "str_replace" | "apply_patch" => {
                (Verb::Edit, base(line))
            }
            "write" | "write_file" => (Verb::Write, base(line)),
            "read" | "read_file" | "view" => (Verb::View, base(line)),
            "ls" | "list" => (Verb::List, base(line)),
            "grep" | "glob" | "search" | "web_search" | "websearch" => {
                (Verb::Search, line.to_string())
            }
            "web_fetch" | "webfetch" | "fetch" => (Verb::Fetch, line.to_string()),
            _ => return None,
        };
        Some(vec![(verb, vec![what])])
    }

    pub fn code(&self) -> Option<shell::Code> {
        if self.shell() {
            return shell::code(&self.subject());
        }
        let deeds = self.done_by()?;
        let (verb, what) = deeds.into_iter().next()?;
        if !matches!(verb, Verb::Edit | Verb::Write) {
            return None;
        }
        let written = |args: &Value| {
            let mut keys = [
                "content",
                "Content",
                "new_string",
                "new_str",
                "Replacement",
                "patch",
            ]
            .iter();
            keys.find_map(|key| args[*key].as_str().map(str::to_string))
        };
        let text = written(&self.args).or_else(|| {
            let edits = self.args["edits"]
                .as_array()
                .or_else(|| self.args["Edits"].as_array())?;
            let all: Vec<String> = edits.iter().filter_map(written).collect();
            Some(all.join("\n\n"))
        });
        let name = what.concat();
        Some(shell::Code {
            language: shell::language(&name),
            name,
            text: text.filter(|text| !text.trim().is_empty())?,
        })
    }

    pub fn files(&self) -> Vec<String> {
        let deeds = self.deeds.iter().flatten();
        let kept = deeds.filter(|(verb, _)| matches!(verb, Verb::Edit | Verb::Write | Verb::View));
        kept.flat_map(|(_, what)| what.iter().cloned()).collect()
    }

    pub fn verb(&self) -> Option<Verb> {
        if self.stopped() {
            return None;
        }
        self.deeds.as_ref().map(|d| d[0].0)
    }

    fn kinds(&self) -> u8 {
        match &self.deeds {
            Some(deeds) => deeds.iter().fold(0, |all, (verb, _)| all | verb.kind()),
            None if self.shell() => COMMANDS,
            None => OTHERS,
        }
    }

    pub fn fault(&self) -> Option<String> {
        if self.stopped() {
            return None;
        }
        let failed = self.failed.then(|| "failed".to_string());
        self.exit.clone().or(failed)
    }

    pub fn lines(&self, hidden: u8) -> Vec<(Option<Verb>, String, String)> {
        if self.stopped() {
            return vec![(None, "Stopped".into(), first_line(&self.subject()))];
        }
        let Some(deeds) = &self.deeds else {
            let about = first_line(&self.subject());
            let title = match self.title() {
                run if run == "Run" && self.done && !self.failed && self.exit.is_none() => {
                    "Ran".into()
                }
                title => title,
            };
            return vec![(None, title, about)];
        };
        let bad = self.failed || self.exit.is_some();
        let seen = deeds.iter().filter(|(verb, _)| verb.kind() & hidden == 0);
        let seen: Vec<_> = match seen.clone().next() {
            Some(_) => seen.collect(),
            None => deeds.iter().collect(),
        };
        let lines = seen.into_iter().map(|(verb, what)| {
            let named = matches!(verb, Verb::Named(_));
            let said = match (self.done, bad) {
                _ if named => what[0].as_str(),
                (false, _) => verb.now(),
                (true, true) => verb.plain(),
                (true, false) => verb.past(),
            };
            let about = shell::listed(&what[named as usize..]);
            (Some(*verb), said.to_string(), about)
        });
        lines.collect()
    }

    pub fn glimpse(&self) -> Vec<String> {
        let looked = |verb: Verb| match verb {
            Verb::View | Verb::Search | Verb::Fetch => true,
            Verb::Named(kind) => kind != OTHERS,
            _ => false,
        };
        let looks = self.deeds.iter().flatten().all(|(verb, _)| looked(*verb));
        if !self.done || self.failed || self.exit.is_some() || self.deeds.is_none() || !looks {
            return Vec::new();
        }
        let lines = self
            .said()
            .lines()
            .filter(|l| l.contains(char::is_alphanumeric) && l.trim() != "[image]");
        lines
            .take(GLIMPSE)
            .map(|l| l.replace('\t', "    ").chars().take(200).collect())
            .collect()
    }

    pub fn patched(&self) -> bool {
        self.done && !self.failed && self.output.starts_with("@@ -")
    }

    pub fn told(&self) -> String {
        if self.patched() {
            return String::new();
        }
        match &self.args {
            _ if self.shell() => shell::without_kit(&self.subject()),
            Value::Object(map) if map.len() > 1 => laid(&self.args),
            _ => self.subject(),
        }
    }

    pub fn language(&self) -> &'static str {
        if self.patched() {
            return "diff";
        }
        match self.deeds.as_deref() {
            Some([(Verb::View, what)]) if what.len() == 1 => shell::language(&what[0]),
            _ => "",
        }
    }

    pub fn doing(&self) -> (String, String) {
        if self.draft {
            let path = ["path", "file_path"]
                .iter()
                .find_map(|key| self.args[*key].as_str());
            let what = match path {
                Some(path) => base(path),
                None if self.title() == "Run" => {
                    let script = self.subject();
                    let line = script.lines().find(|l| l.contains("<<")).unwrap_or("");
                    let to = line
                        .split_once('>')
                        .map(|(_, to)| to.trim_start_matches('>'));
                    let to = to.and_then(|to| to.split_whitespace().next()).map(base);
                    to.unwrap_or("a command".into())
                }
                None => self.title(),
            };
            return ("Writing".into(), what);
        }
        if let Some(mut deeds) = self.deeds.clone() {
            deeds.sort_by_key(|(verb, _)| verb.kind() != COMMANDS);
            let (verb, what) = &deeds[0];
            let said = match verb {
                Verb::Named(_) => what[0].clone(),
                _ => verb.now().into(),
            };
            return (said, shell::summary(&deeds));
        }
        let subject = self.subject();
        let line = subject.lines().next().unwrap_or_default().trim();
        if self.title() != "Run" {
            return (self.title(), line.to_string());
        }
        match line {
            "" => ("Working".into(), String::new()),
            _ => ("Running".into(), line.to_string()),
        }
    }

    pub fn subject(&self) -> String {
        const KEYS: [&str; 11] = [
            "command",
            "CommandLine",
            "path",
            "Path",
            "file_path",
            "query",
            "pattern",
            "url",
            "prompt",
            "description",
            "name",
        ];
        match &self.args {
            Value::String(s) => s.clone(),
            Value::Object(map) => KEYS
                .iter()
                .find_map(|k| map.get(*k).and_then(Value::as_str))
                .or_else(|| map.values().find_map(Value::as_str))
                .unwrap_or_default()
                .to_string(),
            _ => String::new(),
        }
    }
}

fn laid(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            let rows = map.iter().map(|(key, value)| {
                let text = laid(value);
                let nested = matches!(value, Value::Array(_) | Value::Object(_));
                match nested || text.contains('\n') {
                    true => format!("{key}:\n{text}"),
                    false => format!("{key}: {text}"),
                }
            });
            rows.collect::<Vec<_>>().join("\n")
        }
        Value::Array(all) => {
            let gap = match all.iter().any(Value::is_object) {
                true => "\n\n",
                false => "\n",
            };
            all.iter().map(laid).collect::<Vec<_>>().join(gap)
        }
        _ => value.to_string(),
    }
}

const AROUND: usize = 3;
const COMPARED: usize = 4_000_000;

pub(crate) fn compared<'a>(old: &[&'a str], new: &[&'a str], rows: &mut Vec<(char, &'a str)>) {
    let Some(wide) = new.len().checked_add(1) else {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    };
    let Some(cells) = old.len().checked_add(1).and_then(|h| h.checked_mul(wide)) else {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    };
    if old.is_empty() || new.is_empty() || cells > COMPARED {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    }
    let mut same = vec![0u32; cells];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            same[a * wide + b] = match old[a] == new[b] {
                true => same[(a + 1) * wide + b + 1] + 1,
                false => same[(a + 1) * wide + b].max(same[a * wide + b + 1]),
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    while a < old.len() || b < new.len() {
        if a < old.len() && b < new.len() && old[a] == new[b] {
            rows.push((' ', old[a]));
            (a, b) = (a + 1, b + 1);
        } else if b == new.len()
            || a < old.len() && same[(a + 1) * wide + b] >= same[a * wide + b + 1]
        {
            rows.push(('-', old[a]));
            a += 1;
        } else {
            rows.push(('+', new[b]));
            b += 1;
        }
    }
}

fn starts(head: &str) -> Option<(usize, usize)> {
    let (_, rest) = head.split_once("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let first = |said: &str| said.split(',').next()?.parse().ok();
    Some((first(old)?, first(new)?))
}

fn tidied(output: &str) -> Option<String> {
    let mut lines = output.trim_end_matches('\n').split('\n').peekable();
    let mut out = Vec::new();
    while let Some(head) = lines.next() {
        let (mut from, mut to) = starts(head)?;
        let mut rows = Vec::new();
        let (mut old, mut new) = (Vec::new(), Vec::new());
        while let Some(line) = lines.next_if(|l| !l.starts_with("@@ -")) {
            let mark = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or_default();
            if mark != '+' && !new.is_empty() || mark == ' ' {
                compared(&old, &new, &mut rows);
                old.clear();
                new.clear();
            }
            match mark {
                '-' => old.push(text),
                '+' => new.push(text),
                ' ' => rows.push((' ', text)),
                _ => return None,
            }
        }
        compared(&old, &new, &mut rows);
        let changed: Vec<usize> = (0..rows.len()).filter(|n| rows[*n].0 != ' ').collect();
        let mut done = 0;
        for group in changed.chunk_by(|a, b| b - a <= AROUND * 2 + 1) {
            let start = group[0].saturating_sub(AROUND).max(done);
            let end = (group[group.len() - 1] + AROUND + 1).min(rows.len());
            from += rows[done..start].len();
            to += rows[done..start].len();
            let part = &rows[start..end];
            let olds = part.iter().filter(|(mark, _)| *mark != '+').count();
            let news = part.iter().filter(|(mark, _)| *mark != '-').count();
            out.push(format!("@@ -{from},{olds} +{to},{news} @@"));
            out.extend(part.iter().map(|(mark, text)| format!("{mark}{text}")));
            from += olds;
            to += news;
            done = end;
        }
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

pub fn base(path: &str) -> String {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path).to_string()
}

const ANSWERS: [&str; 3] = ["no match", "files differ", "false"];

fn exit_of(v: &Value) -> Option<String> {
    let label = match v {
        Value::String(s) if s.starts_with("exit ") => s.clone(),
        Value::String(s) if !s.is_empty() => format!("exit {s}"),
        Value::Number(n) => format!("exit {n}"),
        _ => return None,
    };
    let answer = ANSWERS.iter().any(|a| label == format!("exit 1 ({a})"));
    (label != "exit 0" && !answer).then_some(label)
}

const DRAFT: usize = 8;

fn partial(json: &str, key: &str) -> Option<String> {
    let (_, rest) = json.split_once(&format!("\"{key}\""))?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => {}
                Some('u') => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                }
                Some(other) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    Some(out)
}

fn args_of(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        _ => v.clone(),
    }
}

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

impl Turn {
    pub fn new(started: u64) -> Self {
        Self {
            started,
            ..Self::default()
        }
    }

    pub fn push(&mut self, kind: Kind) {
        self.items.push(Item::new(kind));
    }

    pub fn woke(&mut self, prompt: &str) -> bool {
        let mut lines = prompt.lines().rev();
        let said = lines
            .find_map(|l| l.strip_prefix("[Wake] ").and_then(woken))
            .or_else(|| (prompt.trim() == LIMIT_PROMPT).then(|| RESET.into()));
        let Some(said) = said else {
            return false;
        };
        self.push(Kind::Notice {
            level: Level::Info,
            text: said,
        });
        true
    }

    pub fn ask(&mut self, item: &Value) {
        if item["kind"] == "user" && self.woke(&text_of(item, "text")) {
            return;
        }
        let files = files_of(&item["attachments"]);
        let text = text_of(item, "text");
        self.push(match item["kind"].as_str() {
            Some("relay") => Kind::Relay {
                from: text_of(item, "from"),
                name: crate::live::name(&text_of(item, "from")),
                text,
                files,
            },
            Some("report") => Kind::Report(Report {
                name: text_of(item, "name"),
                text,
                files,
                failed: item["failed"] == true,
                event: item["event"] == true,
                summary: text_of(item, "summary"),
                took: item["elapsed_ms"].as_u64().unwrap_or_default(),
            }),
            _ => {
                let (text, listed) = unlisted(text);
                let files = if files.is_empty() { listed } else { files };
                Kind::User {
                    text: unmarked(text, files.len()),
                    files,
                }
            }
        });
    }

    fn before_calls(&self) -> usize {
        let waiting = |i: &&Item| matches!(&i.kind, Kind::Tool(t) if !t.done);
        self.items.len() - self.items.iter().rev().take_while(waiting).count()
    }

    pub fn active_sidekick(&self) -> Option<bool> {
        if !self.running || !self.confirmed {
            return None;
        }
        let mut lead_tool = false;
        for item in &self.items {
            let Kind::Tool(tool) = &item.kind else {
                continue;
            };
            if tool.done || tool.draft {
                continue;
            }
            if tool.id.starts_with("call_sk::") || tool.handoff().is_some() {
                return Some(true);
            }
            lead_tool = true;
        }
        if lead_tool {
            return Some(false);
        }
        let at = self.before_calls();
        match self.items[..at].last().map(|item| &item.kind) {
            Some(Kind::Text(_)) if !self.text_sealed => Some(false),
            Some(Kind::Thinking(_)) => Some(false),
            _ => None,
        }
    }

    pub fn seal_text(&mut self) {
        self.text_sealed = true;
    }

    pub fn say(&mut self, delta: &str) {
        let at = if self.text_sealed {
            self.items.len()
        } else {
            self.before_calls()
        };
        if !self.text_sealed
            && let Some(Kind::Text(text)) = self.items[..at].last_mut().map(|i| &mut i.kind)
        {
            text.push_str(delta);
            return;
        }
        if delta.trim().is_empty() {
            return;
        }
        self.text_sealed = false;
        let said = Kind::Text(delta.trim_start().to_string());
        self.items.insert(at, Item::new(said));
    }

    pub fn think(&mut self, delta: &str) {
        let at = self.before_calls();
        match self.items[..at].last_mut().map(|i| &mut i.kind) {
            Some(Kind::Thinking(text)) => text.push_str(delta),
            _ if delta.trim().is_empty() => {}
            _ => {
                self.text_sealed = true;
                let thought = Kind::Thinking(delta.trim_start().to_string());
                self.items.insert(at, Item::new(thought));
            }
        }
    }

    pub fn tool(&mut self, row: &Value) {
        let incoming = Tool::read(row);
        let elapsed_ms = incoming.elapsed_ms;
        let done = row["type"] == "tool_result" || row["kind"] == "tool";
        if done
            || (matches!(row["type"].as_str(), Some("tool_start" | "tool_call"))
                && matches!(self.items.last().map(|i| &i.kind), Some(Kind::Text(_))))
        {
            self.text_sealed = true;
        }
        let known = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(t) if t.id == incoming.id && !t.done => Some(t),
            _ => None,
        });
        let tool = match known {
            Some(tool) => tool,
            None => {
                self.push(Kind::Tool(incoming));
                match self.items.last_mut().map(|i| &mut i.kind) {
                    Some(Kind::Tool(tool)) => tool,
                    _ => return,
                }
            }
        };
        if !row["args"].is_null() {
            if std::mem::take(&mut tool.draft) {
                tool.tail.clear();
            }
            tool.args = args_of(&row["args"]);
            tool.deeds = tool.done_by();
        }
        if row["type"] == "tool_call" {
            tool.began = now();
        }
        if done {
            tool.tail.clear();
            tool.output = text_of(row, "output");
            tool.tidy();
            tool.images = pictures_of(&row["images"]);
            tool.exit = exit_of(&row["exit"]);
            tool.failed = (row["is_error"] == true || tool.exit.is_some())
                && !tool.output.starts_with(CANCELLED);
            let live = row["type"] == "tool_result";
            tool.elapsed_ms = elapsed_ms.or_else(|| live.then(|| now().saturating_sub(tool.began)));
            tool.done = true;
        }
    }

    pub fn drafting(&mut self, row: &Value) {
        let id = text_of(row, "id");
        let tool = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(tool) if tool.id == id && !tool.done => Some(tool),
            _ => None,
        });
        let Some(tool) = tool else { return };
        let so_far = text_of(row, "args_so_far");
        let written = [
            "command",
            "CommandLine",
            "content",
            "Content",
            "new_string",
            "new_str",
            "Replacement",
            "patch",
        ]
        .iter()
        .find_map(|key| Some((*key, partial(&so_far, key)?)));
        let mut args = serde_json::Map::new();
        for key in [
            "path",
            "Path",
            "file_path",
            "Target",
            "old_string",
            "old_str",
        ] {
            if let Some(val) = partial(&so_far, key) {
                args.insert(key.into(), val.into());
            }
        }
        tool.draft = true;
        tool.tail.clear();
        if let Some((key, text)) = written {
            let mut last: Vec<String> = text
                .lines()
                .rev()
                .take(DRAFT)
                .map(|l| l.replace('\t', "    ").chars().take(200).collect())
                .collect();
            last.reverse();
            tool.tail = last;
            args.insert(key.into(), text.into());
        }
        tool.args = args.into();
        tool.deeds = tool.done_by();
    }

    pub fn printed(&mut self, row: &Value) {
        let id = text_of(row, "id");
        let tool = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(tool) if tool.id == id && !tool.done => Some(tool),
            _ => None,
        });
        if let Some(tool) = tool {
            if std::mem::take(&mut tool.draft) {
                tool.began = now();
            }
            let lines = row["lines"].as_array().into_iter().flatten();
            tool.tail = lines
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect();
        }
    }

    pub fn busy(&self) -> impl Iterator<Item = &Tool> {
        self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) if !tool.done => Some(tool),
            _ => None,
        })
    }

    pub fn silent(&self) -> Option<u64> {
        const QUIET_MS: u64 = 10_000;
        if !self.running || self.compacting || self.busy().next().is_some() {
            return None;
        }
        let since = self.heard.max(self.started);
        let quiet = now().saturating_sub(since);
        (since > 0 && quiet >= QUIET_MS).then_some(quiet)
    }

    fn drop_drafts(&mut self) {
        self.items
            .retain(|item| !matches!(&item.kind, Kind::Tool(tool) if tool.draft && !tool.done));
    }

    pub fn finish(&mut self, ok: bool, interrupted: bool, duration: Option<u64>) {
        if !interrupted {
            self.drop_drafts();
        }
        self.running = false;
        self.interrupted = interrupted;
        self.failed = !ok && !interrupted;
        self.duration = duration;
        for item in &mut self.items {
            if let Kind::Tool(tool) = &mut item.kind {
                tool.done = true;
            }
        }
    }

    pub fn broke(&self) -> bool {
        matches!(
            self.items.last().map(|i| &i.kind),
            Some(Kind::Notice {
                level: Level::Error,
                ..
            })
        )
    }

    pub fn answer(&self) -> String {
        let after = self.work_end();
        let parts: Vec<&str> = self.items[after..]
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::Text(text) => Some(text.trim()),
                _ => None,
            })
            .collect();
        parts.join("\n\n")
    }

    fn work_end(&self) -> usize {
        self.items
            .iter()
            .rposition(Item::is_work)
            .map_or(0, |i| i + 1)
    }

    pub fn headline(&self) -> String {
        if self.running {
            let (verb, subject) = self.current();
            return format!("{verb} {subject}").trim_end().to_string();
        }
        let verb = if self.interrupted {
            "Stopped"
        } else if self.failed {
            "Failed"
        } else if self.only_thought() {
            "Thought"
        } else {
            "Worked"
        };
        match (self.duration, verb) {
            (Some(ms), "Worked" | "Thought") => format!("{verb} for {}", took(ms)),
            (Some(ms), _) => format!("{verb} after {}", took(ms)),
            (None, _) => verb.into(),
        }
    }

    pub fn current(&self) -> (String, String) {
        if self.compacting {
            return ("Compacting context".into(), String::new());
        }
        let mut busy = self.busy();
        if let Some(tool) = busy.next() {
            let (verb, what) = tool.doing();
            return match busy.count() {
                _ if what.is_empty() => (verb, what),
                0 => (verb, what),
                more => (verb, format!("{what} and {more} more")),
            };
        }
        match self.items.last().map(|i| &i.kind) {
            Some(Kind::Thinking(_)) => ("Thinking".into(), String::new()),
            Some(Kind::Text(_)) => ("Writing".into(), String::new()),
            _ => ("Working".into(), String::new()),
        }
    }

    pub fn last_step(&self) -> Option<&Tool> {
        self.items.iter().rev().find_map(|i| match &i.kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        })
    }

    pub fn has_steps(&self) -> bool {
        self.items.iter().any(Item::is_work)
    }

    pub fn called(&self) -> impl Iterator<Item = String> + '_ {
        self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) => Some(tool.args.to_string()),
            _ => None,
        })
    }

    pub fn worked_in(&self, cwd: &Path) -> Vec<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let place = |path: &str| {
            let path = path.trim_matches(['"', '\'', ';', ')', '(']);
            match (path.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => cwd.join(path),
            }
        };
        let tools = self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) if !tool.failed => Some(tool),
            _ => None,
        });
        let mut found = Vec::new();
        for tool in tools {
            let name = tool.name.to_lowercase();
            if ["edit", "write", "patch"].iter().any(|w| name.contains(w)) {
                let path = tool.args["path"].as_str();
                found.extend(path.or(tool.args["file_path"].as_str()).map(place));
            }
            let Some(command) = tool.args["command"].as_str() else {
                continue;
            };
            let words: Vec<&str> = command.split_whitespace().collect();
            found.extend(
                words
                    .windows(2)
                    .filter(|w| matches!(w[0].trim_start_matches('('), "cd" | "-C" | "--cwd"))
                    .map(|w| place(w[1])),
            );
        }
        found
    }

    pub fn edits(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::Tool(tool) if !tool.failed => Some(tool),
                _ => None,
            })
            .filter(|t| {
                let name = t.name.to_lowercase();
                ["edit", "write", "patch"].iter().any(|w| name.contains(w))
            })
            .filter_map(|t| {
                t.args["path"]
                    .as_str()
                    .or_else(|| t.args["file_path"].as_str())
            })
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn changed(&self) -> usize {
        self.changed.unwrap_or_else(|| self.edits().len())
    }

    pub fn answered(&self) -> bool {
        !self.running
            && self.items[self.work_end()..]
                .iter()
                .any(|i| matches!(&i.kind, Kind::Text(text) if !text.trim().is_empty()))
    }

    pub fn prompt(&self) -> Option<String> {
        self.items.iter().find_map(|item| match &item.kind {
            Kind::User { text, files } => {
                let line = crate::view::first_line(text);
                Some(match files.len() {
                    1 if line.is_empty() => "1 file".into(),
                    n if line.is_empty() && n > 0 => format!("{n} files"),
                    _ => line,
                })
            }
            _ => None,
        })
    }

    pub fn offer(&self) -> Option<Offer> {
        let aside = |kind: &&Kind| match kind {
            Kind::Compacted(_) => true,
            Kind::Notice { level, .. } => !matches!(level, Level::Error),
            _ => false,
        };
        let mut kinds = self.items.iter().map(|item| &item.kind).enumerate().rev();
        match kinds.find(|(_, kind)| !aside(kind))? {
            (at, Kind::Text(text)) if !(self.running || self.interrupted || self.failed) => {
                offered(at, text)
            }
            _ => None,
        }
    }

    pub fn took(&self, offer: &Offer) -> bool {
        match self.items.first().map(|item| &item.kind) {
            Some(Kind::User { text, .. }) => offer.said.iter().any(|said| said == text.trim()),
            _ => false,
        }
    }

    pub fn only_thought(&self) -> bool {
        let tool = |i: &Item| matches!(i.kind, Kind::Tool(_));
        self.has_steps() && !self.items.iter().any(tool)
    }

    fn steered(&self) -> bool {
        self.items
            .iter()
            .skip_while(|i| i.asks())
            .any(|i| matches!(i.kind, Kind::User { .. }))
    }

    pub fn foldable(&self, steps: Steps) -> bool {
        !self.interrupted && self.modes(steps).any(|m| m != Fold::Hidden)
    }

    pub fn opened(&self, steps: Steps) -> bool {
        let usual = || self.failed || self.steered() || usual(&self.items, steps);
        self.foldable(steps) && self.open.unwrap_or_else(usual)
    }

    fn modes(&self, steps: Steps) -> impl Iterator<Item = Fold> + '_ {
        self.items.iter().filter_map(move |i| steps.of(i))
    }

    pub fn groups(&self, steps: Steps) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut next = true;
        for (i, item) in self.items.iter().enumerate() {
            let Some(mode) = steps.of(item) else {
                next = true;
                continue;
            };
            if mode == Fold::Hidden && !matches!(&item.kind, Kind::Tool(tool) if tool.failed) {
                continue;
            }
            match out.last_mut().filter(|_| !next) {
                Some(group) => group.push(i),
                None => out.push(vec![i]),
            }
            next = false;
        }
        out
    }

    pub fn reports(&self, i: usize) -> Vec<usize> {
        let start = i > 0 && self.items[i - 1].report().is_some();
        let run = self.items[i..].iter().take_while(|i| i.report().is_some());
        match run.count() {
            n if n > 1 && !start => (i..i + n).collect(),
            _ => Vec::new(),
        }
    }

    pub fn reported(&self, i: usize) -> bool {
        let there = |i: usize| self.items.get(i).is_some_and(|i| i.report().is_some());
        there(i) && (there(i + 1) || i > 0 && there(i - 1))
    }

    pub fn all_like(&self, i: usize, like: impl Fn(&Report) -> bool) -> bool {
        if !self.reported(i) {
            return false;
        }
        let before = (0..=i).rev();
        let first = before
            .take_while(|j| self.items[*j].report().is_some())
            .last()
            .unwrap_or(i);
        let mut run = self.reports(first).into_iter();
        run.all(|j| self.items[j].report().is_some_and(&like))
    }

    pub fn reports_said(&self, group: &[usize]) -> String {
        let all = || group.iter().filter_map(|i| self.items[*i].report());
        let stopped = all().filter(|r| r.stopped()).count();
        let failed = all().filter(|r| r.failed && !r.stopped()).count();
        let counts = [
            (group.len() - stopped - failed, "finished"),
            (failed, "failed"),
            (stopped, "stopped"),
        ];
        let said: Vec<String> = counts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, word)| match *n == group.len() {
                true => word.to_string(),
                false => format!("{n} {word}"),
            })
            .collect();
        format!("{} subagents {}", group.len(), said.join(", "))
    }

    pub fn spread(&self, group: &[usize], steps: Steps) -> bool {
        if self.items[group[0]].report().is_some() {
            let known = |i: &usize| self.items[*i].report().is_some_and(Report::stopped);
            return self.items[group[0]]
                .spread
                .unwrap_or_else(|| !group.iter().all(known));
        }
        let items = || group.iter().map(|i| &self.items[*i]);
        self.items[group[0]]
            .spread
            .unwrap_or_else(|| items().any(|i| i.open == Some(true)) || usual(items(), steps))
    }

    pub fn group(&self, i: usize, steps: Steps) -> Vec<usize> {
        let reports = self.reports(i);
        if !reports.is_empty() {
            return reports;
        }
        let groups = self.groups(steps).into_iter();
        groups.into_iter().find(|g| g[0] == i).unwrap_or_default()
    }

    pub fn finished(&self, i: usize) -> bool {
        match &self.items[i].kind {
            Kind::Tool(tool) => tool.done,
            _ => !self.running || i + 1 < self.items.len(),
        }
    }

    pub fn spent(&self, group: &[usize]) -> Option<String> {
        let mut spans: Vec<(u64, u64)> = group
            .iter()
            .filter_map(|i| match &self.items[*i].kind {
                Kind::Tool(tool) if tool.done => Some((tool.began, tool.elapsed_ms?)),
                Kind::Tool(tool) if self.running && !tool.draft => {
                    Some((tool.began, now().saturating_sub(tool.began)))
                }
                _ => None,
            })
            .map(|(began, ms)| (began, began + ms))
            .collect();
        spans.sort_unstable();
        let (mut total, mut reached) = (0, 0);
        for (from, to) in spans {
            total += to.saturating_sub(from.max(reached));
            reached = reached.max(to);
        }
        (total >= 1000).then(|| took(total))
    }

    pub fn tally(&self, group: &[usize]) -> Tally {
        let mut tally = Tally::default();
        for i in group.iter().filter(|i| self.finished(**i)) {
            match &self.items[*i].kind {
                Kind::Thinking(_) => tally.thoughts += 1,
                Kind::Tool(tool) => tally.add(tool),
                _ => {}
            }
        }
        tally
    }

    fn rows(&self, t: usize, steps: Steps, out: &mut Vec<Row>) {
        let end = self.work_end();
        let foldable = self.foldable(steps);
        let headed = !self.running && !self.interrupted && (self.failed || foldable);
        let told = self.running || !foldable || self.opened(steps);
        let groups = match told {
            true => self.groups(steps),
            false => Vec::new(),
        };
        let single = !self.running && !self.interrupted && groups.len() == 1;
        let mut groups = groups.into_iter().peekable();
        let mut head = !headed;
        let mut past = 0;
        for (i, item) in self.items.iter().enumerate() {
            let user = item.asks() || matches!(item.kind, Kind::Goal(_)) || item.resumed();
            if i < past {
                continue;
            }
            if !head && (!user || i > 0) {
                out.push(Row::Head(t));
                head = true;
            }
            if steps.of(item).is_some() {
                let Some(group) = groups.next_if(|g| g[0] == i).filter(|_| told) else {
                    continue;
                };
                let open = single || self.spread(&group, steps);
                let mut shown = group;
                shown.retain(|i| open || self.finished(*i));
                if shown.len() > 1 && !single {
                    out.push(Row::Group(t, i));
                }
                if open || shown.len() == 1 {
                    out.extend(shown.into_iter().map(|i| Row::Item(t, i)));
                }
                continue;
            }
            let reports = self.reports(i);
            if !reports.is_empty() {
                out.push(Row::Group(t, i));
                past = i + reports.len();
                if self.spread(&reports, steps) {
                    out.extend(reports.into_iter().map(|i| Row::Item(t, i)));
                }
                continue;
            }
            let shown = match &item.kind {
                Kind::User { .. }
                | Kind::Report(_)
                | Kind::Relay { .. }
                | Kind::Goal(_)
                | Kind::Card(_) => true,
                Kind::Notice { text, .. } if is_resume(text) => true,
                Kind::Notice { level, .. } if *level != Level::Info => true,
                _ => told || i >= end,
            };
            let again = item.resumed()
                && matches!(out.last(), Some(Row::Item(of, at))
                    if *of == t && self.items[*at].same_notice(item));
            if shown && !again {
                out.push(Row::Item(t, i));
            }
        }
        let noted = !self.running
            && self
                .items
                .iter()
                .all(|i| matches!(i.kind, Kind::Goal(_)) || i.resumed());
        if !noted && (!head || self.running || self.interrupted) || self.items.is_empty() {
            out.push(Row::Head(t));
        }
        if self.answered() || !self.running && (self.changed() > 0 || self.broke()) {
            out.push(Row::Foot(t));
        }
    }
}

fn usual<'a>(items: impl IntoIterator<Item = &'a Item>, steps: Steps) -> bool {
    let listed = |mode| matches!(mode, Fold::Listed | Fold::Open);
    let (mut thoughts, mut tools) = (false, false);
    for item in items {
        thoughts |= matches!(item.kind, Kind::Thinking(_));
        tools |= matches!(item.kind, Kind::Tool(_));
    }
    match tools && steps.tools != Fold::Hidden {
        true => listed(steps.tools),
        false => thoughts && listed(steps.thinking),
    }
}

#[derive(Default)]
pub struct Tally {
    thoughts: usize,
    commands: usize,
    read: usize,
    listed: usize,
    searches: usize,
    edited: usize,
    fetched: usize,
    commits: usize,
    others: usize,
    pub failed: usize,
}

impl Tally {
    fn add(&mut self, tool: &Tool) {
        self.failed += tool.failed as usize;
        let Some(deeds) = &tool.deeds else {
            match tool.shell() {
                true => self.commands += 1,
                false => self.others += 1,
            }
            return;
        };
        for (verb, what) in deeds {
            match verb {
                Verb::View => self.read += what.len(),
                Verb::List => self.listed += what.len(),
                Verb::Search => self.searches += what.len(),
                Verb::Fetch => self.fetched += what.len(),
                Verb::Edit | Verb::Write | Verb::Delete => self.edited += what.len(),
                Verb::Commit => self.commits += 1,
                Verb::Run | Verb::Wait => self.commands += 1,
                Verb::Named(SEARCHES) => self.searches += 1,
                Verb::Named(READS) => self.fetched += 1,
                Verb::Named(_) => self.others += 1,
            }
        }
    }

    pub fn parts(&self) -> Vec<(GIcon, usize, &'static str)> {
        let parts = [
            (GIcon::Effort, self.thoughts, "thought", "thoughts"),
            (GIcon::SquareTerminal, self.commands, "command", "commands"),
            (GIcon::File, self.read, "file read", "files read"),
            (GIcon::Compose, self.edited, "file edit", "file edits"),
            (GIcon::Check, self.commits, "commit", "commits"),
            (GIcon::Search, self.searches, "search", "searches"),
            (
                GIcon::ExternalLink,
                self.fetched,
                "page fetched",
                "pages fetched",
            ),
            (
                GIcon::Folder,
                self.listed,
                "folder listed",
                "folders listed",
            ),
            (GIcon::Settings, self.others, "other tool", "other tools"),
        ];
        let parts = parts.into_iter().filter(|(_, n, ..)| *n > 0);
        parts
            .map(|(icon, n, one, many)| (icon, n, if n == 1 { one } else { many }))
            .collect()
    }

    pub fn said(&self) -> String {
        let parts = self.parts().into_iter();
        let parts: Vec<String> = parts.map(|(_, n, what)| format!("{n} {what}")).collect();
        parts.join(", ")
    }
}

pub fn rows(turns: &[Turn], steps: Steps) -> Vec<Row> {
    let mut out = Vec::new();
    for (t, turn) in turns.iter().enumerate() {
        turn.rows(t, steps, &mut out);
    }
    out
}

pub fn files_of(v: &Value) -> Vec<PathBuf> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(PathBuf::from))
        .collect()
}

fn pictures_of(v: &Value) -> Vec<Picture> {
    let sized = |path: PathBuf| {
        let (w, h) = image::image_dimensions(&path).ok()?;
        let size = (w.max(1) as f32, h.max(1) as f32);
        Some(Picture { path, size })
    };
    files_of(v).into_iter().filter_map(sized).collect()
}

fn unlisted(text: String) -> (String, Vec<PathBuf>) {
    let Some((said, list)) = text.rsplit_once(LISTED) else {
        return (text, Vec::new());
    };
    if !said.is_empty() && !said.ends_with("\n\n") {
        return (text, Vec::new());
    }
    let picture = |line: &str| {
        let path = match line.starts_with("file://") {
            true => Url::parse(line).ok()?.to_file_path().ok()?,
            false => PathBuf::from(line),
        };
        let kind = path.extension()?.to_str()?.to_lowercase();
        (path.is_absolute() && IMAGES.contains(&kind.as_str())).then_some(path)
    };
    match list.lines().map(picture).collect::<Option<Vec<_>>>() {
        Some(files) if !files.is_empty() => (said.trim_end().to_string(), files),
        _ => (text, Vec::new()),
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
