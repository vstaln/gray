#[cfg(target_os = "windows")]
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
const UNBOUND_ID: &str = "User.gray.unboundCtrlV";
#[cfg(target_os = "windows")]
const PASTE_KEY: &str = "ctrl+v";

#[cfg(target_os = "windows")]
fn is_default_paste_id(id: &serde_json::Value) -> bool {
    id.is_null() || id.as_str() == Some("Terminal.PasteFromClipboard")
}

#[cfg(target_os = "windows")]
fn keys_include(keys: &serde_json::Value, key: &str) -> bool {
    match keys {
        serde_json::Value::String(s) => s == key,
        serde_json::Value::Array(list) => list.iter().any(|k| k.as_str() == Some(key)),
        _ => false,
    }
}

#[cfg(target_os = "windows")]
fn strip_key(keys: &mut serde_json::Value, key: &str) -> bool {
    match keys {
        serde_json::Value::String(s) => s != key,
        serde_json::Value::Array(list) => {
            list.retain(|k| k.as_str() != Some(key));
            !list.is_empty()
        }
        _ => true,
    }
}

#[cfg(target_os = "windows")]
fn wt_settings_paths() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let base = PathBuf::from(local);
    [
        base.join(r"Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json"),
        base.join(
            r"Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json",
        ),
        base.join(r"Microsoft\Windows Terminal\settings.json"),
    ]
    .into_iter()
    .filter(|p| p.is_file())
    .collect()
}

#[cfg(target_os = "windows")]
fn ensure_unbound(obj: &mut serde_json::Map<String, serde_json::Value>) -> bool {
    if obj.contains_key("keybindings") {
        ensure_unbound_split(obj)
    } else {
        ensure_unbound_legacy(obj)
    }
}

#[cfg(target_os = "windows")]
fn ensure_unbound_split(obj: &mut serde_json::Map<String, serde_json::Value>) -> bool {
    let mut changed = false;

    let actions = obj
        .entry("actions")
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let Some(actions) = actions.as_array_mut() else {
        return false;
    };
    if !actions.iter().any(|a| {
        a.get("id").and_then(|v| v.as_str()) == Some(UNBOUND_ID)
            && a.get("command").and_then(|v| v.as_str()) == Some("unbound")
    }) {
        actions.push(serde_json::json!({
            "command": "unbound",
            "id": UNBOUND_ID,
            "name": "gray: send Ctrl+V to the app",
        }));
        changed = true;
    }

    let Some(serde_json::Value::Array(bindings)) = obj.get_mut("keybindings") else {
        return changed;
    };
    let mut resolved = false;
    for b in bindings.iter_mut() {
        let Some(entry) = b.as_object_mut() else {
            continue;
        };
        let id = entry.get("id");
        if id.and_then(|v| v.as_str()) == Some(UNBOUND_ID) {
            if keys_include(
                entry.get("keys").unwrap_or(&serde_json::Value::Null),
                PASTE_KEY,
            ) {
                resolved = true;
            }
            continue;
        }
        let is_paste = id.map(is_default_paste_id).unwrap_or(true);
        if !is_paste
            || !keys_include(
                entry.get("keys").unwrap_or(&serde_json::Value::Null),
                PASTE_KEY,
            )
        {
            continue;
        }
        if let Some(keys) = entry.get_mut("keys") {
            if keys.is_string() {
                entry.insert("id".to_string(), UNBOUND_ID.into());
            } else {
                strip_key(keys, PASTE_KEY);
            }
        }
        resolved = true;
        changed = true;
    }
    bindings
        .retain(|b| !matches!(b.get("keys"), Some(serde_json::Value::Array(l)) if l.is_empty()));
    if !resolved {
        bindings.push(serde_json::json!({ "id": UNBOUND_ID, "keys": PASTE_KEY }));
        changed = true;
    }
    changed
}

#[cfg(target_os = "windows")]
fn ensure_unbound_legacy(obj: &mut serde_json::Map<String, serde_json::Value>) -> bool {
    let mut changed = false;
    let Some(serde_json::Value::Array(actions)) = obj.get_mut("actions") else {
        return false;
    };
    for a in actions.iter_mut() {
        let Some(entry) = a.as_object_mut() else {
            continue;
        };
        let cmd_is_paste = match entry.get("command") {
            None | Some(serde_json::Value::Null) => true,
            Some(c) => {
                c.as_str() == Some("paste")
                    || c.get("action").and_then(|v| v.as_str()) == Some("paste")
            }
        };
        if cmd_is_paste
            && keys_include(
                entry.get("keys").unwrap_or(&serde_json::Value::Null),
                PASTE_KEY,
            )
        {
            if let Some(keys) = entry.get_mut("keys") {
                if keys.is_string() {
                    entry.insert(
                        "command".to_string(),
                        serde_json::Value::String("unbound".into()),
                    );
                } else {
                    strip_key(keys, PASTE_KEY);
                }
            }
            changed = true;
        }
    }
    actions.retain(|a| !matches!(a.get("keys"), Some(serde_json::Value::Array(l)) if l.is_empty()));
    let already = actions.iter().any(|a| {
        a.get("command").and_then(|v| v.as_str()) == Some("unbound")
            && keys_include(a.get("keys").unwrap_or(&serde_json::Value::Null), PASTE_KEY)
    });
    if !already {
        actions.push(serde_json::json!({
            "command": "unbound",
            "keys": PASTE_KEY,
            "name": "gray: send Ctrl+V to the app",
        }));
        changed = true;
    }
    changed
}

#[cfg(target_os = "windows")]
fn update_settings_file(path: &Path) -> std::io::Result<()> {
    let body = std::fs::read_to_string(path)?;
    let mut value: serde_json::Value =
        match serde_json::from_str(&body).or_else(|_| serde_json::from_str(&strip_jsonc(&body))) {
            Ok(v) => v,
            Err(_) => return Ok(()),
        };
    let Some(obj) = value.as_object_mut() else {
        return Ok(());
    };
    if !ensure_unbound(obj) {
        return Ok(());
    }
    let backup = path.with_extension("json.gray-backup");
    if !backup.exists() {
        std::fs::copy(path, &backup)?;
    }
    let pretty = serde_json::to_string_pretty(&value).map_err(std::io::Error::other)?;
    std::fs::write(path, format!("{pretty}\n"))
}

#[cfg(target_os = "windows")]
fn strip_jsonc(src: &str) -> String {
    let b = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(src.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 1;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
            out.push(b'"');
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        } else if c == b',' {
            let next = b[i + 1..].iter().find(|x| !x.is_ascii_whitespace());
            if !matches!(next, Some(b'}') | Some(b']')) {
                out.push(b',');
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub fn ensure_ctrl_v_passthrough() {
    if std::env::var_os("WT_SESSION").is_none() {
        return;
    }
    for path in wt_settings_paths() {
        if let Err(e) = update_settings_file(&path) {
            log::warn!(
                "gray: windows terminal paste setup skipped {}: {e}",
                path.display()
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_ctrl_v_passthrough() {}
