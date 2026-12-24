use std::iter::Peekable;
use std::str::Chars;

use crate::model::base;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    View,
    List,
    Search,
    Edit,
    Write,
    Wait,
}

impl Verb {
    pub fn past(self) -> &'static str {
        match self {
            Verb::View => "Viewed",
            Verb::List => "Listed",
            Verb::Search => "Searched for",
            Verb::Edit => "Edited",
            Verb::Write => "Wrote",
            Verb::Wait => "Waited",
        }
    }

    pub fn now(self) -> &'static str {
        match self {
            Verb::View => "Viewing",
            Verb::List => "Listing",
            Verb::Search => "Searching for",
            Verb::Edit => "Editing",
            Verb::Write => "Writing",
            Verb::Wait => "Waiting",
        }
    }
}

pub type Deeds = Vec<(Verb, Vec<String>)>;

#[derive(Default)]
struct Part {
    words: Vec<String>,
    writes: Option<String>,
    piped: bool,
}

const IGNORED: [&str; 9] = [
    "cd", "echo", "printf", "true", "pwd", "wc", "stat", "file", "date",
];
const FILTERS: [&str; 14] = [
    "head", "tail", "sed", "grep", "rg", "awk", "sort", "uniq", "wc", "cut", "tr", "cat", "nl",
    "jq",
];

fn quoted(chars: &mut Peekable<Chars>, end: char) -> Option<String> {
    let mut out = String::new();
    loop {
        match chars.next()? {
            c if c == end => return Some(out),
            '`' if end == '"' => return None,
            '$' if end == '"' && chars.peek() == Some(&'(') => return None,
            '\\' if end == '"' => {
                let next = chars.next()?;
                if !matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                    out.push('\\');
                }
                out.push(next);
            }
            c => out.push(c),
        }
    }
}

