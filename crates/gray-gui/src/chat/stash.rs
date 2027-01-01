use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::app::{Act, Choice, Gray, Prompt, complain};
use crate::art::icons::GIcon;
use crate::config::prefs::{gray_home, label};

#[derive(Deserialize, Serialize)]
struct Entry {
    text: String,
    attachments: Vec<PathBuf>,
}

fn path() -> PathBuf {
    gray_home().join("stash.jsonl")
}

fn lines() -> std::io::Result<Vec<String>> {
    match fs::read_to_string(path()) {
        Ok(body) => Ok(body.lines().map(str::to_string).collect()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn write(lines: &[String]) -> std::io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let path = fs::canonicalize(&path).unwrap_or(path);
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&part)?;
    for line in lines {
        writeln!(file, "{line}")?;
    }
    file.sync_all()?;
    fs::rename(part, path)
}

fn push(entry: &Entry) -> std::io::Result<()> {
    let mut all = lines()?;
    all.push(serde_json::to_string(entry)?);
    write(&all)
}

fn take(line: &str) -> std::io::Result<()> {
    let mut all = lines()?;
    if let Some(at) = all.iter().rposition(|l| l == line) {
        all.remove(at);
        write(&all)?;
    }
    Ok(())
}

fn entry(line: &str) -> Option<Entry> {
    serde_json::from_str(line).ok()
}

impl Gray {
    pub fn stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.typed_in(self.at, cx);
        let attachments = self.conv().files.clone();
        if text.trim().is_empty() && attachments.is_empty() {
            let last = lines().map(|all| all.into_iter().rev().find(|l| entry(l).is_some()));
            return match last {
                Ok(Some(line)) => self.unstash(&line, window, cx),
                Ok(None) => {
                    let said = Notification::new().message("Nothing is stashed.");
                    window.push_notification(said, cx)
                }
                Err(e) => complain(format!("The stash could not be read: {e}"), window, cx),
            };
        }
        if !self.stash_away(text, attachments, window, cx) {
            return;
        }
        self.conv_mut().files.clear();
        self.fill("", window, cx);
        self.sync(cx);
    }

    pub fn stash_away(
        &mut self,
        text: String,
        attachments: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Err(e) = push(&Entry { text, attachments }) {
            complain(format!("The message could not be stashed: {e}"), window, cx);
            return false;
        }
        let keys = self.prefs.shortcuts().into_iter().find(|s| s.id == "stash");
        let said = match keys.and_then(|s| s.keys).map(|k| label(&k)) {
            Some(keys) => format!("Stashed. {keys} on an empty box brings it back."),
            None => "Stashed.".into(),
        };
        window.push_notification(Notification::new().message(said), cx);
        true
    }

    pub fn unstash(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Entry { text, attachments }) = entry(line) else {
            return;
        };
        let key = self.conv().key;
        let files = attachments.into_iter().filter(|f| f.is_file()).collect();
        self.put_back(key, vec![Prompt::new(text, files)], window, cx);
        self.refocus(window, cx);
        self.sync(cx);
        let kept = self.keep_now().map_err(|e| e.to_string());
        if let Err(e) = kept.and_then(|_| take(line).map_err(|e| e.to_string())) {
            complain(format!("The stashed copy was kept: {e}"), window, cx);
        }
    }

    pub fn stash_choices(&self) -> Vec<Choice> {
        let all = lines().unwrap_or_default().into_iter().rev();
        all.filter_map(|line| {
            let entry = entry(&line)?;
            let words: Vec<&str> = entry.text.split_whitespace().collect();
            let mut title: String = words.join(" ").chars().take(2000).collect();
            if title.is_empty() {
                let names = entry.attachments.iter().filter_map(|f| f.file_name());
                let names: Vec<_> = names.map(|n| n.to_string_lossy()).collect();
                title = names.join(", ");
            }
            Some(Choice {
                icon: GIcon::Archive,
                title,
                detail: String::new(),
                group: "",
                act: Act::Unstash(line),
            })
        })
        .collect()
    }
}
