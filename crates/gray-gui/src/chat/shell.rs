use std::iter::Peekable;
use std::str::Chars;

use crate::chat::model::{COMMANDS, EDITS, OTHERS, READS, SEARCHES, base};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    View,
    List,
    Search,
    Edit,
    Write,
    Delete,
    Fetch,
    Commit,
    Run,
    Wait,
    Named(u8),
}

impl Verb {
    fn words(self) -> [&'static str; 3] {
        match self {
            Verb::View => ["Read", "Reading", "Read"],
            Verb::List => ["List", "Listing", "Listed"],
            Verb::Search => ["Search for", "Searching for", "Searched for"],
            Verb::Edit => ["Edit", "Editing", "Edited"],
            Verb::Write => ["Write", "Writing", "Wrote"],
            Verb::Delete => ["Delete", "Deleting", "Deleted"],
            Verb::Fetch => ["Fetch", "Fetching", "Fetched"],
            Verb::Commit => ["Commit", "Committing", "Committed"],
            Verb::Run => ["Run", "Running", "Ran"],
            Verb::Wait => ["Wait", "Waiting", "Waited"],
            Verb::Named(_) => ["Use", "Using", "Used"],
        }
    }

    pub fn kind(self) -> u8 {
        match self {
            Verb::View | Verb::List | Verb::Fetch => READS,
            Verb::Search => SEARCHES,
            Verb::Edit | Verb::Write | Verb::Delete | Verb::Commit => EDITS,
            Verb::Run | Verb::Wait => COMMANDS,
            Verb::Named(kind) => kind,
        }
    }

    pub fn plain(self) -> &'static str {
        self.words()[0]
    }

    pub fn now(self) -> &'static str {
        self.words()[1]
    }

    pub fn past(self) -> &'static str {
        self.words()[2]
    }
}

pub type Deeds = Vec<(Verb, Vec<String>)>;

#[derive(Default)]
struct Part {
    words: Vec<String>,
    writes: Option<String>,
    piped: bool,
    body: String,
}

const IGNORED: [&str; 36] = [
    "cd", "echo", "printf", "true", "false", "pwd", "wc", "stat", "file", "date", "export", "set",
    "unset", "source", ".", "mkdir", "touch", "chmod", "test", "[", "[[", "read", "exit", "return",
    "break", "continue", "shift", "local", "trap", "which", "command", "type", "du", "df", "for",
    "case",
];
const FILTERS: [&str; 18] = [
    "head", "tail", "sed", "grep", "rg", "awk", "sort", "uniq", "wc", "cut", "tr", "cat", "nl",
    "jq", "column", "xargs", "less", "tee",
];
const LEADS: [&str; 17] = [
    "do", "then", "else", "elif", "if", "while", "until", "!", "{", "}", "time", "sudo", "nice",
    "nohup", "setsid", "env", "exec",
];
const ENDS: [&str; 4] = ["done", "fi", "esac", ";;"];

fn nested(chars: &mut Peekable<Chars>, partial: bool) -> Option<()> {
    let mut deep = 0;
    loop {
        match chars.next() {
            Some('(') => deep += 1,
            Some(')') if deep == 1 => return Some(()),
            Some(')') => deep -= 1,
            Some('\\') => {
                if chars.next().is_none() {
                    return partial.then_some(());
                }
            }
            Some(c @ ('\'' | '"')) => {
                quoted(chars, c, partial)?;
            }
            Some(_) => {}
            None => return partial.then_some(()),
        }
    }
}

fn quoted(chars: &mut Peekable<Chars>, end: char, partial: bool) -> Option<String> {
    let mut out = String::new();
    loop {
        match chars.next() {
            Some(c) if c == end => return Some(out),
            Some('$') if end == '"' && chars.peek() == Some(&'(') => {
                nested(chars, partial)?;
                out.push('…');
            }
            Some('\\') if end == '"' => match chars.next() {
                Some(next) => {
                    if !matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                        out.push('\\');
                    }
                    out.push(next);
                }
                None => return partial.then_some(out),
            },
            Some(c) => out.push(c),
            None => return partial.then_some(out),
        }
    }
}