fn target(chars: &mut Peekable<Chars>) -> Option<String> {
    while chars.next_if(|c| *c == ' ').is_some() {}
    let mut out = String::new();
    while let Some(&c) = chars.peek() {
        match c {
            '\'' | '"' => {
                chars.next();
                out.push_str(&quoted(chars, c)?);
            }
            '`' | '(' | ')' | '<' | '>' => return None,
            ' ' | '\t' | '\n' | ';' | '|' => break,
            '&' if !out.is_empty() => break,
            _ => {
                out.push(c);
                chars.next();
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

fn skip_body(chars: &mut Peekable<Chars>, end: &str) {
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
        if last || line.trim_start_matches('\t') == end {
            return;
        }
    }
}

fn parts(command: &str) -> Option<Vec<Part>> {
    let mut out = Vec::new();
    let mut part = Part::default();
    let mut word: Option<String> = None;
    let mut bodies: Vec<String> = Vec::new();
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let inner = quoted(&mut chars, c)?;
                word.get_or_insert_default().push_str(&inner);
            }
            '\\' => match chars.next()? {
                '\n' => {}
                next => word.get_or_insert_default().push(next),
            },
            '#' if word.is_none() => while chars.next_if(|c| *c != '\n').is_some() {},
            '`' | '(' | ')' => return None,
            '$' if chars.peek() == Some(&'(') => return None,
            '>' => {
                if !matches!(word.as_deref(), Some("1" | "2")) {
                    part.words.extend(word.take());
                }
                let errors = word.take().is_some_and(|w| w == "2");
                chars.next_if_eq(&'>');
                let to = target(&mut chars)?;
                match to.as_str() {
                    "/dev/null" | "&1" | "&2" => {}
                    _ if errors => return None,
                    _ => part.writes = Some(to),
                }
            }
            '<' => {
                chars.next_if_eq(&'<')?;
                if chars.peek() == Some(&'<') {
                    return None;
                }
                chars.next_if_eq(&'-');
                part.words.extend(word.take());
                bodies.push(target(&mut chars)?);
            }
            ' ' | '\t' => part.words.extend(word.take()),
            '\n' | ';' | '&' | '|' => {
                let twice = c != '\n' && chars.next_if_eq(&c).is_some();
                if c == '&' && !twice {
                    return None;
                }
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
                    for end in bodies.drain(..) {
                        skip_body(&mut chars, &end);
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

pub fn gist(line: &str) -> &str {
    let mut rest = line;
    while let Some((first, after)) = rest.split_once([';', '&']) {
        let after = after.trim_start_matches('&').trim_start();
        let lead = first.split_whitespace().next().unwrap_or_default();
        let plain = !first.contains(['\'', '"', '`', '(', '|', '>', '<']);
        if after.is_empty() || !plain || !matches!(lead, "sleep" | "cd" | "export") {
            break;
        }
        rest = after;
    }
    rest
}

fn deed(part: &Part) -> Option<Option<(Verb, Vec<String>)>> {
    let at = part.words.iter().position(|w| {
        !w.split_once('=')
            .is_some_and(|(name, _)| name.chars().all(|c| c.is_alphanumeric() || c == '_'))
    });
    let Some(at) = at else {
        return Some(None);
    };
    let (program, words) = (part.words[at].as_str(), &part.words[at + 1..]);
    if let Some(to) = &part.writes {
        let known = !part.piped && matches!(program, "cat" | "echo" | "printf");
        return known.then(|| Some((Verb::Write, vec![base(to)])));
    }
    let changes = program == "sed"
        && words
            .iter()
            .any(|w| w.starts_with("--in-place") || w.starts_with("-i") || w == "-Ei");
    if part.piped {
        return (FILTERS.contains(&program) && !changes).then_some(None);
    }
    let some = |verb, what: Vec<String>| (!what.is_empty()).then_some(Some((verb, what)));
    match program {
        _ if IGNORED.contains(&program) => Some(None),
        "sleep" => some(Verb::Wait, words.iter().map(|w| span(w)).collect()),
        "cat" | "nl" | "bat" | "head" | "tail" => {
            some(Verb::View, names(&plain(words, &["-n", "-c"])))
        }
        "sed" => {
            let given = words.iter().any(|w| w == "-e");
            let mut files = plain(words, &["-e"]);
            let script = (!given && !files.is_empty()).then(|| files.remove(0));
            if changes {
                return some(Verb::Edit, names(&files));
            }
            words.iter().find(|w| *w == "-n")?;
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
            let acts = ["-exec", "-execdir", "-delete", "-ok", "-x", "-X"];
            if words.iter().any(|w| acts.contains(&w.as_str())) {
                return None;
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
            let valued = ["-A", "-B", "-C", "-m", "-g", "-t", "--glob", "--type"];
            let given = words.iter().position(|w| w == "-e" || w == "--regexp");
            let pattern = match given {
                Some(at) => words.get(at + 1).cloned(),
                None => plain(words, &valued).into_iter().next(),
            }?;
            let short: String = pattern.chars().take(48).collect();
            let more = if short.len() < pattern.len() {
                "…"
            } else {
                ""
            };
            some(Verb::Search, vec![format!("{short}{more}")])
        }
        _ => None,
    }
}

pub fn deeds(command: &str) -> Option<Deeds> {
    let mut out: Deeds = Vec::new();
    for part in parts(command)? {
        let Some((verb, what)) = deed(&part)? else {
            continue;
        };
        let at = out
            .iter()
            .position(|(v, _)| *v == verb)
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

pub fn summary(deeds: &Deeds, now: bool) -> String {
    let mut out = String::new();
    for (i, (verb, what)) in deeds.iter().enumerate() {
        if i > 0 {
            let verb = if now { verb.now() } else { verb.past() };
            out.push_str(&format!(", {} ", verb.to_lowercase()));
        }
        out.push_str(&what[..what.len().min(4)].join(", "));
        if what.len() > 4 {
            out.push_str(&format!(" and {} more", what.len() - 4));
        }
    }
    out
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
