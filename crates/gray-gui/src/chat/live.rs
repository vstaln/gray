use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::chat::model::Tool;
use crate::config::prefs::gray_home;

const TAIL: u64 = 256 * 1024;
const SETTLED: Duration = Duration::from_secs(2);

pub type Stamp = (u64, Option<SystemTime>);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sight {
    pub stamp: Option<Stamp>,
    pub working: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    Waiting,
    Taken,
    Gone,
}

/// One scheduled wake of a chat, as the gateway keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wake {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub repeats: Option<String>,
    pub next: Option<i64>,
    pub paused: bool,
    pub trouble: Option<String>,
}

impl Wake {
    fn read(job: &Value) -> Option<(String, Self)> {
        let paused = match job["state"].as_str() {
            None | Some("active") => job["enabled"] == false,
            Some("paused") => true,
            _ => return None,
        };
        let origin = &job["origin"];
        if job["deliver"] != "origin" || origin["platform"] != "repl" {
            return None;
        }
        let text = |key: &str| job[key].as_str().unwrap_or_default().trim().to_string();
        let trouble = match job["last_status"].as_str() {
            None | Some("ok") => None,
            _ => Some(text("last_error"))
                .filter(|said| !said.is_empty())
                .or_else(|| Some("The last run failed".into())),
        };
        let wake = Self {
            id: job["id"].as_str()?.into(),
            name: text("name"),
            prompt: text("prompt"),
            repeats: repeats(&job["schedule"]),
            next: job["next_run_at"].as_i64().filter(|_| !paused),
            paused,
            trouble,
        };
        (paused || wake.next.is_some()).then_some((origin["chat"].as_str()?.into(), wake))
    }

    pub fn when(&self) -> String {
        match self.next {
            Some(at) => due(at),
            None => "paused".into(),
        }
    }
}

fn repeats(schedule: &Value) -> Option<String> {
    if let Some(secs) = schedule["Interval"]["secs"].as_i64() {
        return Some(match secs {
            3_600 => "every hour".into(),
            86_400 => "every day".into(),
            604_800 => "every week".into(),
            _ => format!("every {}", until(secs)),
        });
    }
    schedule["Cron"]["expr"].as_str().map(str::to_string)
}

fn due(at: i64) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |now| now.as_secs() as i64);
    match at - now {
        ..=0 => "now".to_string(),
        left => format!("in {}", until(left)),
    }
}

/// Whether the gateway runs in the background, which is what keeps wakes going
/// once no window has the chat open.
pub fn gateway_runs() -> bool {
    #[cfg(unix)]
    return std::os::unix::net::UnixStream::connect(gray_home().join("gateway.sock")).is_ok();
    #[cfg(not(unix))]
    false
}

#[derive(Default)]
pub struct Wakes {
    changed: Option<SystemTime>,
    due: HashMap<String, Vec<Wake>>,
}

impl Wakes {
    pub fn read(&mut self) {
        let path = gray_home().join("cron").join("jobs.json");
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if changed == self.changed {
            return;
        }
        self.changed = changed;
        let jobs = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes).ok());
        self.keep(&jobs.unwrap_or_default());
    }

    fn keep(&mut self, jobs: &[Value]) {
        self.due.clear();
        for (chat, wake) in jobs.iter().filter_map(Wake::read) {
            self.due.entry(chat).or_default().push(wake);
        }
        for wakes in self.due.values_mut() {
            wakes.sort_by_key(|w| (w.next.is_none(), w.next));
        }
    }

    pub fn of(&self, id: &str) -> Vec<Wake> {
        self.due.get(id).cloned().unwrap_or_default()
    }
}

/// The line under the message box: how many wakes wait, and when the next is.
pub fn wakes_line(wakes: &[Wake]) -> Option<String> {
    let Some(at) = wakes.iter().filter_map(|w| w.next).min() else {
        return match wakes.len() {
            0 => None,
            1 => Some("wake paused".into()),
            n => Some(format!("{n} wakes paused")),
        };
    };
    let when = due(at);
    Some(match wakes.iter().filter(|w| !w.paused).count() {
        1 => format!("wake {when}"),
        n => format!("{n} wakes, next {when}"),
    })
}

fn until(secs: i64) -> String {
    let (days, hours) = (secs / 86_400, secs % 86_400 / 3600);
    match secs {
        ..60 => format!("{secs}s"),
        60..3600 => format!("{}m", (secs + 59) / 60),
        3600..86_400 => format!("{hours}h {}m", secs % 3600 / 60).replace("h 0m", "h"),
        _ => format!("{days}d {hours}h").replace("d 0h", "d"),
    }
}

