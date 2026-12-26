use std::fs::{File, OpenOptions, TryLockError, create_dir_all};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, v_flex};
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Act, Gray};
use crate::prefs::{gray_home, read_object, write_object};
use crate::settings::{row, section};
use crate::theme::Ink;

struct Basic {
    key: &'static str,
    title: &'static str,
    usual: bool,
}

const fn basic(key: &'static str, title: &'static str, usual: bool) -> Basic {
    Basic { key, title, usual }
}

const ENGINE: [Basic; 5] = [
    basic(
        "commit_attribution",
        "Add a Co-Authored-By line to commits",
        false,
    ),
    basic("auto_update", "Auto-update after a restart", true),
    basic("memory_auto", "Automatic memory after a restart", true),
    basic(
        "background_compaction",
        "Background compaction after a restart",
        true,
    ),
    basic("intro", "Play the intro", true),
];

const TERMINAL: [Basic; 2] = [
    basic("terminal_title", "Show status in the terminal title", true),
    basic(
        "terminal_progress",
        "Progress bar in the terminal tab",
        true,
    ),
];

fn config() -> PathBuf {
    gray_home().join("config.json")
}

fn lock(path: &Path) -> Result<Option<File>, String> {
    let failed = |e: std::io::Error| format!("config.json could not be saved: {e}");
    if let Some(dir) = path.parent() {
        create_dir_all(dir).map_err(failed)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(failed)?;
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => {
                return Err("Gray is saving its settings. Try again.".into());
            }
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
}

pub fn on(key: &str, usual: bool) -> bool {
    let saved = read_object(&config()).ok();
    let set = saved.and_then(|s| s.get(key)?.as_bool());
    set.unwrap_or(usual)
}

pub fn saved(key: &str) -> Option<Value> {
    read_object(&config()).ok()?.remove(key)
}

pub fn save(key: &str, on: bool) -> Result<(), String> {
    put(key, Some(Value::Bool(on)))
}

pub fn put(key: &str, value: Option<Value>) -> Result<(), String> {
    let path = config();
    let _held = lock(&path)?;
    let mut saved = read_object(&path)?;
    match value {
        Some(value) => saved.insert(key.to_string(), value),
        None => saved.remove(key),
    };
    write_object(&path, &saved)
}

impl Gray {
    pub fn basics(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let saved = match read_object(&config()) {
            Ok(saved) => saved,
            Err(e) => {
                return v_flex()
                    .child(section("Gray", ink))
                    .child(div().text_color(ink.del).child(e));
            }
        };
        let rows = |all: &'static [Basic]| -> Vec<Div> {
            all.iter()
                .map(|c| {
                    let on = saved.get(c.key).and_then(Value::as_bool).unwrap_or(c.usual);
                    let switch = Switch::new(c.key)
                        .checked(on)
                        .accessibility_label(c.title)
                        .on_change(cx.listener(move |this, on: &bool, window, cx| {
                            this.act(Act::Basic(c.key, *on), window, cx)
                        }));
                    row(c.title, switch, ink)
                })
                .collect()
        };
        let busy = self.busy.contains("update");
        let update = Button::new("update-gray")
            .ghost()
            .small()
            .label(if busy { "Updating" } else { "Update" })
            .disabled(busy)
            .on_click(cx.listener(|this, _, window, cx| this.act(Act::Run("update"), window, cx)));
        let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
        v_flex()
            .child(section("Gray", ink))
            .child(row(version, update, ink))
            .children(rows(&ENGINE))
            .child(section("Terminal", ink))
            .children(rows(&TERMINAL))
            .child(self.machine_rows(ink, cx))
    }
}
