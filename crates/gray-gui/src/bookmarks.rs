use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::*;

use crate::app::Gray;
use crate::flash;

fn path(session: &str) -> Option<PathBuf> {
    if session.is_empty() || session.contains(['/', '\\', '.']) {
        return None;
    }
    Some(
        crate::data_dir()
            .join("bookmarks")
            .join(format!("{session}.json")),
    )
}

pub fn load(session: Option<&str>) -> BTreeSet<u64> {
    let Some(file) = session.and_then(path) else {
        return BTreeSet::new();
    };
    std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(session: Option<&str>, marks: &BTreeSet<u64>) {
    let Some(file) = session.and_then(path) else {
        return;
    };
    if marks.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(marks) {
        let _ = std::fs::write(file, bytes);
    }
}

impl Gray {
    pub fn toggle_bookmark(&mut self, side: usize, t: usize, cx: &mut Context<Self>) {
        self.at = side;
        let key = self.talks[side].key;
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let Some(started) = conv.turns.get(t).map(|turn| turn.started) else {
            return;
        };
        let added = if !conv.bookmarks.remove(&started) {
            conv.bookmarks.insert(started);
            true
        } else {
            false
        };
        let session = conv.session.clone();
        let marks = conv.bookmarks.clone();
        save(session.as_deref(), &marks);
        flash::show(
            if added {
                "Bookmarked"
            } else {
                "Bookmark removed"
            },
            cx,
        );
        cx.notify();
    }
}
