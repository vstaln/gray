use serde_json::{Map, Value};

use crate::look::recipe::{LEAST, Recipe, dark_page, tones};
use crate::look::theme::{contrast, derive, plain_seed};

const PAGE: [&str; 3] = [
    "editor.background",
    "editorPane.background",
    "editorGroup.background",
];
const TEXT: [&str; 2] = ["editor.foreground", "foreground"];
const ACCENT: [&str; 12] = [
    "button.background",
    "textLink.activeForeground",
    "textLink.foreground",
    "activityBarBadge.background",
    "badge.background",
    "progressBar.background",
    "pickerGroup.foreground",
    "list.highlightForeground",
    "editorLink.activeForeground",
    "focusBorder",
    "tab.activeBorder",
    "statusBarItem.remoteBackground",
];
const VIVID: f32 = 20.;
const FRAME: [&str; 5] = [
    "editorWidget.background",
    "dropdown.background",
    "menu.background",
    "quickInput.background",
    "editorSuggestWidget.background",
];
const SIDE: [&str; 2] = ["sideBar.background", "activityBar.background"];
const MUTE: [&str; 4] = [
    "descriptionForeground",
    "editorLineNumber.foreground",
    "tab.inactiveForeground",
    "disabledForeground",
];
const DEL: [&str; 6] = [
    "editorError.foreground",
    "errorForeground",
    "editorOverviewRuler.errorForeground",
    "notificationsErrorIcon.foreground",
    "gitDecoration.deletedResourceForeground",
    "terminal.ansiRed",
];
const ADD: [&str; 4] = [
    "gitDecoration.addedResourceForeground",
    "gitDecoration.untrackedResourceForeground",
    "editorGutter.addedBackground",
    "terminal.ansiGreen",
];
const WARN: [&str; 4] = [
    "editorWarning.foreground",
    "list.warningForeground",
    "notificationsWarningIcon.foreground",
    "terminal.ansiYellow",
];

const CODE: [(&str, &[&str], &str); 5] = [
    (
        "key",
        &["keyword.control", "keyword", "storage.type", "storage"],
        "terminal.ansiMagenta",
    ),
    (
        "str",
        &["string.quoted.double", "string"],
        "terminal.ansiGreen",
    ),
    (
        "func",
        &[
            "entity.name.function",
            "support.function",
            "variable.function",
        ],
        "terminal.ansiBlue",
    ),
    (
        "kind",
        &[
            "entity.name.type.class",
            "entity.name.class",
            "support.type",
            "support.class",
            "entity.other.inherited-class",
        ],
        "terminal.ansiCyan",
    ),
    (
        "num",
        &["constant.numeric", "constant.language", "constant"],
        "terminal.ansiYellow",
    ),
];

pub fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut comma = false;
    let mut space = String::new();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            for c in chars.by_ref() {
                if c == '\n' {
                    space.push(c);
                    break;
                }
            }
            continue;
        }
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut last = ' ';
            for c in chars.by_ref() {
                if last == '*' && c == '/' {
                    break;
                }
                last = c;
            }
            space.push(' ');
            continue;
        }
        if c.is_whitespace() {
            space.push(c);
            continue;
        }
        if comma && !matches!(c, '}' | ']') {
            out.push(',');
        }
        out.push_str(&std::mem::take(&mut space));
        comma = c == ',';
        if !comma {
            out.push(c);
        }
        if c == '"' {
            while let Some(c) = chars.next() {
                out.push(c);
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' => break,
                    _ => {}
                }
            }
        }
    }
    if comma {
        out.push(',');
    }
    out
}

fn color(value: &Value, on: u32) -> Option<u32> {
    let digits = value.as_str()?.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits: String = match digits.len() {
        3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => digits.into(),
        _ => return None,
    };
    let rgb = u32::from_str_radix(&digits[..6], 16).ok()?;
    let solid = match digits.get(6..).filter(|a| !a.is_empty()) {
        Some(alpha) => u32::from_str_radix(alpha, 16).ok()? as f32 / 255.,
        None => 1.,
    };
    if solid < 0.05 {
        return None;
    }
    Some([16, 8, 0].into_iter().fold(0, |out, shift| {
        let (over, under) = ((rgb >> shift & 255) as f32, (on >> shift & 255) as f32);
        out << 8 | (under + (over - under) * solid).round() as u32
    }))
}

