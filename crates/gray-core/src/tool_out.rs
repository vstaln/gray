use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use crate::agent::ToolOutput;
use crate::spill;

pub const MAX_LINES: usize = 2000;

pub const DEFAULT_INLINE_BYTES: usize = 12_000;

pub const MIN_INLINE_BYTES: usize = 1024;

static INLINE_BYTES: AtomicUsize = AtomicUsize::new(DEFAULT_INLINE_BYTES);

pub fn set_inline_bytes(bytes: usize) {
    INLINE_BYTES.store(bytes.max(MIN_INLINE_BYTES), Ordering::Relaxed);
}

pub fn inline_bytes() -> usize {
    INLINE_BYTES.load(Ordering::Relaxed)
}

pub const MAX_ERROR_BYTES: usize = 8192;

pub fn unknown_tool(name: &str, available: &[String]) -> String {
    let list = if available.is_empty() {
        "none".to_string()
    } else {
        available.join(", ")
    };
    format!("Tool '{name}' does not exist. Available tools: {list}.")
}

pub fn missing_required_argument(def: &crate::message::ToolDef, args: &Value) -> Option<String> {
    let sent = args.as_object()?;
    let required: Vec<&str> = def
        .parameters
        .get("required")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|key| !sent.contains_key(*key))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let props: Vec<String> = def
        .parameters
        .get("properties")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .map(|(key, schema)| {
                    let kind = schema.get("type").and_then(Value::as_str).unwrap_or("any");
                    let tag = if required.contains(&key.as_str()) {
                        ", required"
                    } else {
                        ""
                    };
                    format!("{key} ({kind}{tag})")
                })
                .collect()
        })
        .unwrap_or_default();
    let noun = if missing.len() == 1 {
        "argument"
    } else {
        "arguments"
    };
    let names: Vec<String> = missing.iter().map(|key| format!("'{key}'")).collect();
    let sent_names: Vec<&str> = sent.keys().map(String::as_str).collect();
    let sent_text = if sent_names.is_empty() {
        "nothing".to_string()
    } else {
        sent_names.join(", ")
    };
    let params = if props.is_empty() {
        "none".to_string()
    } else {
        props.join(", ")
    };
    Some(format!(
        "Tool '{}' is missing required {noun} {}. Parameters: {params}. You sent: {sent_text}.",
        def.name,
        names.join(", ")
    ))
}

pub fn truncate_output(text: &str) -> String {
    cut(text, MAX_LINES, inline_bytes(), 1, 3)
}

pub fn truncate_error(text: &str) -> String {
    cut(text, MAX_LINES, MAX_ERROR_BYTES, 1, 4)
}

fn cut(text: &str, max_lines: usize, max_bytes: usize, head_share: usize, shares: usize) -> String {
    let total_lines = text.lines().count();
    if total_lines <= max_lines && text.len() <= max_bytes {
        return text.to_string();
    }
    let head_lines = max_lines * head_share / shares;
    let head_bytes = max_bytes * head_share / shares;
    let mut head_end = 0;
    let mut head_kept = 0;
    for piece in text.split_inclusive('\n') {
        if head_kept >= head_lines {
            break;
        }
        if head_end + piece.len() > head_bytes {
            if head_kept == 0 || head_end < head_bytes / 2 {
                head_end = text.floor_char_boundary(head_bytes);
            }
            break;
        }
        head_end += piece.len();
        head_kept += 1;
    }
    let tail_lines = max_lines - head_lines;
    let tail_bytes = max_bytes - head_bytes;
    let mut tail_start = text.len();
    let mut tail_kept = 0;
    for piece in text.split_inclusive('\n').rev() {
        if tail_kept >= tail_lines {
            break;
        }
        let used = text.len() - tail_start;
        if used + piece.len() > tail_bytes {
            if tail_kept == 0 || used < tail_bytes / 2 {
                tail_start = text.ceil_char_boundary(text.len() - tail_bytes);
            }
            break;
        }
        tail_start -= piece.len();
        tail_kept += 1;
    }
    if head_end >= tail_start {
        return text.to_string();
    }
    let head = &text[..head_end];
    let tail = &text[tail_start..];
    let head_boundary = head_end == 0 || text.as_bytes()[head_end - 1] == b'\n';
    let tail_boundary =
        tail_start == 0 || tail_start == text.len() || text.as_bytes()[tail_start - 1] == b'\n';
    let head_seen = head.lines().count();
    let tail_seen = tail.lines().count();
    let first = if head_boundary {
        head_seen + 1
    } else {
        head_seen
    };
    let last = if tail_boundary {
        total_lines - tail_seen
    } else {
        total_lines - tail_seen + 1
    };
    let omitted = spill::fmt_bytes(tail_start - head_end);
    let marker = if head_boundary && tail_boundary {
        format!("[… lines {first}-{last} of {total_lines} omitted ({omitted}) …]")
    } else if first == last {
        format!("[… {omitted} omitted inside line {first} of {total_lines} …]")
    } else {
        format!("[… lines {first}-{last} of {total_lines} partly omitted ({omitted}) …]")
    };
    let mut out = String::with_capacity(head.len() + tail.len() + marker.len() + 2);
    out.push_str(head);
    if !head.is_empty() && !head.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&marker);
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(tail);
    }
    out
}

pub fn finish(raw: String) -> ToolOutput {
    ToolOutput::ok(recoverable(&raw, truncate_output(&raw)))
}

pub fn fail(raw: String) -> ToolOutput {
    ToolOutput::error(recoverable(&raw, truncate_error(&raw)))
}

fn recoverable(original: &str, shown: String) -> String {
    if shown == original {
        return shown;
    }
    let Some(handle) = spill::store(original) else {
        return shown;
    };
    let lines = original.lines().count();
    format!("{shown}{}", spill::footer(&handle, original.len(), lines))
}

pub fn get_str(args: &Value, key: &str) -> Result<String, ToolOutput> {
    match args.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(fail(format!("invalid argument '{key}': expected string"))),
        None => Err(fail(format!("missing required argument '{key}'"))),
    }
}

pub fn get_opt_u64(args: &Value, key: &str) -> Result<Option<u64>, ToolOutput> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_u64().map(Some).ok_or_else(|| {
            fail(format!(
                "invalid argument '{key}': expected non-negative integer"
            ))
        }),
        Some(_) => Err(fail(format!("invalid argument '{key}': expected integer"))),
    }
}

pub fn resolve_path(cwd: &std::path::Path, p: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(p);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}
