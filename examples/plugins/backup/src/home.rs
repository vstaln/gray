use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SAVED: [&str; 32] = [
    "AGENTS.md",
    "autocommit",
    "config.json",
    "cron/jobs.json",
    "goals",
    "gui/icons",
    "gui/looks",
    "gui/settings.json",
    "gui/wallpapers",
    "kanban",
    "keybindings.json",
    "life",
    "loop",
    "main-chat.json",
    "memory",
    "pi/extensions",
    "places.json",
    "plan",
    "plugin-settings",
    "plugins/lock.json",
    "plugins/parts.json",
    "projects.json",
    "prompt",
    "prompts",
    "sessions",
    "sessions-archive",
    "skills",
    "spend.jsonl",
    "themes",
    "todos",
    "wallpapers",
    "watch",
];
const KEYS: [&str; 9] = [
    "auth.json",
    "bots",
    "custom_endpoints.json",
    "gateway",
    "mail",
    "mcp",
    "mcp.json",
    "registry-token.json",
    "secrets",
];

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub folder: Option<PathBuf>,
    pub last: u64,
    pub since: u64,
    pub job: Option<String>,
    pub trouble: Option<Trouble>,
}

#[derive(Serialize, Deserialize)]
pub struct Trouble {
    pub said: String,
    pub told: bool,
}

pub fn text_of(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub fn home() -> PathBuf {
    let home = std::env::var_os("GRAY_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".gray")))
        .unwrap_or_else(|| ".gray".into());
    std::path::absolute(&home).unwrap_or(home)
}

pub fn mine() -> PathBuf {
    home().join("backup")
}

pub fn read(file: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

pub fn put(file: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    let folder = file.parent().unwrap_or(Path::new("."));
    let write = || {
        let mut make = fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(folder)?;
        let mut new = tempfile::NamedTempFile::new_in(folder)?;
        new.write_all(data)?;
        new.as_file().sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            new.as_file()
                .set_permissions(fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        new.persist(file)?;
        Ok::<_, std::io::Error>(())
    };
    write().map_err(|e| format!("{} can't be written: {e}", file.display()))
}

pub fn settings() -> Settings {
    let text = fs::read(mine().join("settings.json")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

pub fn keep(change: impl FnOnce(&mut Settings)) -> Result<(), String> {
    let mut settings = settings();
    change(&mut settings);
    let text = serde_json::to_vec_pretty(&settings).map_err(text_of)?;
    put(&mine().join("settings.json"), &text, 0o600)
}

pub fn folder() -> PathBuf {
    let usual = || {
        std::env::home_dir()
            .unwrap_or_default()
            .join("gray-backups")
    };
    settings().folder.unwrap_or_else(usual)
}

fn passing(name: &str) -> bool {
    [".open", ".lock", ".pid", ".sock", ".tmp"]
        .iter()
        .any(|end| name.ends_with(end))
        || name.starts_with('.') && !name.starts_with(".gray")
        || name == "worker-scratch"
}

pub fn files() -> Vec<(String, PathBuf)> {
    let (home, mut out) = (home(), Vec::new());
    for top in SAVED {
        let mut todo = vec![(top.to_string(), home.join(top))];
        while let Some((path, file)) = todo.pop() {
            if file.is_file() {
                out.push((path, file));
                continue;
            }
            let link = file.is_symlink() && path != top;
            for entry in fs::read_dir(&file)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|_| !link)
            {
                match entry.file_name().to_str() {
                    Some(name) if !passing(name) => {
                        todo.push((format!("{path}/{name}"), entry.path()));
                    }
                    _ => {}
                }
            }
        }
    }
    out.sort();
    out
}

pub fn left_out() -> (Vec<String>, Vec<String>) {
    let known = |name: &str| {
        SAVED.iter().any(|top| top.split('/').next() == Some(name))
            || ["backup", "cache", "logs", "plugins"].contains(&name)
    };
    let mut names: Vec<String> = fs::read_dir(home())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !known(name) && !passing(name))
        .collect();
    names.sort();
    names
        .into_iter()
        .partition(|name| KEYS.contains(&name.as_str()))
}
