use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

const LIVE_STEPS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

pub struct Tool {
    pub id: String,
    pub name: String,
    pub args: Value,
    pub output: String,
    pub exit: Option<i64>,
    pub failed: bool,
    pub done: bool,
}

pub enum Kind {
    User { text: String, files: Vec<PathBuf> },
    Thinking(String),
    Text(String),
    Tool(Tool),
    Notice { level: Level, text: String },
    Compacted,
}

pub struct Item {
    pub kind: Kind,
    pub open: bool,
    pub at: u64,
    pub took: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Read,
    Search,
    Fetch,
    Command,
    Edit,
    Other,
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
    pub open: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Head(usize),
    Item(usize, usize),
    Foot(usize),
    Queued(usize),
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

pub fn age(at: u64) -> String {
    match now().saturating_sub(at) / 60_000 {
        0 => "now".into(),
        m if m < 60 => format!("{m}m"),
        m if m < 1440 => format!("{}h", m / 60),
        m if m < 10_080 => format!("{}d", m / 1440),
        m if m < 525_600 => format!("{}w", m / 10_080),
        m => format!("{}y", m / 525_600),
    }
}

pub fn took(ms: u64) -> String {
    match ms / 1000 {
        s if s < 60 => format!("{} s", s.max(1)),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

pub fn text_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

impl Tool {
    fn read(v: &Value) -> Self {
        Self {
            id: text_of(v, "id"),
            name: text_of(v, "name"),
            args: args_of(&v["args"]),
            output: text_of(v, "output"),
            exit: v["exit"].as_i64(),
            failed: v["is_error"].as_bool().unwrap_or(false),
            done: false,
        }
    }

    pub fn title(&self) -> String {
        let name = self.name.rsplit("__").next().unwrap_or(&self.name);
        match name {
            "bash" | "shell" => return "Run".into(),
            _ => {}
        }
        let words = name.replace(['_', '-'], " ");
        let mut chars = words.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => "Tool".into(),
        }
    }

    pub fn class(&self) -> Class {
        let name = self.name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        if has(&["bash", "shell", "exec", "command"]) {
            Class::Command
        } else if has(&["edit", "write", "patch", "replace"]) {
            Class::Edit
        } else if has(&["search", "grep", "glob", "find"]) {
            Class::Search
        } else if has(&["fetch", "web", "browser", "url"]) {
            Class::Fetch
        } else if has(&["read", "view", "list", "ls"]) {
            Class::Read
        } else {
            Class::Other
        }
    }

    pub fn verb(&self) -> String {
        let (doing, did) = match self.class() {
            Class::Command => ("Running", "Ran"),
            Class::Edit => ("Editing", "Edited"),
            Class::Search => ("Searching", "Searched"),
            Class::Fetch => ("Fetching", "Fetched"),
            Class::Read => ("Reading", "Read"),
            Class::Other => return self.title(),
        };
        if self.done { did } else { doing }.into()
    }

    pub fn label(&self) -> String {
        let subject = self.subject();
        let line = subject.lines().find(|l| !l.trim().is_empty());
        let line = line.unwrap_or_default().trim();
        match self.class() {
            Class::Command => line
                .split_whitespace()
                .take(2)
                .collect::<Vec<_>>()
                .join(" ")
                .trim_end_matches([';', '|', '&'])
                .trim_end()
                .to_string(),
            Class::Read | Class::Edit => file_name(line),
            Class::Other if line.is_empty() => self.title(),
            _ => line.to_string(),
        }
    }

    pub fn lines(&self) -> (usize, usize) {
        match self.class() {
            Class::Edit => changed(&self.args),
            _ => (0, 0),
        }
    }

    pub fn subject(&self) -> String {
        const KEYS: [&str; 9] = [
            "command",
            "path",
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

pub fn file_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

fn replaced(old: &str, new: &str) -> (usize, usize) {
    let (mut old, mut new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    old.drain(..same);
    new.drain(..same);
    let tail = old.iter().rev().zip(new.iter().rev());
    let same = tail.take_while(|(a, b)| a == b).count();
    (new.len() - same, old.len() - same)
}

fn changed(args: &Value) -> (usize, usize) {
    let add = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
    match args {
        Value::Array(list) => list.iter().map(changed).fold((0, 0), add),
        Value::Object(map) => {
            let text = |keys: &[&str]| {
                keys.iter()
                    .find_map(|k| map.get(*k).and_then(Value::as_str))
            };
            let old = text(&[
                "old_string",
                "old_text",
                "old_str",
                "oldText",
                "old",
                "search",
            ]);
            let new = text(&[
                "new_string",
                "new_text",
                "new_str",
                "newText",
                "new",
                "replace",
            ]);
            if old.is_some() || new.is_some() {
                return replaced(old.unwrap_or_default(), new.unwrap_or_default());
            }
            if let Some(body) = text(&["content", "contents"]) {
                return (body.lines().count(), 0);
            }
            if let Some(patch) = text(&["patch", "diff", "input", "patch_text"]) {
                let count = |mark: char, head: &str| {
                    patch
                        .lines()
                        .filter(|l| l.starts_with(mark) && !l.starts_with(head))
                        .count()
                };
                return (count('+', "+++"), count('-', "---"));
            }
            map.values()
                .filter(|v| v.is_array())
                .map(changed)
                .fold((0, 0), add)
        }
        _ => (0, 0),
    }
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
            kind,
            open: false,
            at: now(),
            took: None,
        }
    }

    pub fn is_work(&self) -> bool {
        matches!(self.kind, Kind::Thinking(_) | Kind::Tool(_))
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
        self.settle();
        self.items.push(Item::new(kind));
    }

    fn settle(&mut self) {
        if !self.running {
            return;
        }
        if let Some(item) = self.items.last_mut()
            && matches!(item.kind, Kind::Thinking(_))
            && item.took.is_none()
        {
            item.took = Some(now().saturating_sub(item.at));
        }
    }

    pub fn say(&mut self, delta: &str) {
        match self.items.last_mut().map(|i| &mut i.kind) {
            Some(Kind::Text(text)) => text.push_str(delta),
            _ if delta.trim().is_empty() => {}
            _ => self.push(Kind::Text(delta.trim_start().to_string())),
        }
    }

    pub fn think(&mut self, delta: &str) {
        match self.items.last_mut().map(|i| &mut i.kind) {
            Some(Kind::Thinking(text)) => text.push_str(delta),
            _ if delta.trim().is_empty() => {}
            _ => self.push(Kind::Thinking(delta.trim_start().to_string())),
        }
    }

    pub fn tool(&mut self, row: &Value) {
        let incoming = Tool::read(row);
        let done = row["type"] == "tool_result" || row["kind"] == "tool";
        let known = self
            .items
            .iter()
            .rposition(|i| matches!(&i.kind, Kind::Tool(t) if t.id == incoming.id && !t.done));
        let at = known.unwrap_or(self.items.len());
        if known.is_none() {
            self.push(Kind::Tool(incoming));
        }
        let running = self.running;
        let item = &mut self.items[at];
        let Kind::Tool(tool) = &mut item.kind else {
            return;
        };
        if !row["args"].is_null() {
            tool.args = args_of(&row["args"]);
        }
        if done {
            tool.output = text_of(row, "output");
            tool.exit = row["exit"].as_i64();
            tool.failed =
                row["is_error"].as_bool().unwrap_or(false) || tool.exit.is_some_and(|c| c != 0);
            tool.done = true;
            item.took = row["elapsed_ms"]
                .as_u64()
                .or_else(|| running.then(|| now().saturating_sub(item.at)));
            item.open = running && tool.class() == Class::Command && !tool.output.trim().is_empty();
        }
    }

    pub fn finish(&mut self, ok: bool, interrupted: bool, duration: Option<u64>) {
        self.settle();
        self.running = false;
        self.interrupted = interrupted;
        self.failed = !ok && !interrupted;
        self.duration = duration;
        for item in &mut self.items {
            item.open = false;
            if let Kind::Tool(tool) = &mut item.kind
                && !tool.done
            {
                tool.done = true;
                item.took = Some(now().saturating_sub(item.at));
            }
        }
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
            return format!("Working for {}", took(now().saturating_sub(self.started)));
        }
        let verb = if self.interrupted {
            "Stopped"
        } else if self.failed {
            "Failed"
        } else {
            "Worked"
        };
        match (self.duration, verb) {
            (Some(ms), "Worked") => format!("Worked for {}", took(ms)),
            (Some(ms), _) => format!("{verb} after {}", took(ms)),
            (None, _) => verb.into(),
        }
    }

    fn hidden(&self, i: usize) -> bool {
        let item = &self.items[i];
        if self.open || matches!(item.kind, Kind::User { .. }) {
            return false;
        }
        if self.running {
            let after = self.items[i..].iter().filter(|i| i.is_work()).count();
            return after > LIVE_STEPS;
        }
        i < self.work_end()
    }

    pub fn folded(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|i| self.items[*i].is_work() && self.hidden(*i))
            .collect()
    }

    pub fn host(&self) -> Option<usize> {
        if self.running {
            return None;
        }
        (self.work_end()..self.items.len()).find(|i| matches!(self.items[*i].kind, Kind::Text(_)))
    }

    pub fn has_work(&self) -> bool {
        self.items.iter().any(Item::is_work)
    }

    fn rows(&self, t: usize, out: &mut Vec<Row>) {
        let mut head = self.host().is_some() || self.folded().is_empty();
        for (i, item) in self.items.iter().enumerate() {
            let hidden = self.hidden(i);
            if hidden && !head && item.is_work() {
                out.push(Row::Head(t));
                head = true;
            }
            let loud = matches!(&item.kind, Kind::Notice { level, .. } if *level != Level::Info);
            if !hidden || loud {
                out.push(Row::Item(t, i));
            }
        }
        if !self.running && (self.interrupted || !self.answer().is_empty()) {
            out.push(Row::Foot(t));
        }
    }
}

pub fn rows(turns: &[Turn], queued: usize) -> Vec<Row> {
    let mut out = Vec::new();
    for (t, turn) in turns.iter().enumerate() {
        turn.rows(t, &mut out);
    }
    out.extend((0..queued).map(Row::Queued));
    out
}

pub fn files_of(v: &Value) -> Vec<PathBuf> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(PathBuf::from))
        .collect()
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
                .is_some_and(|i| matches!(i.kind, Kind::Tool(_) | Kind::User { .. }));
        let opens = match kind {
            "user" => !steering,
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
            "user" => turn.push(Kind::User {
                text: text_of(item, "text"),
                files: files_of(&item["attachments"]),
            }),
            "thinking" => {
                turn.push(Kind::Thinking(text_of(item, "text").trim().to_string()));
            }
            "text" => turn.push(Kind::Text(text_of(item, "text").trim().to_string())),
            "tool" => {
                turn.tool(item);
                if let Some(last) = turn.items.last_mut() {
                    last.open = false;
                }
            }
            "notice" => turn.push(Kind::Notice {
                level: Level::Info,
                text: text_of(item, "text"),
            }),
            "compacted" => turn.push(Kind::Compacted),
            "turn_end" => {
                turn.duration = item["duration_ms"].as_u64();
                closed = true;
            }
            _ => {}
        }
    }
    turns
}
