use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::*;

use crate::app::Gray;

const FILE_BYTES: usize = 32 * 1024;
const DRAFT_CHARS: usize = 120_000;

actions!(gray, [PasteInline]);

fn folder() -> PathBuf {
    crate::data_dir().join("pasted")
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn keep(text: &str) -> std::io::Result<PathBuf> {
    let dir = folder();
    std::fs::create_dir_all(&dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("paste-{stamp}-{}.txt", std::process::id()));
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(text.as_bytes())?;
    Ok(path)
}

impl Gray {
    pub fn paste_long(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let composer = self.talks[self.at].composer.clone();
        let too_long = {
            let composer = composer.read(cx);
            let draft = composer.value();
            let replaced = draft.get(composer.selected_range()).unwrap_or_default();
            text.len() >= FILE_BYTES || units(&draft) - units(replaced) + units(text) > DRAFT_CHARS
        };
        if !too_long {
            return false;
        }
        let Ok(path) = keep(text) else {
            return false;
        };
        composer.update(cx, |c, cx| {
            if !c.selected_range().is_empty() {
                c.replace("", window, cx);
            }
        });
        self.attach(&[path], window, cx);
        true
    }

    pub fn unpaste(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if !path.starts_with(folder()) || path.extension().is_none_or(|e| e != "txt") {
            return;
        }
        if let Ok(text) = std::fs::read_to_string(path) {
            let composer = self.talks[self.at].composer.clone();
            composer.update(cx, |c, cx| c.replace(text, window, cx));
        }
    }

    pub fn paste_inline(&mut self, _: &PasteInline, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.talks[self.at].composer.clone();
        if !composer.read(cx).focus_handle(cx).is_focused(window) {
            return cx.propagate();
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            composer.update(cx, |c, cx| c.replace(text, window, cx));
        }
    }
}
