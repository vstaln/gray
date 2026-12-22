use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{Keystroke, SharedString};
use serde_json::{Map, Value};

use crate::icons::GIcon;
use crate::theme::Mode;

pub const TEXT_FONT: &str = "Gray Sans";
pub const SERIF_FONT: &str = "Gray Serif";
pub const CODE_FONT: &str = "CommitMono";
pub const TEXT_SIZE: f32 = 16.;
pub const CODE_SIZE: f32 = 12.5;
pub const PROMPT_SIZE: f32 = 17.;
pub const WIDTHS: [(&str, f32); 4] = [
    ("Narrow", 620.),
    ("Medium", 704.),
    ("Wide", 980.),
    ("Full", 100_000.),
];

pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static str,
    pub icon: GIcon,
}

const fn command(
    id: &'static str,
    title: &'static str,
    keys: &'static str,
    icon: GIcon,
) -> Command {
    Command {
        id,
        title,
        keys,
        icon,
    }
}

pub const COMMANDS: [Command; 14] = [
    command("search", "Search", "secondary-k", GIcon::Search),
    command("new", "New session", "secondary-n", GIcon::Plus),
    command("folder", "Open folder", "secondary-o", GIcon::Folder),
    command("model", "Change model", "secondary-shift-m", GIcon::Bot),
    command("effort", "Change effort", "", GIcon::Star),
    command("theme", "Change theme", "", GIcon::Theme),
    command("changes", "Toggle changes", "secondary-d", GIcon::Columns),
    command("sidebar", "Toggle sidebar", "secondary-b", GIcon::PanelLeft),
    command("steps", "Toggle steps", "secondary-e", GIcon::Steps),
    command("settings", "Settings", "secondary-,", GIcon::Settings),
    command("next", "Next session", "alt-down", GIcon::ArrowDown),
    command("previous", "Previous session", "alt-up", GIcon::ArrowUp),
    command("stop", "Stop", "secondary-.", GIcon::Square),
    command("quit", "Quit", "secondary-q", GIcon::Close),
];

pub struct Shortcut {
    pub id: String,
    pub title: String,
    pub keys: Option<String>,
    pub changed: bool,
}

pub fn gray_home() -> PathBuf {
    std::env::var_os("GRAY_HOME").map_or_else(
        || {
            std::env::var_os("HOME")
                .map_or_else(|| PathBuf::from("."), PathBuf::from)
                .join(".gray")
        },
        PathBuf::from,
    )
}

fn path() -> PathBuf {
    crate::data_dir().join("settings.json")
}

pub fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("{name} could not be read: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{name} could not be read: {e}")),
    }
}

pub fn write_object(path: &Path, object: &Map<String, Value>) -> Result<(), String> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let part = path.with_extension("part");
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let _ = fs::remove_file(&part);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part)?;
        file.write_all(serde_json::to_string_pretty(object)?.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&part, &path)
    };
    write().map_err(|e| format!("{} could not be saved: {e}", path.display()))
}

pub fn strokes(keys: &str) -> Option<Vec<Keystroke>> {
    let strokes: Option<Vec<_>> = keys
        .split_whitespace()
        .map(|k| Keystroke::parse(k).ok())
        .collect();
    strokes.filter(|s| !s.is_empty())
}

pub fn label(keys: &str) -> String {
    let strokes = strokes(keys).unwrap_or_default();
    strokes
        .iter()
        .map(Kbd::format)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Default)]
pub struct Prefs(pub Map<String, Value>);

impl Prefs {
    pub fn load() -> Result<Self, String> {
        read_object(&path()).map(Self)
    }

    pub fn set(&mut self, at: &[&str], value: Option<Value>) -> Result<(), String> {
        let mut saved = Self::load()?;
        saved.put(at, value);
        write_object(&path(), &saved.0)?;
        *self = saved;
        Ok(())
    }

    pub fn put(&mut self, at: &[&str], value: Option<Value>) {
        let saved = &mut self.0;
        match at {
            [group, key] => {
                let mut inner = saved
                    .get(*group)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                put(&mut inner, key, value);
                let inner = (!inner.is_empty()).then_some(Value::Object(inner));
                put(saved, group, inner);
            }
            [key] => put(saved, key, value),
            _ => {}
        }
    }

    pub fn colors(&self, dark: bool, theme: &str) -> Map<String, Value> {
        let group = self.0.get(colors_key(dark)).and_then(Value::as_object);
        let colors = group.and_then(|g| g.get(theme)).and_then(Value::as_object);
        colors.cloned().unwrap_or_default()
    }

    fn text(&self, key: &str, default: &str) -> String {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(default)
            .to_string()
    }

    pub fn mode(&self) -> Mode {
        let name = self.text("mode", "");
        Mode::ALL
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(&name))
            .unwrap_or(Mode::System)
    }

    pub fn theme(&self, dark: bool) -> String {
        self.text(theme_key(dark), "Gray")
    }

    pub fn size(&self, key: &str, default: f32) -> f32 {
        let size = self.0.get(key).and_then(Value::as_f64);
        size.map_or(default, |s| (s as f32).clamp(10., 22.))
    }

    pub fn text_font(&self) -> SharedString {
        self.text("text_font", TEXT_FONT).into()
    }

    pub fn prompt_font(&self) -> SharedString {
        self.text("prompt_font", SERIF_FONT).into()
    }

    pub fn code_font(&self) -> SharedString {
        self.text("code_font", CODE_FONT).into()
    }

    pub fn width(&self) -> (&'static str, f32) {
        let name = self.text("width", "");
        WIDTHS
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            .unwrap_or(WIDTHS[1])
    }

    pub fn open_steps(&self) -> bool {
        self.0.get("open_steps") == Some(&Value::Bool(true))
    }

    pub fn shortcuts(&self) -> Vec<Shortcut> {
        let empty = Map::new();
        let own = self
            .0
            .get("keys")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let parsed = |v: &Value| {
            v.as_str()
                .filter(|k| strokes(k).is_some())
                .map(str::to_string)
        };
        let mut out: Vec<Shortcut> = COMMANDS
            .iter()
            .map(|c| Shortcut {
                id: c.id.into(),
                title: c.title.into(),
                keys: match own.get(c.id) {
                    Some(v) => parsed(v),
                    None => Some(c.keys.to_string()).filter(|k| !k.is_empty()),
                },
                changed: own.contains_key(c.id),
            })
            .collect();
        out.extend(
            own.iter()
                .filter(|(id, _)| id.starts_with('/'))
                .map(|(id, keys)| Shortcut {
                    id: id.clone(),
                    title: id.clone(),
                    keys: parsed(keys),
                    changed: true,
                }),
        );
        out
    }
}

pub fn theme_key(dark: bool) -> &'static str {
    if dark { "dark_theme" } else { "light_theme" }
}

pub fn colors_key(dark: bool) -> &'static str {
    if dark { "dark_colors" } else { "light_colors" }
}

fn put(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(value) => map.insert(key.to_string(), value),
        None => map.remove(key),
    };
}

pub fn stamps() -> Vec<(PathBuf, Option<SystemTime>)> {
    let home = gray_home();
    let mut files = vec![path(), home.join("plugins").join("lock.json")];
    for dir in ["themes", "plugin-settings"] {
        let inside = fs::read_dir(home.join(dir)).into_iter().flatten().flatten();
        files.extend(inside.map(|e| e.path()));
    }
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let at = fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, at)
        })
        .collect()
}