fn selectors(scope: &Value) -> Vec<&str> {
    let split = |s| str::split(s, ',').map(str::trim);
    match scope {
        Value::String(all) => split(all).collect(),
        Value::Array(all) => all
            .iter()
            .filter_map(Value::as_str)
            .flat_map(split)
            .collect(),
        _ => Vec::new(),
    }
}

fn token(rules: &[Value], wanted: &[&str], on: u32) -> Option<u32> {
    wanted.iter().find_map(|target| {
        rules
            .iter()
            .filter_map(|rule| {
                let shown = color(&rule["settings"]["foreground"], on)?;
                let near = selectors(&rule["scope"])
                    .into_iter()
                    .filter(|s| {
                        target
                            .strip_prefix(s)
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                    })
                    .map(str::len)
                    .max()?;
                Some((near, shown))
            })
            .max_by_key(|found| found.0)
            .map(|found| found.1)
    })
}

pub fn is_theme(theme: &Value) -> bool {
    theme["tokenColors"].is_array()
        || theme["include"].is_string()
        || theme["colors"]
            .as_object()
            .is_some_and(|c| c.keys().any(|k| k.contains('.')))
}

pub fn convert(theme: &Value, name: &str) -> Result<Recipe, String> {
    let none = Map::new();
    let colors = theme["colors"].as_object().unwrap_or(&none);
    let rules = theme["tokenColors"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let get = |keys: &[&str], on| keys.iter().find_map(|k| color(colors.get(*k)?, on));
    let kind = theme["type"].as_str().unwrap_or_default();
    let plain = rules
        .iter()
        .find(|r| r["scope"].is_null())
        .map_or(&Value::Null, |r| &r["settings"]);
    let page = get(&PAGE, 0).or_else(|| color(&plain["background"], 0));
    let dark = page.map_or(!kind.contains("light"), dark_page);
    let mut seed = plain_seed(dark);
    if page.is_none() && theme["include"].is_string() {
        return Err(format!(
            "{name} takes its colors from another file, so it cannot be imported by itself."
        ));
    }
    if page.is_none() && get(&TEXT, seed.page).is_none() && rules.is_empty() {
        return Err(format!("There are no colors in {name}."));
    }
    let page = page.unwrap_or(seed.page);
    seed.page = page;
    let text = get(&TEXT, page).or_else(|| color(&plain["foreground"], page));
    let accents = || ACCENT.iter().filter_map(|k| color(colors.get(*k)?, page));
    let accent = accents()
        .find(|c| tones(*c)[1] >= VIVID)
        .or_else(|| accents().next());
    for (slot, found) in [
        (&mut seed.text, text),
        (&mut seed.accent, accent),
        (&mut seed.del, get(&DEL, page)),
        (&mut seed.add, get(&ADD, page)),
        (&mut seed.warn, get(&WARN, page)),
    ] {
        *slot = found.unwrap_or(*slot);
    }
    for (slot, scopes, terminal) in CODE {
        let found = token(rules, scopes, page).or_else(|| get(&[terminal], page));
        if let (Some(slot), Some(found)) = (seed.slot(slot), found) {
            *slot = found;
        }
    }
    let mut recipe = Recipe::new(name.into(), dark, seed);
    let shown = derive(seed);
    let side = get(&SIDE, page);
    for (slot, found) in [("side", side), ("frame", get(&FRAME, page))] {
        if let Some(found) = found.filter(|c| contrast(shown.text, *c) >= LEAST) {
            recipe.pins.insert(slot.into(), found);
        }
    }
    let side = recipe.shade().side;
    if let Some(mute) = MUTE
        .iter()
        .filter_map(|k| color(colors.get(*k)?, page))
        .find(|c| contrast(*c, page) >= LEAST && contrast(*c, side) >= LEAST)
    {
        recipe.pins.insert("mute".into(), mute);
    }
    recipe.about.insert("from".into(), "VS Code theme".into());
    Ok(recipe)
}

pub fn bare(name: &str) -> String {
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|w| {
            let w = w
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase();
            !matches!(w.as_str(), "dark" | "light" | "")
        })
        .collect();
    words.join(" ")
}
