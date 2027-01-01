use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::copies::{back_up, copy, names, used, when};
use crate::home::{folder, left_out, now, settings};

fn size(amount: u64) -> String {
    let (mut left, mut unit) = (amount as f64, "B");
    for next in ["kB", "MB", "GB"] {
        if left < 1000.0 {
            break;
        }
        (left, unit) = (left / 1000.0, next);
    }
    let digits = if unit == "B" || left >= 100.0 { 0 } else { 1 };
    format!("{left:.digits$} {unit}")
}

pub fn copy_now() -> Result<String, String> {
    let done = back_up("by hand")?;
    let mut said = match &done.name {
        Some(name) => format!(
            "Copied {} files as {name} to {} ({} new).",
            copy(name)?.files.len(),
            folder().display(),
            size(done.added)
        ),
        None => "Nothing changed since the last copy.".into(),
    };
    if !done.skipped.is_empty() {
        let some = &done.skipped[..done.skipped.len().min(10)];
        said += "\nLeft out, because they could not be read or are over 500 MB: ";
        said += &some.join(", ");
    }
    Ok(said)
}

pub fn listing(path: Option<&str>) -> Result<String, String> {
    let names = names();
    if names.is_empty() {
        return Ok("There is no copy yet.".into());
    }
    let Some(path) = path
        .map(|path| path.trim().trim_matches('/'))
        .filter(|p| !p.is_empty())
    else {
        let rows = names.iter().take(60).map(|name| match copy(name) {
            Ok(copy) => format!("{name}: {} files, {}", copy.files.len(), copy.why),
            Err(_) => format!("{name}: can't be read"),
        });
        return Ok(rows.collect::<Vec<_>>().join("\n"));
    };
    let mut versions = BTreeMap::new();
    for name in names.iter().rev() {
        for (file, row) in copy(name).map(|copy| copy.files).unwrap_or_default() {
            if file.contains(path) {
                versions.entry((file, row.sha)).or_insert((name, row.size));
            }
        }
    }
    let mut rows: Vec<_> = versions
        .into_iter()
        .map(|((file, _), (name, size))| (file, name, size))
        .collect();
    rows.sort_by(|a, b| b.cmp(a));
    let more = rows.len().saturating_sub(60);
    let mut out: Vec<String> = rows
        .iter()
        .take(60)
        .map(|(file, name, bytes)| format!("{file} in {name} ({})", size(*bytes)))
        .collect();
    if more > 0 {
        out.push(format!("and {more} more; name the path more exactly"));
    }
    if out.is_empty() {
        out.push(format!("No copy has {path:?}."));
    }
    Ok(out.join("\n"))
}

pub fn page() -> Value {
    let (said, names) = (settings(), names());
    let hours = now().saturating_sub(said.last) / 3600;
    let last = match hours {
        _ if names.is_empty() => "No copy yet".into(),
        0 => "Less than an hour ago".into(),
        1 => "1 hour ago".into(),
        2..48 => format!("{hours} hours ago"),
        _ => format!("{} days ago", hours / 24),
    };
    let daily = said.job.is_some();
    let mut top = json!({"id": "last", "title": "Last copy", "detail": last,
                         "actions": [{"label": "Copy now", "argv": ["soon"]}]});
    if let Some(trouble) = &said.trouble {
        top["text"] = trouble.said.clone().into();
    }
    if said.trouble.is_some() || daily && hours >= 48 {
        top["tone"] = "warn".into();
    }
    let toggle = if daily { "off" } else { "on" };
    let place = folder().display().to_string();
    let shown = if names.is_empty() {
        place.clone()
    } else {
        format!("{place}, {}", size(used()))
    };
    let rows = names.iter().take(10).filter_map(|name| {
        let copy = copy(name).ok()?;
        let made = when(name)?.format("%d %B, %H:%M").to_string();
        let detail = format!("{} files, {}", copy.files.len(), copy.why);
        Some(json!({"id": name, "title": made.trim_start_matches('0'), "detail": detail}))
    });
    let mut sections = vec![json!({"rows": [
        top,
        {"id": "daily", "title": "Copy every day", "on": daily, "toggle": [toggle]},
        {"id": "folder", "title": "Folder", "detail": shown,
         "actions": [{"label": "Change", "argv": ["folder"], "edit": place}]}]})];
    if !names.is_empty() {
        let rows: Vec<_> = rows.collect();
        sections.push(json!({"title": "To go back to", "rows": rows, "fold": true}));
    }
    let (keys, others) = left_out();
    let rows = [
        ("Keys and sign-ins", keys),
        ("Folders it does not know", others),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(title, names)| json!({"id": title, "title": title, "detail": names.join(", ")}));
    let rows: Vec<_> = rows.collect();
    if !rows.is_empty() {
        sections.push(json!({"title": "Not copied", "rows": rows, "fold": true}));
    }
    json!({"version": 1, "about": "The copies are not encrypted.", "sections": sections})
}