fn sessions() -> PathBuf {
    gray_home().join("sessions")
}

fn locked(path: &Path) -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn session_file(id: &str, ext: &str) -> Option<PathBuf> {
    safe_id(id).then(|| sessions().join(format!("{id}.{ext}")))
}

fn holder(id: &str) -> Value {
    let Some(path) = session_file(id, "open") else {
        return Value::Null;
    };
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn title(id: &str) -> Option<String> {
    let title = std::fs::read_to_string(session_file(id, "title")?).ok()?;
    Some(title.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn name(id: &str) -> Option<String> {
    if !session_file(id, "jsonl")?.exists() {
        return None;
    }
    title(id).or_else(|| Some("Another chat".into()))
}

fn header(id: &str) -> Option<Value> {
    let file = std::fs::File::open(session_file(id, "jsonl")?).ok()?;
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(file), &mut line).ok()?;
    serde_json::from_str(&line).ok()
}

pub fn folder(id: &str) -> Option<PathBuf> {
    Some(header(id)?["cwd"].as_str()?.into())
}

pub fn held(id: &str) -> bool {
    session_file(id, "open").is_some_and(|path| locked(&path))
}

pub const WINDOW: &str = "another window";

pub fn place(id: &str) -> &'static str {
    let pid = holder(id)["pid"].as_u64().unwrap_or_default();
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    match line.split(|b| *b == 0).any(|word| word == b"--stdio") {
        true => WINDOW,
        false => "a terminal",
    }
}

pub fn served(id: &str) -> bool {
    let pid = holder(id)["pid"].as_u64().unwrap_or_default();
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let parent = status
        .lines()
        .find_map(|line| line.strip_prefix("PPid:"))
        .unwrap_or_default()
        .trim();
    let line = std::fs::read(format!("/proc/{parent}/cmdline")).unwrap_or_default();
    line.split(|b| *b == 0).nth(1) == Some(b"serve".as_slice())
}

fn tail(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn working(id: &str) -> bool {
    static KNOWN: Mutex<BTreeMap<String, (Stamp, u64, bool)>> = Mutex::new(BTreeMap::new());
    if session_file(id, "ended").is_none_or(|p| p.exists()) {
        return false;
    }
    let since = holder(id)["started_ms"].as_u64().unwrap_or_default();
    let Some(path) = session_file(id, "jsonl") else {
        return false;
    };
    let Some(now) = stamp(id) else {
        return false;
    };
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((then, from, working)) = known().get(id)
        && (*then, *from) == (now, since)
    {
        return *working;
    }
    let working = midway(&tail(&path).unwrap_or_default(), since);
    known().insert(id.into(), (now, since, working));
    working
}

fn midway(text: &str, since: u64) -> bool {
    for line in text.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        if message["injected"] == true {
            continue;
        }
        let recent = || entry["timestamp"].as_u64().is_none_or(|at| at >= since);
        let mut parts = message["content"].as_array().into_iter().flatten();
        match message["role"].as_str() {
            Some("user") => return recent(),
            Some("assistant") => return parts.any(|p| p["type"] == "tool_use") && recent(),
            _ => {}
        }
    }
    false
}

pub fn sight(id: &str) -> Sight {
    Sight {
        stamp: stamp(id),
        working: held(id).then(|| working(id)),
    }
}

fn open_ids() -> Vec<String> {
    static LISTED: Mutex<Option<(SystemTime, Vec<String>)>> = Mutex::new(None);
    let changed = std::fs::metadata(sessions()).and_then(|dir| dir.modified());
    let mut listed = LISTED.lock().unwrap_or_else(|e| e.into_inner());
    if let (Some((then, ids)), Ok(now)) = (&*listed, &changed)
        && then == now
    {
        return ids.clone();
    }
    let ids: Vec<String> = std::fs::read_dir(sessions())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            Some(name.to_str()?.strip_suffix(".open")?.to_string())
        })
        .collect();
    let settled = |at: &SystemTime| at.elapsed().is_ok_and(|age| age > SETTLED);
    *listed = changed.ok().filter(settled).map(|at| (at, ids.clone()));
    ids
}

pub fn scan() -> HashMap<String, bool> {
    open_ids()
        .into_iter()
        .filter(|id| held(id))
        .map(|id| {
            let working = working(&id);
            (id, working)
        })
        .collect()
}

