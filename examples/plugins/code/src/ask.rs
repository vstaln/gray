use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::languages::{self, LANGUAGES};
use crate::server::{Server, Servers, path_of, resolve, uri_of, why};

const MOST_ROWS: usize = 60;
const KINDS: [&str; 26] = [
    "file",
    "module",
    "namespace",
    "package",
    "class",
    "method",
    "property",
    "field",
    "constructor",
    "enum",
    "interface",
    "function",
    "variable",
    "constant",
    "string",
    "number",
    "boolean",
    "array",
    "object",
    "key",
    "null",
    "member",
    "struct",
    "event",
    "operator",
    "type",
];

fn shown(file: &Path, cwd: &Path) -> String {
    let file = file.strip_prefix(cwd).unwrap_or(file).display().to_string();
    if cfg!(windows) {
        file.replace('\\', "/")
    } else {
        file
    }
}

fn whole_word(row: &str, word: &str, from: usize) -> Option<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    row.match_indices(word).map(|(at, _)| at).find(|&at| {
        at >= from && !row[..at].ends_with(part) && !row[at + word.len()..].starts_with(part)
    })
}

struct Spot<'a> {
    at: &'a mut Server,
    place: Value,
    here: String,
    name: String,
}

fn spot<'a>(servers: &'a mut Servers, args: &Value, cwd: &Path) -> Result<Spot<'a>, String> {
    let asked = args["file"].as_str().unwrap_or("").trim();
    let name = args["name"].as_str().unwrap_or("").trim().to_string();
    if asked.is_empty() || name.is_empty() {
        return Err("give the file and the name to look up".into());
    }
    let file = resolve(&cwd.join(asked)).map_err(|e| why(e, asked))?;
    let (language, id) = known(&file)?;
    let at = servers.of(language, &language.root(file.parent().unwrap_or(cwd)))?;
    let text = at.show(&file, id, false)?;
    let rows: Vec<&str> = text.split('\n').collect();
    let last = name.rsplit([':', '.', '>']).next().unwrap_or(&name).trim();
    let line = args["line"].as_u64().map(|line| line as usize);
    let line = line
        .filter(|line| (1..=rows.len()).contains(line))
        .map(|line| line - 1);
    let mut order: Vec<usize> = (0..rows.len()).collect();
    if let Some(line) = line {
        order.retain(|n| n.abs_diff(line) <= 5);
        order.sort_by_key(|n| n.abs_diff(line));
    }
    let found = order.into_iter().find_map(|n| {
        let whole = rows[n]
            .find(&name)
            .map_or(0, |at| at + name.len() - last.len());
        let start = whole_word(rows[n], last, whole).or_else(|| whole_word(rows[n], last, 0))?;
        Some((n, rows[n][..start].encode_utf16().count()))
    });
    let Some((row, column)) = found.filter(|_| !last.is_empty()) else {
        let near = line.map_or(String::new(), |line| format!(" near line {}", line + 1));
        return Err(format!("{name} is not in {asked}{near}"));
    };
    let place = json!({"textDocument": {"uri": uri_of(&file)},
                       "position": {"line": row, "character": column}});
    Ok(Spot {
        at,
        place,
        here: format!("{}:{}", shown(&file, cwd), row + 1),
        name,
    })
}

fn known(file: &Path) -> Result<(&'static languages::Language, &'static str), String> {
    languages::of(file).ok_or_else(|| {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        format!(
            "no language server is known for {name}. Known: {}",
            languages::names().join(", ")
        )
    })
}

fn places(said: &Value) -> Vec<(PathBuf, usize)> {
    let said = match said {
        Value::Array(rows) => rows.iter().collect(),
        Value::Null => Vec::new(),
        one => vec![one],
    };
    let mut out = Vec::new();
    for one in said {
        let one = one.get("location").unwrap_or(one);
        let uri = one["uri"].as_str().or(one["targetUri"].as_str());
        let span = one.get("range").or(one.get("targetSelectionRange"));
        if let (Some(uri), Some(line)) = (uri, span.and_then(|s| s["start"]["line"].as_u64())) {
            let place = (path_of(uri), line as usize);
            if !out.contains(&place) {
                out.push(place);
            }
        }
    }
    out
}

#[derive(Default)]
struct Texts(Option<(PathBuf, Vec<String>)>);

impl Texts {
    fn row(&mut self, file: &Path, line: usize) -> String {
        if self.0.as_ref().is_none_or(|(old, _)| old != file) {
            let text = std::fs::read(file).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            self.0 = Some((file.into(), text.split('\n').map(str::to_string).collect()));
        }
        let rows = &self.0.as_ref().unwrap().1;
        rows.get(line)
            .map_or("", |row| row.trim())
            .chars()
            .take(200)
            .collect()
    }
}

