use std::fs;
use std::io::Write;
use std::path::PathBuf;

use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::app::{Act, Choice, Gray, Prompt};
use crate::art::icons::GIcon;
use crate::chat::model::Kind;
use crate::config::prefs::{self, gray_home};

const CAP: usize = 500;
const SHOWN: usize = 2000;

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct Entry {
    text: String,
    attachments: Vec<PathBuf>,
}

pub struct Recall {
    key: usize,
    at: usize,
    entries: Vec<Entry>,
}

fn path() -> PathBuf {
    gray_home().join("history.jsonl")
}

fn line(entry: &Entry) -> String {
    let line = match entry.attachments.is_empty() {
        true => serde_json::to_string(&entry.text),
        false => serde_json::to_string(entry),
    };
    line.unwrap_or_default() + "\n"
}

fn load() -> Vec<Entry> {
    let body = fs::read_to_string(path()).unwrap_or_default();
    let entries = body.lines().filter_map(|l| {
        serde_json::from_str(l).ok().or_else(|| {
            let text = serde_json::from_str(l).ok()?;
            let attachments = Vec::new();
            Some(Entry { text, attachments })
        })
    });
    let mut entries: Vec<Entry> = entries.collect();
    entries.drain(..entries.len().saturating_sub(CAP));
    entries
}

fn private() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn save(text: &str, attachments: &[PathBuf]) -> std::io::Result<()> {
    let entry = Entry {
        text: text.into(),
        attachments: attachments.to_vec(),
    };
    let entries = load();
    if entries.last() == Some(&entry) {
        return Ok(());
    }
    let path = path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if entries.len() < CAP {
        let mut file = private().append(true).open(path)?;
        return file.write_all(line(&entry).as_bytes());
    }
    let path = fs::canonicalize(&path).unwrap_or(path);
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let kept = entries[entries.len() + 1 - CAP..].iter().chain([&entry]);
    let body: String = kept.map(line).collect();
    let mut file = private().write(true).truncate(true).open(&part)?;
    file.write_all(body.as_bytes())?;
    fs::rename(part, path)
}

pub fn record(text: &str, attachments: &[PathBuf]) {
    if text.is_empty() && attachments.is_empty() {
        return;
    }
    let path = path();
    let saved = save(text, attachments);
    let saved = saved.map_err(|e| format!("{} could not be saved: {e}", path.display()));
    prefs::settle(&path, saved);
}

impl Entry {
    fn files(&self) -> Vec<PathBuf> {
        let files = self.attachments.iter().filter(|f| f.is_file());
        files.cloned().collect()
    }
}

impl Gray {
    fn recalled(&self, cx: &App) -> Option<&Recall> {
        let recall = self.recall.as_ref()?;
        let entry = recall.entries.get(recall.at)?;
        let conv = self.conv();
        let composer = self.talks[self.at].composer.read(cx);
        let (value, cursor) = (composer.value(), composer.cursor());
        let same = recall.key == conv.key
            && *value == *entry.text
            && conv.files == entry.files()
            && conv.notes.is_empty()
            && (cursor == 0 || cursor == value.len());
        same.then_some(recall)
    }

    fn earlier(&self) -> Vec<Entry> {
        if self.prefs.recalls_all() {
            return load();
        }
        let mut entries: Vec<Entry> = Vec::new();
        for item in self.conv().turns.iter().flat_map(|turn| &turn.items) {
            let Kind::User { text, files } = &item.kind else {
                continue;
            };
            let entry = Entry {
                text: text.trim().into(),
                attachments: files.clone(),
            };
            let blank = entry.text.is_empty() && entry.attachments.is_empty();
            if !blank && entries.last() != Some(&entry) {
                entries.push(entry);
            }
        }
        entries
    }

    pub fn step_recall(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let composer = self.talks[self.at].composer.read(cx);
        if self.picking.picker.is_some()
            || !composer.focus_handle(cx).is_focused(window)
            || !composer.selected_range().is_empty()
        {
            return false;
        }
        let empty = composer.value().is_empty() && self.conv().bare();
        let key = self.conv().key;
        let now = self.recalled(cx).map(|recall| recall.at);
        let at = match now {
            Some(at) => at.checked_add_signed(by),
            None if empty && by < 0 => {
                let entries = self.earlier();
                let at = entries.len().checked_sub(1);
                self.recall = Some(Recall {
                    key,
                    at: 0,
                    entries,
                });
                at
            }
            None => return false,
        };
        let (Some(at), Some(recall)) = (at, &mut self.recall) else {
            return true;
        };
        let entry = recall.entries.get(at).cloned();
        recall.at = at;
        let (text, files) = match &entry {
            Some(entry) => (entry.text.as_str(), entry.files()),
            None => {
                self.recall = None;
                ("", Vec::new())
            }
        };
        if let Some(conv) = self.by_key(key) {
            conv.files = files;
        }
        self.keep_recall(text);
        self.fill(text, window, cx);
        self.sync(cx);
        true
    }

    fn keep_recall(&mut self, text: &str) {
        self.picking.dismissed = if text.starts_with('/') {
            text.into()
        } else {
            text.rsplit(char::is_whitespace)
                .next()
                .unwrap_or_default()
                .into()
        };
    }

    pub fn recall_choices(&self) -> Vec<Choice> {
        let mut entries = load();
        entries.reverse();
        let mut out: Vec<Choice> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in entries {
            if !seen.insert(entry.text.clone()) {
                continue;
            }
            let words: Vec<&str> = entry.text.split_whitespace().collect();
            let mut title: String = words.join(" ").chars().take(SHOWN).collect();
            if title.is_empty() {
                let names = entry.attachments.iter().filter_map(|f| f.file_name());
                let names: Vec<_> = names.map(|n| n.to_string_lossy()).collect();
                title = names.join(", ");
            }
            let files = entry.files();
            out.push(Choice {
                icon: GIcon::Clock,
                title,
                detail: String::new(),
                group: "",
                act: Act::Recall(entry.text, files),
            });
        }
        out
    }

    pub fn bring(
        &mut self,
        text: String,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.conv().key;
        let empty = self.typed_in(self.at, cx).is_empty() && self.conv().bare();
        self.keep_recall(&text);
        self.recall = None;
        if empty {
            let entries = self.earlier();
            if let Some(at) = entries.iter().rposition(|e| e.text == text) {
                self.recall = Some(Recall { key, at, entries });
            }
        }
        self.put_back(key, vec![Prompt::new(text, files)], window, cx);
        self.refocus(window, cx);
    }
}
