use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

use serde_json::Value;

use crate::look::recipe::Recipe;
use crate::look::vscode;

const API: &str = "https://open-vsx.org/api/";
pub const LARGEST: u64 = 40 * 1024 * 1024;
const LARGEST_ANSWER: u64 = 4 * 1024 * 1024;
const LARGEST_FILE: u64 = 4 * 1024 * 1024;
const LARGEST_WHOLE: u64 = 32 * 1024 * 1024;
const MOST_THEMES: usize = 64;

pub const SORTS: [(&str, &str); 4] = [
    ("downloadCount", "Downloads"),
    ("rating", "Rating"),
    ("timestamp", "Newest"),
    ("relevance", "Match"),
];

#[derive(Clone)]
pub struct Found {
    pub space: String,
    pub name: String,
    pub title: String,
    pub about: String,
    pub downloads: u64,
}

fn line(value: &Value, most: usize) -> String {
    let text = value.as_str().unwrap_or_default();
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

fn fetch(url: &str, query: &[(&str, &str)], most: u64) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(4)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("Gray")
        .build()
        .into();
    let said = |e: ureq::Error| match e {
        ureq::Error::StatusCode(404) => "Open VSX does not have this theme any more.".into(),
        ureq::Error::StatusCode(429) => "Open VSX is busy. Try again in a minute.".into(),
        ureq::Error::StatusCode(code) => format!("Open VSX answered with error {code}."),
        ureq::Error::BodyExceedsLimit(_) => "This download is too large to be a theme.".into(),
        _ => "Open VSX could not be reached. Check your connection and try again.".into(),
    };
    let mut answer = agent
        .get(url)
        .query_pairs(query.iter().copied())
        .call()
        .map_err(said)?;
    answer
        .body_mut()
        .with_config()
        .limit(most)
        .read_to_vec()
        .map_err(said)
}

fn ask(url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    serde_json::from_slice(&fetch(url, query, LARGEST_ANSWER)?)
        .map_err(|_| "Open VSX gave an answer that could not be read.".into())
}

fn tame(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn only_icons(found: &Found) -> bool {
    let text = format!("{} {}", found.title, found.about).to_lowercase();
    [
        "icon theme",
        "file icon",
        "product icon",
        "icon pack",
        "icons for",
        "-icons",
    ]
    .iter()
    .any(|w| text.contains(w))
}

pub fn search(query: &str, sort: &str) -> Result<Vec<Found>, String> {
    let mut asked = vec![
        ("category", "Themes"),
        ("size", "50"),
        ("sortBy", sort),
        ("sortOrder", "desc"),
    ];
    if !query.is_empty() {
        asked.push(("query", query));
    }
    let answer = ask(&format!("{API}-/search"), &asked)?;
    let all = answer["extensions"]
        .as_array()
        .ok_or("Open VSX gave an answer that could not be read.")?;
    Ok(all
        .iter()
        .filter(|e| e["deprecated"] != true)
        .map(|e| {
            let name = line(&e["name"], 200);
            let title = line(&e["displayName"], 80);
            Found {
                space: line(&e["namespace"], 200),
                title: if title.is_empty() {
                    name.clone()
                } else {
                    title
                },
                name,
                about: line(&e["description"], 160),
                downloads: e["downloadCount"].as_u64().unwrap_or(0),
            }
        })
        .filter(|f| tame(&f.space) && tame(&f.name) && !only_icons(f))
        .collect())
}

pub fn download(found: &Found) -> Result<Vec<Recipe>, String> {
    let detail = ask(&format!("{API}{}/{}", found.space, found.name), &[])?;
    let url = detail["files"]["download"]
        .as_str()
        .filter(|u| u.starts_with(API))
        .ok_or("Open VSX has no download for this theme.")?;
    let mut themes = unpack(&fetch(url, &[], LARGEST)?)?;
    let license = line(&detail["license"], 60);
    for theme in &mut themes {
        let about = &mut theme.about;
        about.insert("from".into(), "Open VSX".into());
        about.insert("title".into(), found.title.clone().into());
        about.insert(
            "extension".into(),
            format!("{}.{}", found.space, found.name).into(),
        );
        about.insert("version".into(), line(&detail["version"], 40).into());
        if !license.is_empty() {
            about.insert("license".into(), license.clone().into());
        }
    }
    Ok(themes)
}

struct Entry {
    method: u16,
    locked: bool,
    packed: usize,
    at: usize,
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    let two = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(two.try_into().ok()?).into())
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?) as usize)
}