fn late(at: &Server, until: Instant) -> &'static str {
    if at.settle(until) {
        return "";
    }
    "\nThe server is still reading the project, so this may not be complete. Ask again in a moment."
}

pub fn uses(
    servers: &mut Servers,
    args: &Value,
    cwd: &Path,
    until: Instant,
) -> Result<String, String> {
    let Spot {
        at,
        mut place,
        here,
        name,
    } = spot(servers, args, cwd)?;
    let note = late(at, until - Duration::from_secs(6));
    place["context"] = json!({"includeDeclaration": true});
    let mut found = places(&at.ask("textDocument/references", place, until)?);
    if found.is_empty() {
        return Ok(format!("Nothing uses {name} ({here}).{note}"));
    }
    found.sort();
    let files = found
        .iter()
        .map(|(file, _)| file)
        .collect::<HashSet<_>>()
        .len();
    let (count, many) = (found.len(), if files == 1 { "" } else { "s" });
    let mut rows = vec![format!(
        "{count} places in {files} file{many}, the definition included:"
    )];
    let (mut last, mut texts) = (None, Texts::default());
    for (file, line) in found.iter().take(MOST_ROWS) {
        if last != Some(file) {
            rows.push(shown(file, cwd));
            last = Some(file);
        }
        rows.push(format!("  {}: {}", line + 1, texts.row(file, *line)));
    }
    if count > MOST_ROWS {
        rows.push(format!("and {} more", count - MOST_ROWS));
    }
    Ok(rows.join("\n") + note)
}

fn plain(said: &Value) -> String {
    match said {
        Value::Array(rows) => rows.iter().map(plain).collect::<Vec<_>>().join("\n"),
        Value::String(text) => text.clone(),
        _ => said["value"].as_str().unwrap_or("").into(),
    }
}

pub fn definition(
    servers: &mut Servers,
    args: &Value,
    cwd: &Path,
    until: Instant,
) -> Result<String, String> {
    let Spot {
        at,
        place,
        here,
        name,
    } = spot(servers, args, cwd)?;
    let note = late(at, until - Duration::from_secs(8));
    let found = places(&at.ask("textDocument/definition", place.clone(), until)?);
    let about = match at.hovers() {
        true => plain(&at.ask("textDocument/hover", place, until)?["contents"]),
        false => String::new(),
    };
    let mut texts = Texts::default();
    let rows = found.iter().take(10).map(|(file, line)| {
        format!(
            "{}:{}: {}",
            shown(file, cwd),
            line + 1,
            texts.row(file, *line)
        )
    });
    let rows: Vec<String> = rows.collect();
    let about = about.trim();
    if rows.is_empty() && about.is_empty() {
        return Ok(format!(
            "The server knows nothing about {name} ({here}).{note}"
        ));
    }
    let mut told: String = about.chars().take(3000).collect();
    if told.len() < about.len() {
        told.push('…');
    }
    Ok(format!("{}\n\n{told}", rows.join("\n")).trim().to_string() + note)
}

pub fn symbols(
    servers: &mut Servers,
    args: &Value,
    cwd: &Path,
    until: Instant,
) -> Result<String, String> {
    let name = args["name"].as_str().unwrap_or("").trim();
    if name.is_empty() {
        return Err("give a part of the name to find".into());
    }
    let asked = args["language"].as_str();
    let language = match asked {
        Some(asked) => LANGUAGES
            .iter()
            .find(|one| one.name.eq_ignore_ascii_case(asked)),
        None => LANGUAGES.iter().find(|one| one.marked(&one.root(cwd))),
    };
    let language =
        language.ok_or_else(|| format!("say which language: {}", languages::names().join(", ")))?;
    let root = language.root(cwd);
    let at = servers.of(language, &root)?;
    if at.idle()
        && let Some((file, id)) = language.first_file(&root)
    {
        at.show(&file, id, false)?;
    }
    let note = late(at, until - Duration::from_secs(6));
    let found = at.ask("workspace/symbol", json!({"query": name}), until)?;
    let mut rows = Vec::new();
    for one in found.as_array().into_iter().flatten() {
        for (file, line) in places(one) {
            let kind = one["kind"]
                .as_u64()
                .and_then(|kind| KINDS.get((kind as usize).wrapping_sub(1)));
            let inside = one["containerName"]
                .as_str()
                .filter(|inside| !inside.is_empty());
            rows.push(format!(
                "{}:{}: {} {}{}",
                shown(&file, cwd),
                line + 1,
                kind.unwrap_or(&"symbol"),
                one["name"].as_str().unwrap_or(""),
                inside.map_or(String::new(), |inside| format!(" in {inside}"))
            ));
        }
    }
    if rows.is_empty() {
        return Ok(format!("No symbol has {name:?} in its name.{note}"));
    }
    if rows.len() > MOST_ROWS {
        let more = rows.len() - MOST_ROWS;
        rows.truncate(MOST_ROWS);
        rows.push(format!("and {more} more; name it more exactly"));
    }
    Ok(rows.join("\n") + note)
}

fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let said = Command::new("git").args(args).current_dir(cwd).output();
    let said = said.map_err(|_| "git is not installed, so name the files to check")?;
    if !said.status.success() {
        return Err("this folder is not in a git repository, so name the files to check".into());
    }
    Ok(String::from_utf8_lossy(&said.stdout).into_owned())
}

fn changed(cwd: &Path) -> Result<Vec<PathBuf>, String> {
    let top = git(cwd, &["rev-parse", "--show-toplevel"])?;
    let args = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=all",
        "--",
        ".",
    ];
    let said = git(cwd, &args)?;
    let (mut rows, mut out) = (said.split('\0'), Vec::new());
    while let Some(row) = rows.next() {
        let Some((how, name)) = row.split_at_checked(3) else {
            continue;
        };
        if how.starts_with(['R', 'C']) {
            rows.next();
        }
        let file = Path::new(top.trim()).join(name);
        if !how.contains('D') && languages::of(&file).is_some() {
            out.push(file);
        }
    }
    Ok(out)
}

pub fn errors(
    servers: &mut Servers,
    args: &Value,
    cwd: &Path,
    until: Instant,
) -> Result<String, String> {
    let asked = args["file"]
        .as_str()
        .map(str::trim)
        .filter(|file| !file.is_empty());
    let mut files = match asked {
        Some(file) => vec![cwd.join(file)],
        None => changed(cwd)?,
    };
    if files.is_empty() {
        return Ok("git shows no changed file that a language server knows.".into());
    }
    let left = files.len().saturating_sub(20);
    files.truncate(20);
    let (mut bad, mut sides) = (Vec::new(), Vec::<(_, PathBuf, Vec<PathBuf>)>::new());
    for file in files {
        let mut add = || {
            let file = resolve(&file).map_err(|e| why(e, &shown(&file, cwd)))?;
            let (language, id) = known(&file)?;
            let root = language.root(file.parent().unwrap_or(cwd));
            servers.of(language, &root)?.show(&file, id, true)?;
            let same = |side: &&mut (&languages::Language, PathBuf, _)| {
                side.0.name == language.name && side.1 == root
            };
            match sides.iter_mut().find(same) {
                Some(side) => side.2.push(file),
                None => sides.push((language, root, vec![file])),
            }
            Ok::<_, String>(())
        };
        if let Err(e) = add()
            && !bad.contains(&e)
        {
            bad.push(e);
        }
    }
    if left > 0 {
        bad.push(format!("{left} more changed files were not checked"));
    }
    let (mut out, mut told, mut checked) = (Vec::new(), HashSet::new(), Vec::new());
    for (language, root, files) in sides {
        let at = servers.of(language, &root)?;
        at.saved(&files)?;
        let whole = at.settle(until);
        let wrong = at.wrong(&files, until.min(Instant::now() + Duration::from_secs(8)));
        for (file, wrong) in files.iter().zip(wrong) {
            let name = shown(file, cwd);
            if wrong.is_none() && !whole {
                bad.push(format!("{name} is not checked yet. Ask again in a moment"));
            }
            let level = |one: &Value| one["severity"].as_u64().unwrap_or(1);
            let row = |one: &Value| one["range"]["start"]["line"].as_u64().unwrap_or(0) + 1;
            let mut wrong = wrong.unwrap_or_default();
            wrong.retain(|one| level(one) <= 2);
            wrong.sort_by_key(|one| (level(one), row(one)));
            for one in &wrong {
                let text = one["message"].as_str().unwrap_or("").trim();
                let first = text.lines().next().unwrap_or("").trim().to_string();
                if told.insert((file.clone(), row(one), first)) {
                    let kind = if level(one) == 1 { "error" } else { "warning" };
                    let text: Vec<_> = text.lines().take(6).collect();
                    out.push(format!(
                        "{name}:{}: {kind}: {}",
                        row(one),
                        text.join("\n    ")
                    ));
                }
            }
            checked.push(name);
        }
        if !whole {
            bad.push("the server is still at work, so more can follow".into());
        }
    }
    if out.len() > MOST_ROWS {
        let more = out.len() - MOST_ROWS;
        out.truncate(MOST_ROWS);
        out.push(format!("and {more} more"));
    }
    if out.is_empty() && !checked.is_empty() {
        out.push(match bad.is_empty() {
            true => format!("No errors or warnings in {}.", checked.join(", ")),
            false => "Nothing found in what could be checked.".into(),
        });
    }
    out.extend(bad.iter().map(|one| format!("Note: {one}.")));
    Ok(out.join("\n"))
}
