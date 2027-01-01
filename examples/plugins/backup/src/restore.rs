use std::fs;

use serde_json::Value;

use crate::copies::{
    Rows, alone, contents, copy, copy_all, drop_copy, latest, unpack, with_keys_of, write_copy,
};
use crate::home::{SAVED, files, home, put, read};

fn in_use(path: &str) -> bool {
    let chat = path
        .strip_prefix("sessions/")
        .and_then(|path| path.split(['/', '.']).next());
    let Some(chat) = chat else { return false };
    let held = home().join("sessions").join(format!("{chat}.open"));
    let Ok(held) = fs::OpenOptions::new().read(true).write(true).open(held) else {
        return false;
    };
    matches!(held.try_lock(), Err(fs::TryLockError::WouldBlock))
}

fn safe(path: &str) -> bool {
    let plain = |part: &str| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']);
    path.split('/').all(plain) && SAVED.iter().any(|top| inside(path, top))
}

fn inside(path: &str, top: &str) -> bool {
    path.strip_prefix(top)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn plugins(said: Option<&Value>) -> Vec<String> {
    let rows = said.and_then(|said| said["plugins"].as_object());
    rows.into_iter()
        .flat_map(|rows| rows.keys().cloned())
        .collect()
}

pub fn restore(name: &str, wanted: Option<&str>) -> Result<String, String> {
    let _alone = alone()?;
    let said = copy(name)?;
    let wanted = wanted
        .map(|wanted| wanted.trim().trim_matches('/'))
        .filter(|w| !w.is_empty());
    let mut rows: Rows = said
        .files
        .into_iter()
        .filter(|(path, _)| safe(path) && wanted.is_none_or(|wanted| inside(path, wanted)))
        .collect();
    if rows.is_empty() {
        return Err(format!(
            "{} is not in the copy {}",
            wanted.unwrap_or("Gray"),
            said.name
        ));
    }
    let lock = match wanted {
        Some("plugins/lock.json") => None,
        _ => rows.remove("plugins/lock.json"),
    };
    for (path, row) in &rows {
        unpack(path, row)?;
    }
    let undo = match files().is_empty() {
        true => None,
        false => copy_all("before bringing something back", true)?.name,
    };
    let (mut done, mut busy) = (0, Vec::new());
    for (path, row) in &rows {
        let (target, mut body) = (home().join(path), unpack(path, row)?);
        if target.is_file() && contents(path, &target).as_ref() == Some(&body) {
            continue;
        }
        if in_use(path) {
            busy.push(path.clone());
            continue;
        }
        if path == "config.json" {
            body = with_keys_of(read(&target), &body)?;
        }
        put(
            &fs::canonicalize(&target).unwrap_or(target),
            &body,
            row.mode,
        )?;
        done += 1;
    }
    let mut files = latest().map_or(Rows::new(), |copy| copy.files);
    rows.retain(|path, _| !busy.contains(path));
    if rows
        .iter()
        .any(|(path, row)| files.get(path).is_none_or(|old| old.sha != row.sha))
    {
        files.extend(rows);
        write_copy(
            &format!("after bringing back {}", wanted.unwrap_or("everything")),
            files,
            false,
        )?;
    }
    let mut out = Vec::new();
    if done == 0 {
        if let Some(undo) = undo {
            drop_copy(&undo);
        }
        out.push("Nothing was different.".into());
    } else {
        let many = if done == 1 { "" } else { "s" };
        let undo = undo.map_or(String::new(), |undo| {
            format!(" What was there before is in {undo}.")
        });
        out.push(format!(
            "Brought back {done} file{many} from {}.{undo}",
            said.name
        ));
    }
    if !busy.is_empty() {
        busy.truncate(10);
        out.push(format!(
            "Left alone, because these chats are open: {}",
            busy.join(", ")
        ));
    }
    if let (Some(lock), None) = (lock, wanted) {
        let had = serde_json::from_slice(&unpack("plugins/lock.json", &lock)?).ok();
        let here = plugins(read(&home().join("plugins/lock.json")).as_ref());
        let mut missing = plugins(had.as_ref());
        missing.retain(|name| !here.contains(name));
        if !missing.is_empty() {
            out.push(format!(
                "Plugins are not copied. Install these again: {}",
                missing.join(", ")
            ));
        }
        out.push("Keys and sign-ins are not copied either, so sign in again where needed.".into());
    }
    Ok(out.join("\n"))
}
