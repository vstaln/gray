use super::*;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MAX_ENTRIES: usize = 200_000;
const MAX_MATCHES: usize = 50;
const RESCAN_AFTER: Duration = Duration::from_secs(5);

struct Entry {
    path: String,
    lower: String,
    is_dir: bool,
}

struct Index {
    root: PathBuf,
    entries: Arc<Vec<Entry>>,
    scanned: Option<Instant>,
    scanning: bool,
}

static INDEX: Mutex<Option<Index>> = Mutex::new(None);
static FRESH: AtomicBool = AtomicBool::new(false);

pub(crate) fn token(text: &str, cursor: usize) -> Option<std::ops::Range<usize>> {
    let cursor = cursor.min(text.len());
    let start = text[..cursor]
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[cursor..]
        .find(char::is_whitespace)
        .map_or(text.len(), |i| cursor + i);
    (start < cursor && text[start..end].starts_with('@')).then_some(start..end)
}

pub(crate) fn take_fresh() -> bool {
    FRESH.swap(false, Ordering::Relaxed)
}

fn entries(root: &Path) -> Arc<Vec<Entry>> {
    let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|i| i.root != root) {
        *slot = Some(Index {
            root: root.to_path_buf(),
            entries: Arc::default(),
            scanned: None,
            scanning: false,
        });
    }
    let index = slot.as_mut().expect("set above");
    if !index.scanning && index.scanned.is_none_or(|at| at.elapsed() > RESCAN_AFTER) {
        index.scanning = true;
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let found = Arc::new(scan(&root));
            let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = slot.as_mut().filter(|i| i.root == root) {
                index.entries = found;
                index.scanned = Some(Instant::now());
                index.scanning = false;
                FRESH.store(true, Ordering::Relaxed);
            }
        });
    }
    index.entries.clone()
}

fn scan(root: &Path) -> Vec<Entry> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter_map(|e| {
            let rel = e.path().strip_prefix(root).ok()?.to_str()?;
            (!rel.is_empty()).then(|| Entry {
                path: rel.to_string(),
                lower: rel.to_lowercase(),
                is_dir: e.path().is_dir(),
            })
        })
        .take(MAX_ENTRIES)
        .collect()
}

fn rank(path: &str, query: &str) -> Option<u8> {
    let name = path.rsplit(std::path::is_separator).next().unwrap_or(path);
    if query.is_empty() {
        return (name.len() == path.len()).then_some(0);
    }
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if path.starts_with(query) {
        Some(2)
    } else if name.contains(query) {
        Some(3)
    } else if path.contains(query) {
        Some(4)
    } else {
        let mut chars = path.chars();
        query.chars().all(|q| chars.any(|c| c == q)).then_some(5)
    }
}

pub(crate) fn matches(word: &str, root: &Path) -> Vec<(String, String)> {
    let query = word.trim_start_matches('@').to_lowercase();
    let entries = entries(root);
    let mut hits: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            let len = if query.is_empty() { 0 } else { e.path.len() };
            let depth = e.path.matches(std::path::is_separator).count();
            let hidden = e.path.starts_with('.');
            Some(((rank(&e.lower, &query)?, hidden, depth, len, &e.path), e))
        })
        .collect();
    hits.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    hits.into_iter()
        .take(MAX_MATCHES)
        .map(|(_, e)| {
            let kind = if e.is_dir { "Dir" } else { "File" };
            (format!("@{}", e.path), kind.to_string())
        })
        .collect()
}

pub(crate) fn accept(tui: &mut Tui) -> bool {
    let Some(range) = token(tui.textarea.text(), tui.textarea.cursor()) else {
        return false;
    };
    let Some(path) = tui
        .matches
        .get(tui.sel)
        .and_then(|(name, _)| name.strip_prefix('@'))
        .map(str::to_string)
    else {
        return false;
    };
    tui.history_idx = None;
    tui.matches.clear();
    tui.sel = 0;
    let full = Path::new(&tui.cwd).join(&path);
    let spaced = tui.textarea.text()[range.end..].starts_with(char::is_whitespace);
    if is_attachable_path(&full.to_string_lossy()) {
        tui.textarea.replace_range(range, "");
        attach_image(tui, full);
    } else {
        let slash = if full.is_dir() { "/" } else { "" };
        let quote = if path.contains(char::is_whitespace) {
            "\""
        } else {
            ""
        };
        tui.textarea
            .replace_range(range, &format!("{quote}{path}{slash}{quote}"));
    }
    if spaced {
        tui.textarea.move_right();
    } else {
        tui.textarea.insert_str(" ");
    }
    true
}