pub fn helper(id: &str) -> bool {
    header(id).is_some_and(|header| header["origin"].is_string())
}

fn pending(session: &str, send: &str) -> Option<PathBuf> {
    if !safe_id(session) || !safe_id(send) {
        return None;
    }
    let inbox = gray_home().join("cron").join("inbox").join(session);
    std::fs::read_dir(inbox)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            std::fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|entry| entry["id"] == send)
        })
}

pub fn fate(session: &str, send: &str) -> Fate {
    if !safe_id(session) || !safe_id(send) {
        return Fate::Gone;
    }
    let receipt = gray_home()
        .join("cron")
        .join("send-receipts")
        .join(format!("{send}.json"));
    if pending(session, send).is_some() {
        Fate::Waiting
    } else if receipt.exists() {
        Fate::Taken
    } else {
        Fate::Gone
    }
}

fn stop_file(session: &str) -> Option<PathBuf> {
    if !safe_id(session) {
        return None;
    }
    let inbox = gray_home().join("cron").join("inbox");
    Some(inbox.join(session).join(".stop"))
}

pub fn ask_stop(session: &str) -> std::io::Result<()> {
    let Some(file) = stop_file(session) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    };
    if let Some(inbox) = file.parent() {
        std::fs::create_dir_all(inbox)?;
    }
    std::fs::write(file, "")
}

pub fn unheard(session: &str) -> bool {
    stop_file(session).is_some_and(|file| std::fs::remove_file(file).is_ok())
}

pub fn withdraw(session: &str, send: &str) -> bool {
    pending(session, send).is_some_and(|path| std::fs::remove_file(path).is_ok())
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Preview {
    pub activity: Option<String>,
    pub asked: Option<String>,
    pub replied: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FeedKind {
    User,
    Tool,
    Thinking,
    Reply,
}

impl FeedItem {
    fn said(kind: FeedKind, text: String) -> Self {
        Self {
            kind,
            text,
            tool: None,
            images: Vec::new(),
        }
    }
}

pub struct FeedItem {
    pub kind: FeedKind,
    pub text: String,
    pub tool: Option<Tool>,
    pub images: Vec<PathBuf>,
}

impl PartialEq for FeedItem {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.text == other.text
            && self.images == other.images
            && match (&self.tool, &other.tool) {
                (Some(a), Some(b)) => {
                    a.id == b.id
                        && a.name == b.name
                        && a.args == b.args
                        && a.output == b.output
                        && a.exit == b.exit
                        && a.failed == b.failed
                        && a.done == b.done
                        && a.elapsed_ms == b.elapsed_ms
                        && a.began == b.began
                        && a.tail == b.tail
                        && a.images
                            .iter()
                            .map(|p| &p.path)
                            .eq(b.images.iter().map(|p| &p.path))
                }
                (None, None) => true,
                _ => false,
            }
    }
}

pub fn stamp(id: &str) -> Option<Stamp> {
    let about = std::fs::metadata(session_file(id, "jsonl")?).ok()?;
    Some((about.len(), about.modified().ok()))
}

fn clipped(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let head: String = collapsed
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect();
        format!("{head}…")
    }
}

fn is_system_text(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("[Context update]")
        || t.starts_with("[Background task")
        || t.starts_with("[Cron delivery: ")
        || t.starts_with("<kit>")
        || t.starts_with("[Wake] ")
}

fn describe_tool(part: &Value) -> String {
    let name = part["name"].as_str().unwrap_or("tool");
    let args = &part["args"];
    let input = if args.is_object() {
        args
    } else {
        &part["input"]
    };
    if matches!(name, "bash" | "shell")
        && let Some(cmd) = input["command"].as_str()
    {
        if let Some(deeds) = crate::chat::shell::deeds(cmd) {
            let line = crate::chat::shell::summary(&deeds);
            if !line.is_empty() {
                return clipped(&line, 64);
            }
        }
        let first = cmd.lines().find(|l| !l.trim().is_empty()).unwrap_or(cmd);
        return clipped(&format!("Running {first}"), 64);
    }
    for key in ["path", "file_path", "file", "pattern", "query", "url"] {
        if let Some(val) = input[key].as_str().filter(|s| !s.is_empty()) {
            let base = crate::chat::model::base(val);
            return clipped(&format!("{name} {base}"), 64);
        }
    }
    name.replace(['_', '-'], " ")
}