fn target(chars: &mut Peekable<Chars>, partial: bool) -> Option<String> {
    while chars.next_if(|c| *c == ' ').is_some() {}
    let mut out = String::new();
    while let Some(&c) = chars.peek() {
        match c {
            '\'' | '"' => {
                chars.next();
                out.push_str(&quoted(chars, c, partial)?);
            }
            '(' => nested(chars, partial)?,
            '`' | ')' | '<' | '>' => break,
            ' ' | '\t' | '\n' | ';' | '|' => break,
            '&' if !out.is_empty() => break,
            _ => {
                out.push(c);
                chars.next();
            }
        }
    }
    Some(out)
}

fn body(chars: &mut Peekable<Chars>, end: &str) -> String {
    let mut out = String::new();
    loop {
        let mut line = String::new();
        let mut last = true;
        for c in chars.by_ref() {
            if c == '\n' {
                last = false;
                break;
            }
            line.push(c);
        }
        if line.trim_start_matches('\t') == end {
            return out;
        }
        out.push_str(&line);
        out.push('\n');
        if last {
            return out;
        }
    }
}

fn parts(command: &str) -> Option<Vec<Part>> {
    parts_with(command, false)
}

fn parts_with(command: &str, partial: bool) -> Option<Vec<Part>> {
    let mut out: Vec<Part> = Vec::new();
    let mut part = Part::default();
    let mut word: Option<String> = None;
    let mut bodies: Vec<(usize, String)> = Vec::new();
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let inner = quoted(&mut chars, c, partial)?;
                word.get_or_insert_default().push_str(&inner);
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some(next) => word.get_or_insert_default().push(next),
                None if partial => break,
                None => return None,
            },
            '#' if word.is_none() => while chars.next_if(|c| *c != '\n').is_some() {},
            '`' => {
                for ch in chars.by_ref() {
                    if ch == '`' {
                        break;
                    }
                }
                word.get_or_insert_default().push('…');
            }
            '$' if chars.peek() == Some(&'(') => {
                nested(&mut chars, partial)?;
                word.get_or_insert_default().push('…');
            }
            '(' if word.as_ref().is_some_and(|w| w.ends_with('=')) => {
                for ch in chars.by_ref() {
                    if ch == ')' {
                        break;
                    }
                }
            }
            '>' => {
                let from = word.take();
                let errors = from.as_deref() == Some("2");
                part.words
                    .extend(from.filter(|w| !matches!(w.as_str(), "1" | "2")));
                while chars.next_if(|c| matches!(c, '>' | '|')).is_some() {}
                let to = target(&mut chars, partial)?;
                if !errors && !to.is_empty() && !to.starts_with('&') && to != "/dev/null" {
                    part.writes = Some(to);
                }
            }
            '<' => {
                part.words.extend(word.take());
                if chars.next_if_eq(&'<').is_none() || chars.next_if_eq(&'<').is_some() {
                    target(&mut chars, partial)?;
                } else {
                    chars.next_if_eq(&'-');
                    bodies.push((out.len(), target(&mut chars, partial)?));
                }
            }
            ' ' | '\t' => part.words.extend(word.take()),
            '&' if chars.peek() == Some(&'>') => part.words.extend(word.take()),
            '\n' | ';' | '&' | '|' | '(' | ')' => {
                let twice = !matches!(c, '\n' | '(' | ')') && chars.next_if_eq(&c).is_some();
                part.words.extend(word.take());
                let piped = c == '|' && !twice;
                out.push(std::mem::replace(
                    &mut part,
                    Part {
                        piped,
                        ..Part::default()
                    },
                ));
                if c == '\n' {
                    for (at, end) in bodies.drain(..) {
                        out[at].body = body(&mut chars, &end);
                    }
                }
            }
            _ => word.get_or_insert_default().push(c),
        }
    }
    part.words.extend(word);
    out.push(part);
    Some(out)
}

