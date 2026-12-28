use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::clip;

const CONTINUE_TAIL: &str =
    "Continue the pending user request using the retained context and summary.";
const CONTINUE: &str = "Continue from where you left off.";
pub const TOOL_CLIP: usize = 2_000;
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);

pub fn session_lock(session: &str) -> Arc<Mutex<()>> {
    let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(session.to_string()).or_default().clone()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Media { media_type: String, data: String },
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Record {
    pub vendor_session: String,
    #[serde(default)]
    pub home: Option<PathBuf>,
    pub seen: Vec<String>,
}

pub struct SessionDir(PathBuf);

impl SessionDir {
    pub fn open(root: &Path, session: &str) -> std::io::Result<Self> {
        let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let name: String = session
            .chars()
            .map(|c| if safe(c) { c } else { '_' })
            .collect();
        let dir = root.join(name);
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn load(&self) -> Option<Record> {
        serde_json::from_slice(&std::fs::read(self.0.join("record.json")).ok()?).ok()
    }

    pub fn save(&self, record: &Record) -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        serde_json::to_writer(&mut file, record)?;
        file.persist(self.0.join("record.json"))?;
        Ok(())
    }

    pub fn forget(&self) {
        let _ = std::fs::remove_file(self.0.join("record.json"));
    }
}

pub fn sweep(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let used = std::fs::metadata(entry.path().join("record.json"))
            .or_else(|_| entry.metadata())
            .and_then(|meta| meta.modified())
            .unwrap_or_else(|_| SystemTime::now());
        if used.elapsed().is_ok_and(|age| age > KEEP) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn is_user(item: &Value) -> bool {
    item["role"] == "user"
}

fn parts(item: &Value) -> Vec<Part> {
    if let Some(text) = item["content"].as_str() {
        return if text.is_empty() || text == CONTINUE_TAIL {
            Vec::new()
        } else {
            vec![Part::Text(text.to_string())]
        };
    }
    item["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            if let Some(text) = part["text"].as_str() {
                return (!text.is_empty()).then(|| Part::Text(text.to_string()));
            }
            let url = part["image_url"].as_str().or(part["file_data"].as_str())?;
            let (media_type, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
            Some(Part::Media {
                media_type: media_type.to_string(),
                data: data.to_string(),
            })
        })
        .collect()
}

fn text_of(item: &Value) -> Option<String> {
    let texts: Vec<String> = parts(item)
        .into_iter()
        .filter_map(|part| match part {
            Part::Text(text) => Some(text),
            Part::Media { .. } => None,
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n"))
}

fn hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

fn user_texts(input: &[Value]) -> impl Iterator<Item = (usize, String)> + '_ {
    input
        .iter()
        .enumerate()
        .filter(|(_, item)| is_user(item))
        .filter_map(|(at, item)| Some((at, hash(&text_of(item)?))))
}

pub fn seen(input: &[Value]) -> Vec<String> {
    user_texts(input).map(|(_, hash)| hash).collect()
}

pub fn continuing(input: &[Value], seen: &[String]) -> Option<Vec<Part>> {
    let users: Vec<(usize, String)> = user_texts(input).collect();
    let known = users.get(..seen.len()).filter(|known| !known.is_empty())?;
    if !known.iter().map(|(_, hash)| hash).eq(seen) {
        return None;
    }
    let mut from = known.last()?.0 + 1;
    from += input[from..]
        .iter()
        .take_while(|i| is_user(i) && text_of(i).is_none())
        .count();
    from += input[from..].iter().take_while(|i| !is_user(i)).count();
    Some(compose(
        &input[from..],
        "conversation_you_missed",
        TOOL_CLIP,
    ))
}

pub fn fresh(input: &[Value], tool_clip: usize) -> Vec<Part> {
    compose(input, "conversation_so_far", tool_clip)
}

fn compose(items: &[Value], tag: &str, tool_clip: usize) -> Vec<Part> {
    let split = items
        .iter()
        .rposition(|item| !is_user(item))
        .map_or(0, |at| at + 1);
    let mut out = Vec::new();
    if split > 0 {
        let lines: Vec<String> = items[..split]
            .iter()
            .filter_map(|i| transcript_line(i, tool_clip))
            .collect();
        if !lines.is_empty() {
            out.push(Part::Text(format!(
                "<{tag}>\n{}\n</{tag}>",
                lines.join("\n\n")
            )));
        }
    }
    let before = out.len();
    out.extend(items[split..].iter().flat_map(parts));
    if out.len() == before {
        out.push(Part::Text(CONTINUE.to_string()));
    }
    out
}

fn transcript_line(item: &Value, tool_clip: usize) -> Option<String> {
    let body = |value: &Value| match value {
        Value::String(text) => clip(text, tool_clip),
        Value::Array(items) => {
            let texts: Vec<&str> = items.iter().filter_map(|i| i["text"].as_str()).collect();
            clip(&texts.join("\n"), tool_clip)
        }
        other => clip(&other.to_string(), tool_clip),
    };
    match item["type"].as_str() {
        Some("function_call") => Some(format!(
            "[assistant ran {} {}]",
            item["name"].as_str().unwrap_or("a tool"),
            body(&item["arguments"])
        )),
        Some("function_call_output") => Some(format!("[tool result]\n{}", body(&item["output"]))),
        Some("reasoning") => None,
        _ => {
            let text = text_of(item).or_else(|| is_user(item).then(|| "[attachment]".into()))?;
            let role = item["role"].as_str().unwrap_or("assistant");
            Some(format!("{role}: {text}"))
        }
    }
}