pub fn preview(id: &str) -> Preview {
    let Some(path) = session_file(id, "jsonl") else {
        return Preview::default();
    };
    let text = tail(&path).unwrap_or_default();
    let mut out = Preview::default();
    for line in text.lines().rev() {
        if out.activity.is_some() && out.asked.is_some() && out.replied.is_some() {
            break;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        if message["injected"] == true {
            continue;
        }
        let role = message["role"].as_str().unwrap_or_default();
        let parts = message["content"].as_array();
        match role {
            "assistant" => {
                for part in parts.into_iter().flatten().rev() {
                    match part["type"].as_str() {
                        Some("tool_use") if out.activity.is_none() => {
                            out.activity = Some(describe_tool(part));
                        }
                        Some("text") => {
                            if let Some(t) = part["text"].as_str()
                                && !t.trim().is_empty()
                            {
                                if out.replied.is_none() {
                                    out.replied = Some(clipped(t, 160));
                                }
                                if out.activity.is_none() {
                                    out.activity = Some("Writing".into());
                                }
                            }
                        }
                        Some("thinking") if out.activity.is_none() => {
                            out.activity = Some("Thinking".into());
                        }
                        _ => {}
                    }
                }
            }
            "user" if out.asked.is_none() => {
                for part in parts.into_iter().flatten() {
                    if part["type"] == "text"
                        && let Some(t) = part["text"].as_str()
                        && !t.trim().is_empty()
                        && !is_system_text(t)
                    {
                        out.asked = Some(clipped(t, 140));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn feed(id: &str, max_items: usize) -> Vec<FeedItem> {
    let Some(path) = session_file(id, "jsonl") else {
        return Vec::new();
    };
    let Some(media) = session_file(id, "media") else {
        return Vec::new();
    };
    let text = tail(&path).unwrap_or_default();
    let mut items: Vec<FeedItem> = Vec::new();
    let mut viewed = None;
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        if message["injected"] == true {
            continue;
        }
        let role = message["role"].as_str().unwrap_or_default();
        let parts = message["content"].as_array();
        match role {
            "user" => {
                for part in parts.into_iter().flatten() {
                    if part["type"] == "tool_result" {
                        viewed = items.iter().rposition(|item| {
                            let tool = item.tool.as_ref();
                            tool.is_some_and(|tool| part["id"] == tool.id.as_str())
                        });
                        if let Some(tool) = viewed.and_then(|at| items[at].tool.as_mut()) {
                            let said = part["content"].as_str().unwrap_or_default().trim();
                            let said = said.strip_prefix("<untrusted-output>").unwrap_or(said);
                            let said = said.strip_suffix("</untrusted-output>").unwrap_or(said);
                            tool.output = said.trim_matches('\n').to_string();
                            tool.failed = part["is_error"] == true;
                            tool.done = true;
                        }
                    }
                    if part["type"] == "image"
                        && let Some(name) =
                            part["data"].as_str().and_then(|d| d.strip_prefix("file:"))
                        && name.bytes().all(|b| b.is_ascii_hexdigit())
                        && let Some(at) = viewed.or(items.len().checked_sub(1))
                    {
                        items[at].images.push(media.join(name));
                    }
                    if part["type"] == "text"
                        && let Some(t) = part["text"].as_str()
                        && !t.trim().is_empty()
                        && !is_system_text(t)
                    {
                        viewed = None;
                        items.push(FeedItem::said(FeedKind::User, clipped(t, 280)));
                    }
                }
            }
            "assistant" => {
                for part in parts.into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("tool_use") => {
                            items.push(FeedItem {
                                tool: Some(Tool::read(part)),
                                ..FeedItem::said(FeedKind::Tool, String::new())
                            });
                        }
                        Some("text") => {
                            if let Some(t) = part["text"].as_str()
                                && !t.trim().is_empty()
                            {
                                let body = if t.len() > 2400 {
                                    let head: String = t.chars().take(2400).collect();
                                    format!("{head}…")
                                } else {
                                    t.trim().to_string()
                                };
                                items.push(FeedItem::said(FeedKind::Reply, body));
                            }
                        }
                        Some("thinking") => {
                            if let Some(t) = part["text"].as_str()
                                && !t.trim().is_empty()
                            {
                                items.push(FeedItem::said(FeedKind::Thinking, clipped(t, 120)));
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if items.len() > max_items {
        items.drain(..items.len() - max_items);
    }
    items
}