fn plain(words: &[String], valued: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for word in words {
        if std::mem::take(&mut skip) {
            continue;
        }
        if word.starts_with('-') && word.len() > 1 {
            skip = valued.contains(&word.as_str());
            continue;
        }
        out.push(word.clone());
    }
    out
}

fn short(text: &str, most: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let out: String = line.chars().take(most).collect();
    match out.len() < line.len() {
        true => format!("{}…", out.trim_end()),
        false => out,
    }
}

fn flagged(words: &[String], flags: &[&str]) -> Option<String> {
    let at = words.iter().position(|w| flags.contains(&w.as_str()))?;
    words.get(at + 1).cloned()
}

fn address(url: &str) -> String {
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    let bare = bare.split(['?', '#']).next().unwrap_or(bare);
    short(bare.trim_end_matches('/'), 60)
}

fn literal(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let rest = &text[1..];
    let found = &rest[..rest.find(quote)?];
    (!found.is_empty() && !found.contains('\n')).then_some(found)
}

fn last_literal(text: &str) -> Option<&str> {
    let mut rest = text;
    let mut last = None;
    while let Some(at) = rest.find(['\'', '"']) {
        let quote = rest.as_bytes()[at] as char;
        let after = &rest[at + 1..];
        let Some(end) = after.find(quote) else {
            break;
        };
        let found = &after[..end];
        if !found.is_empty() && !found.contains('\n') {
            last = Some(found);
        }
        rest = &after[end + 1..];
    }
    last
}

fn named<'a>(script: &'a str, what: &'a str) -> Option<&'a str> {
    let what = what.trim_start();
    if let Some(found) = literal(what) {
        return Some(found);
    }
    let name = what
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .filter(|n| !n.is_empty())?;
    script.split(['\n', ';']).find_map(|line| {
        let value = line.trim().strip_prefix(name)?.trim_start();
        let value = value.strip_prefix('=')?.trim_start();
        let value = value.strip_prefix("Path(").unwrap_or(value);
        literal(value).or_else(|| last_literal(value))
    })
}

fn changes(script: &str) -> Vec<String> {
    if script.contains("subprocess")
        || script.contains("os.system")
        || script.contains("child_process")
    {
        return Vec::new();
    }
    let mut real = Vec::new();
    let mut scratch = Vec::new();
    let mut add = |raw: Option<&str>| {
        let raw = raw.unwrap_or_default();
        let path = base(raw);
        if path.is_empty() || path.contains(['{', '%']) {
            return;
        }
        let target = if raw.starts_with("/tmp/") || raw.starts_with("/var/tmp/") {
            &mut scratch
        } else {
            &mut real
        };
        if !target.contains(&path) {
            target.push(path);
        }
    };
    for (at, _) in script.match_indices("open(") {
        let args = &script[at + 5..];
        let args = &args[..args.find([')', '\n']).unwrap_or(args.len())];
        let mode = args.split_once(',').map(|(_, mode)| mode.trim());
        let mode = mode.map(|m| m.trim_start_matches("mode=").trim_matches(['\'', '"']));
        if mode.is_some_and(|m| m.starts_with(['w', 'a', 'x']) || m.starts_with("r+")) {
            add(named(script, args));
        }
    }
    for call in [".write_text(", ".write_bytes("] {
        for (at, _) in script.match_indices(call) {
            let before = &script[..at];
            let line = &before[before.rfind(['\n', ';']).map_or(0, |i| i + 1)..];
            let who = match line.rfind("Path(") {
                Some(at) => &line[at + 5..],
                None => line.trim(),
            };
            add(named(script, who));
        }
    }
    if !real.is_empty() { real } else { scratch }
}

fn range(script: &str) -> Option<String> {
    let (from, to) = script.strip_suffix('p')?.split_once(',')?;
    let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (number(from) && (number(to) || to == "$")).then(|| match to {
        "$" => format!("from line {from}"),
        _ => format!("{from}–{to}"),
    })
}

