use std::path::{Path, PathBuf};
use std::sync::RwLock;

#[derive(Clone)]
pub struct PromptTemplate {
    pub name: String,
    pub body: String,
    pub source: PathBuf,
}

static TEMPLATES: RwLock<Option<Vec<PromptTemplate>>> = RwLock::new(None);

fn prompt_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        let mut cur = Some(cwd.as_path());
        while let Some(dir) = cur {
            for rel in [".gray/prompts", ".pi/prompts", ".claude/commands"] {
                out.push(dir.join(rel));
            }
            if dir.join(".git").exists() {
                break;
            }
            cur = dir.parent();
        }
    }
    if let Some(home) = gray_core::paths::gray_home() {
        out.push(home.join("prompts"));
    }
    if let Some(home) = gray_core::paths::user_home() {
        out.push(home.join(".pi").join("agent").join("prompts"));
        out.push(home.join(".claude").join("commands"));
    }
    out
}

fn markdown_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        })
        .collect();
    files.sort();
    files
}

fn load() -> Vec<PromptTemplate> {
    let mut out: Vec<PromptTemplate> = Vec::new();
    for dir in prompt_dirs() {
        for path in markdown_files(&dir) {
            let Some(name) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_lowercase)
                .filter(|n| !n.is_empty())
            else {
                continue;
            };
            if out.iter().any(|t| t.name == name) {
                continue;
            }
            let Ok(body) = gray_core::paths::read_text(&path) else {
                continue;
            };
            out.push(PromptTemplate {
                name,
                body,
                source: path,
            });
        }
    }
    out
}

fn templates() -> Vec<PromptTemplate> {
    if let Some(list) = TEMPLATES.read().ok().and_then(|guard| guard.clone()) {
        return list;
    }
    let list = load();
    if let Ok(mut guard) = TEMPLATES.write() {
        *guard = Some(list.clone());
    }
    list
}

pub fn reload() -> usize {
    let list = load();
    let count = list.len();
    if let Ok(mut guard) = TEMPLATES.write() {
        *guard = Some(list);
    }
    count
}

pub fn lookup(name: &str) -> Option<String> {
    let name = name.trim_start_matches('/').to_lowercase();
    templates()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.body)
}

pub fn names() -> Vec<String> {
    templates().into_iter().map(|t| t.name).collect()
}

pub fn expand(body: &str, args: &str) -> String {
    let list: Vec<&str> = args.split_whitespace().collect();
    let all = list.join(" ");
    let mut out = String::with_capacity(body.len() + all.len());
    let mut used = false;
    let mut rest = body;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        match placeholder(tail, &list, &all) {
            Some((text, consumed)) => {
                out.push_str(&text);
                used = true;
                rest = &tail[consumed..];
            }
            None => {
                out.push('$');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    if used || args.trim().is_empty() {
        out
    } else {
        format!("{}\n\n{}", out.trim_end(), args.trim())
    }
}

fn arg_at<'a>(list: &[&'a str], index: usize) -> Option<&'a str> {
    index.checked_sub(1).and_then(|i| list.get(i)).copied()
}

fn slice_args(list: &[&str], start: usize, count: Option<usize>) -> String {
    let start = start.saturating_sub(1).min(list.len());
    let end = match count {
        Some(count) => (start + count).min(list.len()),
        None => list.len(),
    };
    list[start..end].join(" ")
}

fn placeholder(tail: &str, list: &[&str], all: &str) -> Option<(String, usize)> {
    let rest = tail.strip_prefix('$')?;
    if let Some(inner) = rest.strip_prefix('{') {
        let close = inner.find('}')?;
        let expr = &inner[..close];
        let consumed = 3 + close;
        if let Some(spec) = expr.strip_prefix("@:") {
            let mut parts = spec.splitn(2, ':');
            let start: usize = parts.next()?.parse().ok()?;
            let count = match parts.next() {
                Some(c) => Some(c.parse::<usize>().ok()?),
                None => None,
            };
            return Some((slice_args(list, start, count), consumed));
        }
        if let Some((spec, default)) = expr.split_once(":-") {
            let index: usize = spec.parse().ok()?;
            let value = arg_at(list, index).filter(|v| !v.is_empty());
            return Some((value.unwrap_or(default).to_string(), consumed));
        }
        if expr == "ARGUMENTS" || expr == "@" {
            return Some((all.to_string(), consumed));
        }
        let index: usize = expr.parse().ok()?;
        return Some((arg_at(list, index).unwrap_or("").to_string(), consumed));
    }
    if let Some(_after) = rest.strip_prefix("ARGUMENTS") {
        return Some((all.to_string(), 1 + "ARGUMENTS".len()));
    }
    if rest.starts_with('@') {
        return Some((all.to_string(), 2));
    }
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let index: usize = digits.parse().ok()?;
    Some((
        arg_at(list, index).unwrap_or("").to_string(),
        1 + digits.len(),
    ))
}
