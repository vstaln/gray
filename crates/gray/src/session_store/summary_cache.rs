use super::title::opener_tag;
use super::*;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: &str = "gray-session-summaries 2";
const NAME: &str = "session-summaries";
const TEXT_CHARS: usize = 4000;
const HELPER_TEXT_CHARS: usize = 400;
const WORTH_SAVING: usize = 64;
const STALE: Duration = Duration::from_secs(600);

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct SummaryCore {
    pub(super) started_at: u64,
    pub(super) last_message_at: u64,
    pub(super) cwd: PathBuf,
    pub(super) first: Option<String>,
    pub(super) last: Option<String>,
    pub(super) end: SessionEnd,
    pub(super) model: String,
    pub(super) origin: Option<String>,
}

impl SummaryCore {
    pub(super) fn capped(mut self) -> Self {
        let helper = self.first.as_deref().and_then(opener_tag).is_some();
        let most = if helper {
            HELPER_TEXT_CHARS
        } else {
            TEXT_CHARS
        };
        for text in [&mut self.first, &mut self.last].into_iter().flatten() {
            if let Some((at, _)) = text.char_indices().nth(most) {
                text.truncate(at);
            }
        }
        self
    }
}

type Stamp = (u128, u64);

pub(super) struct SummaryCache {
    dir: Option<PathBuf>,
    text: String,
    rows: HashMap<String, (Stamp, Range<usize>)>,
    fresh: Mutex<HashMap<String, (Stamp, String)>>,
    old: bool,
}

pub(super) fn stamp(meta: &std::fs::Metadata) -> Option<Stamp> {
    let at = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((at.as_nanos(), meta.len()))
}

impl SummaryCache {
    pub(super) fn none() -> Self {
        Self {
            dir: None,
            text: String::new(),
            rows: HashMap::new(),
            fresh: Mutex::default(),
            old: false,
        }
    }

    pub(super) fn open(root: &Path) -> Self {
        let dir = root.parent().map(|home| home.join("cache"));
        let path = dir.as_ref().map(|dir| dir.join(NAME));
        let text = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .filter(|text| text.lines().next() == Some(VERSION))
            .unwrap_or_default();
        let old = path
            .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_none_or(|age| age > STALE);
        let mut rows = HashMap::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let mut parts = line.splitn(4, '\t');
            let (Some(id), Some(time), Some(len), Some(body)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (Ok(time), Ok(len)) = (time.parse(), len.parse()) else {
                continue;
            };
            let from = start + line.len() - body.len();
            rows.insert(id.to_string(), ((time, len), from..at));
        }
        Self {
            dir,
            text,
            rows,
            fresh: Mutex::default(),
            old,
        }
    }

    pub(super) fn get(&self, id: &str, now: Stamp) -> Option<SummaryCore> {
        let (stamp, body) = self.rows.get(id)?;
        if *stamp != now {
            return None;
        }
        serde_json::from_str(&self.text[body.clone()]).ok()
    }

    pub(super) fn put(&self, id: &str, stamp: Stamp, core: &SummaryCore) {
        if let Ok(body) = serde_json::to_string(core) {
            let mut fresh = self.fresh.lock().unwrap_or_else(|e| e.into_inner());
            fresh.insert(id.to_string(), (stamp, body));
        }
    }

    pub(super) fn save(&self, root: &Path) {
        let fresh = self.fresh.lock().unwrap_or_else(|e| e.into_inner());
        let worth = fresh.len() >= WORTH_SAVING || (self.old && !fresh.is_empty());
        let Some(dir) = self.dir.as_ref().filter(|_| worth) else {
            return;
        };
        let mut out = format!("{VERSION}\n");
        for (id, ((time, len), body)) in &self.rows {
            if !fresh.contains_key(id) && root.join(format!("{id}.jsonl")).exists() {
                let body = self.text[body.clone()].trim_end();
                out.push_str(&format!("{id}\t{time}\t{len}\t{body}\n"));
            }
        }
        for (id, ((time, len), body)) in fresh.iter() {
            out.push_str(&format!("{id}\t{time}\t{len}\t{body}\n"));
        }
        if let Err(e) = crate::util::write_private(dir, NAME, &out) {
            log::warn!("session summaries not cached: {e}");
        }
    }
}