fn names(paths: &[String]) -> Vec<String> {
    paths.iter().map(|p| base(p)).collect()
}

fn span(time: &str) -> String {
    match time.parse::<u64>() {
        Ok(s) if s >= 60 && s % 60 == 0 => format!("{}m", s / 60),
        Ok(s) if s >= 60 => format!("{}m {}s", s / 60, s % 60),
        Ok(s) => format!("{s}s"),
        Err(_) => time.to_string(),
    }
}

fn call(program: &str, words: &[String]) -> String {
    let mut out = vec![base(program)];
    let mut said = 0;
    for word in words {
        if said == 3 || word.contains('\n') {
            break;
        }
        if word.starts_with('-') || word.contains('=') {
            continue;
        }
        out.push(if word.contains('/') {
            base(word)
        } else {
            word.clone()
        });
        said += 1;
    }
    short(&out.join(" "), 60)
}

fn pattern(words: &[String]) -> Option<String> {
    let valued = [
        "-A", "-B", "-C", "-m", "-g", "-t", "--glob", "--type", "-f", "-d",
    ];
    let given = flagged(words, &["-e", "--regexp"]);
    let found = given.or_else(|| plain(words, &valued).into_iter().next())?;
    let found = found.replace("\\|", "|").replace("\\b", "");
    Some(short(&found, 48))
}

fn git(words: &[String]) -> Option<(Verb, Vec<String>)> {
    let mut rest = words;
    while let Some(first) = rest.first().filter(|w| w.starts_with('-')) {
        let by = if matches!(first.as_str(), "-C" | "-c") {
            2
        } else {
            1
        };
        rest = rest.get(by..)?;
    }
    let (sub, rest) = rest.split_first()?;
    let one = |verb, what: &str| Some((verb, vec![what.to_string()]));
    match sub.as_str() {
        "add" | "rev-parse" | "config" | "fetch" | "symbolic-ref" | "merge-base" => None,
        "diff" => one(Verb::View, "changes"),
        "status" => one(Verb::View, "git status"),
        "log" | "reflog" | "shortlog" => one(Verb::View, "commit history"),
        "show" => match plain(rest, &[]).first().map(|w| w.split_once(':')) {
            Some(Some((_, path))) => Some((Verb::View, vec![base(path)])),
            _ => one(Verb::View, "a commit"),
        },
        "blame" => Some((Verb::View, names(&plain(rest, &["-L"])))),
        "branch" if plain(rest, &[]).is_empty() => one(Verb::List, "branches"),
        "worktree" if rest.first().is_some_and(|w| w == "list") => one(Verb::List, "worktrees"),
        "ls-files" => one(Verb::List, "files"),
        "grep" => Some((Verb::Search, vec![pattern(rest)?])),
        "commit" => {
            let said = flagged(rest, &["-m", "-am", "-qm", "-qam", "--message"]);
            Some((
                Verb::Commit,
                vec![said.map_or("changes".into(), |s| short(&s, 72))],
            ))
        }
        _ => Some((
            Verb::Run,
            vec![call("git", &[std::slice::from_ref(sub), rest].concat())],
        )),
    }
}

