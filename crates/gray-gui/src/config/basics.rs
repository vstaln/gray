use std::fs::{File, OpenOptions, TryLockError, create_dir_all};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, Tab};
use crate::code::editor;
use crate::config::prefs::{self, gray_home, read_object, write_object};
use crate::config::settings::{row, section};
use crate::extend::plugins::{self, Owner};
use crate::look::theme::Ink;

struct Basic {
    key: &'static str,
    title: &'static str,
    usual: bool,
}

const fn basic(key: &'static str, title: &'static str, usual: bool) -> Basic {
    Basic { key, title, usual }
}

const ENGINE: [Basic; if cfg!(unix) { 6 } else { 5 }] = [
    basic(
        "commit_attribution",
        "Add a Co-Authored-By line to commits",
        false,
    ),
    basic(
        "auto_update",
        "Update Gray automatically (restart to apply)",
        true,
    ),
    basic(
        "background_compaction",
        "Compact long chats in the background (restart to apply)",
        true,
    ),
    basic("cache_warming", "Keep the cache warm in idle chats", true),
    basic("intro", "Play the intro", true),
    #[cfg(unix)]
    basic(
        crate::system::engine::LASTING,
        "Keep chats running while the window restarts (new chats only)",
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

pub fn put_in(key: &str, name: &str, value: Option<Value>) -> Result<(), String> {
    let path = config();
    let _held = lock(&path)?;
    let mut saved = read_object(&path)?;
    let mut kept = match saved.remove(key) {
        Some(Value::Object(kept)) => kept,
        _ => Default::default(),
    };
    match value {
        Some(value) => kept.insert(name.to_string(), value),
        None => kept.remove(name),
    };
    if !kept.is_empty() {
        saved.insert(key.to_string(), Value::Object(kept));
    }
    write_object(&path, &saved)
}

impl Gray {
    pub fn update_button(&self, cx: &mut Context<Self>) -> Button {
        let busy = self.plugin_page.busy.contains("update");
        Button::new("update-gray")
            .small()
            .label(if busy { "Updating" } else { "Update" })
            .disabled(busy)
            .on_click(cx.listener(|this, _, window, cx| this.act(Act::Run("update"), window, cx)))
    }

    pub fn basics(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let saved = match read_object(&config()) {
            Ok(saved) => saved,
            Err(e) => {
                return v_flex()
                    .child(section("Gray", ink))
                    .child(div().text_color(ink.del).child(e));
            }
        };
        let update = self.update_button(cx).ghost();
        let update = match self.plugin_page.busy.contains("update") {
            true => update,
            false => update.label("Check for updates"),
        };
        let rows = |all: &'static [Basic]| -> Vec<Div> {
            all.iter()
                .filter(|c| c.key != "intro" || plugins::owned(Owner::Intro))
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
        let engine = rows(&ENGINE);
        let after = self.prefs.notify_after();
        let waits = [
            ("Any time", 0),
            ("Over 1 minute", 60),
            ("Over 5 minutes", 300),
        ]
        .map(|(name, secs)| {
            let act = Act::Set(vec!["notify_after"], Some(json!(secs)));
            (name.to_string(), secs == after, act)
        })
        .to_vec();
        let sends = [("enter", "enter"), ("secondary-enter", "ctrl-enter")]
            .map(|(keys, value)| {
                let on = self.prefs.enter_breaks() == (value == "ctrl-enter");
                let act = Act::Set(vec!["send"], Some(json!(value)));
                (prefs::label(keys), on, act)
            })
            .to_vec();
        let told = self.prefs.notify() || self.prefs.flag(&["sound"], false);
        let notify_on = plugins::owned(Owner::Notify);
        let browser_on = plugins::owned(Owner::Browser);
        let editors = editor::installed();
        let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
        let plugins = Button::new("open-plugins")
            .ghost()
            .small()
            .label("Open")
            .on_click(
                cx.listener(|this, _, window, cx| this.act(Act::Tab(Tab::Plugins), window, cx)),
            );
        v_flex()
            .child(section("Gray", ink))
            .child(row(version, update, ink))
            .child(row("Plugins", plugins, ink))
            .children(engine)
            .child(section("While you work", ink))
            .when(notify_on, |s| {
                s.child(row(
                    "Notifications",
                    self.switch("Notifications", vec!["notify"], self.prefs.notify(), cx),
                    ink,
                ))
                .child(row(
                    "Play a sound for replies and questions",
                    self.switch(
                        "Play a sound for replies and questions",
                        vec!["sound"],
                        self.prefs.flag(&["sound"], false),
                        cx,
                    ),
                    ink,
                ))
                .children(told.then(|| {
                    row(
                        "Alert me after replies that take",
                        self.segments("notify_after".into(), waits, ink, cx),
                        ink,
                    )
                }))
            })
            .child(row(
                "Send messages with",
                self.segments("send".into(), sends, ink, cx),
                ink,
            ))
            .child(row(
                "Start new chats in a worktree",
                self.switch(
                    "Start new chats in a worktree",
                    vec!["isolate"],
                    self.prefs.flag(&["isolate"], false),
                    cx,
                ),
                ink,
            ))
            .children((editors.len() > 1).then(|| {
                row(
                    "Open files in",
                    self.options(vec!["editor"], self.prefs.editor(), &editors, ink, cx),
                    ink,
                )
            }))
            .when(browser_on, |s| {
                s.child(row(
                    "Open links in",
                    self.options(
                        vec!["links"],
                        if self.prefs.links_here() {
                            "gray"
                        } else {
                            "browser"
                        },
                        &[("Gray", "gray"), ("Your browser", "browser")],
                        ink,
                        cx,
                    ),
                    ink,
                ))
                .child(row(
                    "Search the web with",
                    self.options(
                        vec!["search"],
                        self.prefs.search(),
                        &[
                            ("DuckDuckGo", "duckduckgo"),
                            ("Google", "google"),
                            ("Bing", "bing"),
                        ],
                        ink,
                        cx,
                    ),
                    ink,
                ))
            })
            .child(row(
                "Warn before sending a large chat again",
                self.switch(
                    "Warn before sending a large chat again",
                    vec!["warn_cold"],
                    self.prefs.flag(&["warn_cold"], true),
                    cx,
                ),
                ink,
            ))
            .children((!cfg!(windows)).then(|| {
                row(
                    "Keep the machine awake while a reply runs",
                    self.switch(
                        "Keep the machine awake while a reply runs",
                        vec!["keep_awake"],
                        self.prefs.flag(&["keep_awake"], true),
                        cx,
                    ),
                    ink,
                )
            }))
            .when(self.prefs.shows("machines"), |s| {
                s.child(self.machine_rows(ink, cx))
            })
    }
}
