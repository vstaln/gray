use super::*;
use gray_core::agent::Mention;
use std::sync::Mutex;

#[derive(Default)]
struct Popup {
    asked: Option<(String, PathBuf)>,
    pending: bool,
    fresh: bool,
    rows: Vec<Mention>,
}

static POPUP: Mutex<Option<Popup>> = Mutex::new(None);

fn with_popup<T>(f: impl FnOnce(&mut Popup) -> T) -> T {
    let mut slot = POPUP.lock().unwrap_or_else(|e| e.into_inner());
    f(slot.get_or_insert_with(Popup::default))
}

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
    with_popup(|p| std::mem::take(&mut p.fresh))
}

pub(crate) fn pending() -> bool {
    with_popup(|p| p.pending)
}

pub(crate) fn close() {
    with_popup(|p| *p = Popup::default());
}

pub(crate) fn matches(word: &str, cwd: &Path) -> Vec<(String, String)> {
    let hooks = gray_plugin::input_mention_hooks();
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return Vec::new();
    };
    if hooks.is_empty() {
        return Vec::new();
    }
    let query = word.strip_prefix('@').unwrap_or(word).to_string();
    let asked = (query, cwd.to_path_buf());
    with_popup(|p| {
        if p.asked.as_ref() != Some(&asked) {
            p.asked = Some(asked.clone());
            p.pending = true;
            runtime.spawn(async move {
                let mut rows = Vec::new();
                for hook in hooks {
                    rows.extend(hook.input_mention(&asked.0).await);
                }
                with_popup(|p| {
                    if p.asked.as_ref() == Some(&asked) {
                        p.rows = rows;
                        p.pending = false;
                        p.fresh = true;
                    }
                });
            });
        }
        p.rows
            .iter()
            .map(|m| (format!("@{}", m.label), m.detail.clone()))
            .collect()
    })
}

pub(crate) fn accept(tui: &mut Tui) -> bool {
    let Some(range) = token(tui.textarea.text(), tui.textarea.cursor()) else {
        return false;
    };
    let Some(row) = tui
        .matches
        .get(tui.sel)
        .and_then(|(name, _)| name.strip_prefix('@'))
        .and_then(|label| with_popup(|p| p.rows.iter().find(|m| m.label == label).cloned()))
    else {
        return false;
    };
    tui.history_idx = None;
    tui.matches.clear();
    tui.sel = 0;
    close();
    let full = Path::new(&tui.cwd).join(&row.label);
    let spaced = tui.textarea.text()[range.end..].starts_with(char::is_whitespace);
    if is_attachable_path(&full.to_string_lossy()) {
        tui.textarea.replace_range(range, "");
        attach_image(tui, full);
    } else {
        tui.textarea.replace_range(range, &row.insert);
    }
    if spaced {
        tui.textarea.move_right();
    } else {
        tui.textarea.insert_str(" ");
    }
    true
}