pub fn title(tool: &str) -> String {
    let words = tool.split(['_', '-', ' ']).filter(|w| !w.is_empty());
    let words = words.map(|w| match w {
        "ai" | "api" | "db" | "id" | "mcp" | "pdf" | "sql" | "ui" | "url" => w.to_uppercase(),
        _ => {
            let mut chars = w.chars();
            let first = chars.next().into_iter().flat_map(char::to_uppercase);
            first.chain(chars).collect()
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

const KIT_HANDOFF: [&str; 2] = ["kit", "handoff"];

pub struct Handoff {
    pub name: String,
    pub brief: String,
}

pub fn handoff(command: &str) -> Option<Handoff> {
    let (before, call) = command.split_once("kit handoff ")?;
    let before = before.trim_end_matches(' ');
    if !before.is_empty() && !before.ends_with([';', '&', '\n']) {
        return None;
    }
    let (name, brief) = match call.split_once('\n') {
        Some((head, rest)) if head.contains("<<") => {
            let (flags, mark) = head.split_once("<<")?;
            let mark = mark.trim_start_matches('-').trim();
            let mark = mark.trim_matches(['\'', '"']);
            let mut lines = rest.lines();
            let brief: Vec<&str> = lines.by_ref().take_while(|l| l.trim() != mark).collect();
            if lines.any(|l| l.contains("kit ")) || !flags.contains("--task") {
                return None;
            }
            let flags: Vec<String> = flags
                .split_whitespace()
                .map(|w| w.trim_matches(['\'', '"']).to_string())
                .collect();
            (flagged(&flags, &["--name"]), brief.join("\n"))
        }
        _ => {
            let parts = parts(command)?;
            let mut calls = parts
                .iter()
                .filter(|p| p.words.starts_with(&KIT_HANDOFF.map(Into::into)));
            let call = calls.next().filter(|_| calls.next().is_none())?;
            (
                flagged(&call.words, &["--name"]),
                flagged(&call.words, &["--task"])?,
            )
        }
    };
    Some(Handoff {
        name: name.unwrap_or_default(),
        brief: brief.trim().to_string(),
    })
    .filter(|h| !h.brief.is_empty())
}

fn tool_title(tool: &str) -> String {
    let known = match tool {
        "ctx_exec" => "Sandbox Command",
        "ctx_search" => "Output Search",
        "browser_shot" => "Browser Screenshot",
        "desktop_shot" => "Desktop Screenshot",
        "mcp_doctor" => "MCP Check",
        "mcp_schema" => "MCP Details",
        "narrow_delegate" | "subagent_spawn" | "subagent_run" => "Start Subagent",
        "recall" => "Search Chats",
        "secret_request" => "Ask for Secret",
        "skills_install" => "Install Skill",
        "skills_search" => "Skill Search",
        "subagent_check" | "subagent_status" => "Check Subagents",
        "subagent_message" | "subagent_steer" => "Message Subagent",
        "subagent_stop" => "Stop Subagent",
        "web_fetch" => "Web Page",
        _ => return title(tool),
    };
    known.to_string()
}

fn kit(words: &[String]) -> Option<(Verb, Vec<String>)> {
    const TOLD: [&str; 16] = [
        "--query",
        "--queries",
        "--url",
        "--name",
        "--to",
        "--target",
        "--room",
        "--agent",
        "--key",
        "--sql",
        "--command",
        "--title",
        "--id",
        "--text",
        "--prompt",
        "--op",
    ];
    let tool = match words.first() {
        Some(tool) if !tool.starts_with('-') => tool.as_str(),
        _ => return Some((Verb::Named(OTHERS), vec!["Tools".into()])),
    };
    let rest = &words[1..];
    let inner = rest.first().filter(|w| !w.starts_with('-'));
    let (name, told) = match inner {
        Some(_) if tool == "search" => ("Tool Search".into(), Some(rest.join(" "))),
        Some(inner) => {
            let own = inner.strip_prefix(&format!("{tool}_")).unwrap_or(inner);
            (title(&format!("{tool} {own}")), None)
        }
        None if tool == "handoff" => ("Sidekick".into(), None),
        None => (tool_title(tool), None),
    };
    let kind = match tool {
        "web_search" | "recall" | "ctx_search" | "skills_search" | "search" => SEARCHES,
        "web_fetch" | "browser_fetch" | "browser_shot" | "browser_pdf" => READS,
        _ => OTHERS,
    };
    let told = match rest.iter().any(|w| w == "--help") {
        true => Some("Help".into()),
        false => told.or_else(|| TOLD.iter().find_map(|flag| flagged(rest, &[*flag]))),
    };
    let told = told.map(|t| match t.contains("://") {
        true => address(&t),
        false => short(&t, 60),
    });
    let what = std::iter::once(name).chain(told.filter(|t| !t.is_empty()));
    Some((Verb::Named(kind), what.collect()))
}

fn gray(words: &[String]) -> Option<(Verb, Vec<String>)> {
    const GROUPS: [&str; 20] = [
        "bots",
        "claude-sub",
        "codex-sub",
        "comms",
        "gateway",
        "loop",
        "machines",
        "mcp",
        "memory",
        "plugin",
        "plugins",
        "remote",
        "secrets",
        "session",
        "sessions",
        "skill",
        "skills",
        "spill",
        "subagent",
        "subagents",
    ];
    let (first, rest) = words.split_first()?;
    let first = first.as_str();
    if first == "kit" {
        return kit(rest);
    }
    if !first.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut said = plain(
        rest,
        &["--scope", "--session", "--lines", "--from", "--limit"],
    );
    let worded = |w: &String| w.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    let name = match GROUPS.contains(&first) {
        _ if first == "cron" => "Schedule".into(),
        _ if first == "spill" => {
            if said
                .first()
                .is_some_and(|w| matches!(w.as_str(), "head" | "tail" | "slice" | "grep" | "help"))
            {
                said.remove(0);
            }
            "Saved Output".into()
        }
        true if said.first().is_some_and(worded) => {
            let group = match first {
                "subagents" => "subagent",
                _ => first.strip_suffix("-sub").unwrap_or(first),
            };
            tool_title(&format!("{group}_{}", said.remove(0)))
        }
        true => title(first.strip_suffix("-sub").unwrap_or(first)),
        false => match first {
            "cmd" | "commands" => "Commands".into(),
            "install" => "Install Plugin".into(),
            "read" => "Read Chat".into(),
            "resume" => "Open Chat".into(),
            "send" => "Message Chat".into(),
            "serve" => "Remote Chats".into(),
            "trust" => "Trust Folder".into(),
            "update" | "upgrade" => "Update Gray".into(),
            _ => title(first),
        },
    };
    let kind = match first {
        "spill" => SEARCHES,
        "read" => READS,
        _ => OTHERS,
    };
    let told = match rest.iter().any(|w| w == "--help" || w == "-h") {
        true => Some("Help".into()),
        false => flagged(rest, &["--name"]).or_else(|| said.into_iter().next()),
    };
    let told = told.map(|t| match t.contains('/') {
        true => base(&t),
        false => short(&t, 60),
    });
    let what = std::iter::once(name).chain(told.filter(|t| !t.is_empty()));
    Some((Verb::Named(kind), what.collect()))
}

fn deed(part: &Part) -> Option<(Verb, Vec<String>)> {
    let mut words = &part.words[..];
    while let Some(first) = words.first() {
        let set = first.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        words = match first.as_str() {
            "timeout" => words.get(1..)?,
            w if set || LEADS.contains(&w) => &words[1..],
            w if w.starts_with('-') => &words[1..],
            w if w.trim_end_matches(['s', 'm']).parse::<f64>().is_ok() => &words[1..],
            _ => break,
        };
    }
    let (program, words) = words.split_first()?;
    let whole = program.as_str();
    let program = base(whole);
    let program = program.as_str();
    if ENDS.contains(&program) || program.ends_with("()") {
        return None;
    }
    let some = |verb, what: Vec<String>| (!what.is_empty()).then_some((verb, what));
    if let Some(to) = &part.writes {
        let typed = !part.piped && matches!(program, "cat" | "echo" | "printf");
        if typed {
            return some(Verb::Write, vec![base(to)]);
        }
    }
    let inline = program == "sed"
        && words
            .iter()
            .any(|w| w.starts_with("--in-place") || w.starts_with("-i") || w == "-Ei");
    let script = match program {
        "python" | "python3" | "node" | "bun" | "perl" | "ruby" if !part.body.is_empty() => {
            Some(part.body.clone())
        }
        "python" | "python3" | "node" | "bun" | "perl" | "ruby" => {
            flagged(words, &["-c", "-e", "-ce"])
        }
        _ => None,
    };
    if let Some(script) = script {
        let edited = changes(&script);
        return match edited.is_empty() {
            false => some(Verb::Edit, edited),
            true if part.piped => None,
            true => {
                let kind = match program {
                    "python" | "python3" => "a Python script",
                    "node" | "bun" => "a JavaScript script",
                    _ => "a script",
                };
                some(Verb::Run, vec![kind.into()])
            }
        };
    }
    if part.piped && !inline {
        let quiet = FILTERS.contains(&program) || matches!(program, "python" | "python3" | "while");
        return match quiet {
            true => None,
            false => some(Verb::Run, vec![call(program, words)]),
        };
    }
    match program {
        _ if IGNORED.contains(&program) => None,
        "sleep" => some(Verb::Wait, words.iter().map(|w| span(w)).collect()),
        "cat" | "nl" | "bat" | "head" | "tail" | "less" => {
            some(Verb::View, names(&plain(words, &["-n", "-c"])))
        }
        "awk" | "jq" => {
            let files = plain(words, &["-F", "-v"]);
            some(Verb::View, names(files.get(1..).unwrap_or_default()))
        }
        "sed" => {
            let given = words.iter().any(|w| w == "-e");
            let mut files = plain(words, &["-e"]);
            let script = (!given && !files.is_empty()).then(|| files.remove(0));
            if inline {
                return some(Verb::Edit, names(&files));
            }
            let mut shown = names(&files);
            if let ([one], Some(lines)) = (&mut shown[..], script.as_deref().and_then(range)) {
                *one = format!("{one} {lines}");
            }
            some(Verb::View, shown)
        }
        "ls" | "tree" => {
            let mut paths = names(&plain(words, &["-L", "-I"]));
            if paths.is_empty() {
                paths.push("files".into());
            }
            some(Verb::List, paths)
        }
        "find" | "fd" => {
            if words.iter().any(|w| w == "-delete") {
                return some(Verb::Delete, vec!["files".into()]);
            }
            let named = words
                .iter()
                .zip(words.iter().skip(1))
                .find(|(flag, _)| matches!(flag.as_str(), "-name" | "-iname" | "-path"))
                .map(|(_, name)| name.clone());
            match named {
                Some(name) => some(Verb::Search, vec![name]),
                None if program == "fd" => some(
                    Verb::Search,
                    plain(words, &["-e", "-t"]).into_iter().take(1).collect(),
                ),
                None => {
                    let first = words.first().filter(|w| !w.starts_with('-'));
                    some(Verb::List, vec![first.map_or("files".into(), |p| base(p))])
                }
            }
        }
        "rg" | "grep" | "egrep" | "fgrep" => {
            if words.iter().any(|w| w == "--files") {
                return some(Verb::List, vec!["files".into()]);
            }
            some(Verb::Search, pattern(words).into_iter().collect())
        }
        "diff" | "cmp" => some(Verb::View, names(&plain(words, &[]))),
        "rm" | "rmdir" => some(Verb::Delete, names(&plain(words, &[]))),
        "patch" | "apply_patch" => some(Verb::Edit, vec!["files with a patch".into()]),
        "curl" | "wget" => {
            let url = words.iter().find(|w| w.contains("://"));
            some(
                Verb::Fetch,
                vec![url.map_or("a page".into(), |u| address(u))],
            )
        }
        "git" => git(words),
        "kit" => kit(words),
        "gray" => gray(words).or_else(|| some(Verb::Run, vec![call(whole, words)])),
        _ if program.starts_with(|c: char| c.is_alphanumeric() || c == '_')
            && !program.contains(['=', '{', '}', '*', '"', '\'', ',']) =>
        {
            some(Verb::Run, vec![call(whole, words)])
        }
        _ => None,
    }
}

pub fn deeds(command: &str) -> Option<Deeds> {
    let mut out: Deeds = Vec::new();
    for part in parts(command)? {
        let Some((verb, what)) = deed(&part) else {
            continue;
        };
        let named = matches!(verb, Verb::Named(_));
        let at = out
            .iter()
            .position(|(v, w)| *v == verb && (!named || *w == what))
            .unwrap_or(out.len());
        if at == out.len() {
            out.push((verb, Vec::new()));
        }
        for one in what {
            if !out[at].1.contains(&one) {
                out[at].1.push(one);
            }
        }
    }
    if out.iter().any(|(verb, _)| *verb != Verb::Wait) {
        out.retain(|(verb, _)| *verb != Verb::Wait);
    }
    (!out.is_empty()).then_some(out)
}

pub struct Code {
    pub name: String,
    pub language: &'static str,
    pub text: String,
}

pub fn code(command: &str) -> Option<Code> {
    let parts = parts_with(command, true)?;
    parts.into_iter().rev().find_map(|part| {
        let runs = |name: &str| part.words.iter().any(|w| base(w) == name);
        let inline = if part.body.is_empty() {
            flagged(&part.words, &["-c", "-e"]).filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let text = if !part.body.is_empty() {
            part.body.clone()
        } else {
            inline?
        };
        let (verb, what) = deed(&part)?;
        let language = match verb {
            Verb::Write => language(&what[0]),
            Verb::Edit if runs("python") || runs("python3") => "python",
            Verb::Edit if runs("node") || runs("bun") => "javascript",
            Verb::Edit => "",
            _ => return None,
        };
        Some(Code {
            name: listed(&what),
            language,
            text,
        })
    })
}

pub fn without_kit(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let (mut quote, mut starts, mut escaped, mut skip) = (None, true, false, 0);
    for (at, c) in command.char_indices() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let called = command[at..].strip_prefix("kit ").filter(|_| starts);
        if called.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_lowercase())) {
            skip = "kit".len();
            starts = false;
            continue;
        }
        out.push(c);
        match c {
            _ if escaped => escaped = false,
            '\\' if quote != Some('\'') => escaped = true,
            _ if quote == Some(c) => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(c),
            _ => {}
        }
        starts =
            quote.is_none() && (matches!(c, '\n' | ';' | '&' | '|' | '(') || starts && c == ' ');
    }
    out
}

fn called(name: &str) -> &str {
    let id = name
        .strip_prefix("bash-")
        .and_then(|rest| rest.strip_suffix(".log"));
    match id {
        Some(id) if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) => "command output",
        _ => name,
    }
}

pub fn listed(what: &[String]) -> String {
    let named: Vec<&str> = what.iter().take(4).map(|name| called(name)).collect();
    let mut out = named.join(", ");
    if what.len() > 4 {
        out.push_str(&format!(" and {} more", what.len() - 4));
    }
    out
}

pub fn summary(deeds: &Deeds) -> String {
    let mut out = String::new();
    for (i, (verb, what)) in deeds.iter().enumerate() {
        let named = matches!(verb, Verb::Named(_));
        match i {
            0 if named => out.push_str(&what[1..].join(" ")),
            0 => out.push_str(&listed(what)),
            _ if named => out.push_str(&format!(", {}", what.join(" "))),
            _ => out.push_str(&format!(", {} {}", verb.now().to_lowercase(), listed(what))),
        }
    }
    out.trim_start_matches(", ").to_string()
}

pub fn language(name: &str) -> &'static str {
    let name = name.split(' ').next().unwrap_or(name);
    match name.rsplit_once('.').map_or("", |(_, end)| end) {
        "rs" => "rust",
        "py" => "python",
        "ts" => "typescript",
        "tsx" => "tsx",
        "js" | "jsx" | "mjs" => "javascript",
        "json" => "json",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "sh" | "bash" | "zsh" => "bash",
        "html" => "html",
        "css" => "css",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        _ => "",
    }
}
