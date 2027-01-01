use std::collections::BTreeSet;

use gpui_kit::*;

use crate::app::{Gray, complain};
use crate::chat::flash;
use crate::config::kept;

const KIND: &str = "bookmarks";

pub fn load(session: Option<&str>) -> BTreeSet<u64> {
    kept::load(KIND, session)
}

impl Gray {
    pub fn toggle_bookmark(
        &mut self,
        side: usize,
        t: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let key = self.talks[side].key;
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let Some(started) = conv.turns.get(t).map(|turn| turn.started) else {
            return;
        };
        let mut marks = conv.bookmarks.clone();
        let added = marks.insert(started);
        if !added {
            marks.remove(&started);
        }
        if let Err(why) = kept::save(KIND, conv.session.as_deref(), &marks) {
            return complain(why, window, cx);
        }
        conv.bookmarks = marks;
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