fn directory(bytes: &[u8]) -> Option<HashMap<String, Entry>> {
    let last = bytes.len().checked_sub(22)?;
    let end = (last.saturating_sub(0xffff)..=last)
        .rev()
        .find(|at| long(bytes, *at) == Some(0x0605_4b50))?;
    let mut at = long(bytes, end + 16)?;
    let mut out = HashMap::new();
    for _ in 0..short(bytes, end + 10)? {
        if long(bytes, at)? != 0x0201_4b50 {
            return None;
        }
        let name = short(bytes, at + 28)?;
        let entry = Entry {
            method: short(bytes, at + 10)? as u16,
            locked: short(bytes, at + 8)? & 1 == 1,
            packed: long(bytes, at + 20)?,
            at: long(bytes, at + 42)?,
        };
        let title = bytes.get(at + 46..at + 46 + name)?;
        out.insert(String::from_utf8_lossy(title).into_owned(), entry);
        at += 46 + name + short(bytes, at + 30)? + short(bytes, at + 32)?;
    }
    Some(out)
}

fn inflate(bytes: &[u8], entry: &Entry, most: u64) -> Result<Vec<u8>, String> {
    let broken = || "This extension is damaged and could not be read.".to_string();
    let packed = || {
        if long(bytes, entry.at)? != 0x0403_4b50 || entry.locked {
            return None;
        }
        let start = entry.at + 30 + short(bytes, entry.at + 26)? + short(bytes, entry.at + 28)?;
        bytes.get(start..start.checked_add(entry.packed)?)
    };
    let packed = packed().ok_or_else(broken)?;
    let mut out = Vec::new();
    match entry.method {
        0 => packed.take(most + 1).read_to_end(&mut out),
        8 => flate2::read::DeflateDecoder::new(packed)
            .take(most + 1)
            .read_to_end(&mut out),
        _ => return Err(broken()),
    }
    .map_err(|_| broken())?;
    if out.len() as u64 > most {
        return Err("A file in this extension is too large to be a theme.".into());
    }
    Ok(out)
}

fn inside(path: &str) -> Option<String> {
    let path = path.strip_prefix("./").unwrap_or(path);
    let tame =
        !path.contains(['\\', ':', '\0']) && path.split('/').all(|p| !matches!(p, "" | "." | ".."));
    tame.then(|| format!("extension/{path}"))
}

pub fn unpack(bytes: &[u8]) -> Result<Vec<Recipe>, String> {
    let files = directory(bytes).ok_or("This is not a VS Code extension, or it is damaged.")?;
    let manifest = files
        .get("extension/package.json")
        .ok_or("This is not a VS Code extension.")?;
    let manifest = inflate(bytes, manifest, LARGEST_FILE)?;
    let mut left = LARGEST_WHOLE - manifest.len() as u64;
    let manifest: Value =
        serde_json::from_str(&vscode::plain_json(&String::from_utf8_lossy(&manifest)))
            .map_err(|_| "The description of this extension could not be read.")?;
    let named = manifest["contributes"]["themes"].as_array();
    let license = line(&manifest["license"], 60);
    let mut themes = Vec::new();
    let mut problem = None;
    for theme in named.into_iter().flatten().take(MOST_THEMES) {
        let Some(path) = theme["path"].as_str() else {
            continue;
        };
        let path = inside(path)
            .ok_or("This extension names a file outside itself, so it was not opened.")?;
        let label = Some(line(&theme["label"], 60)).filter(|l| !l.is_empty() && !l.contains('%'));
        let label = label.unwrap_or_else(|| line(&manifest["displayName"], 60).replace('%', ""));
        let read = || {
            let entry = files
                .get(&path)
                .ok_or(format!("{label} is missing from this extension."))?;
            let text = inflate(bytes, entry, LARGEST_FILE.min(left))?;
            let size = text.len() as u64;
            let text = vscode::plain_json(&String::from_utf8_lossy(&text));
            let theme =
                serde_json::from_str(&text).map_err(|_| format!("{label} could not be read."));
            Ok::<_, String>((size, theme.and_then(|t| vscode::convert(&t, &label))))
        };
        match read() {
            Ok((size, theme)) => {
                left -= size;
                match theme {
                    Ok(theme) => themes.push(theme),
                    Err(e) => problem = Some(e),
                }
            }
            Err(e) => {
                left = left.saturating_sub(LARGEST_FILE);
                problem = Some(e);
            }
        }
    }
    if themes.is_empty() {
        return Err(problem.unwrap_or("There are no color themes in this extension.".into()));
    }
    if !license.is_empty() {
        for theme in &mut themes {
            theme.about.insert("license".into(), license.clone().into());
        }
    }
    Ok(themes)
}
