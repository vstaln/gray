use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mail: Option<Account>,
    pub calendars: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    pub address: String,
    pub host: String,
    pub password: String,
}

pub fn folder() -> PathBuf {
    std::env::var_os("GRAY_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".gray")))
        .unwrap_or_else(|| ".gray".into())
        .join("mail")
}

pub fn settings() -> Settings {
    let text = fs::read(folder().join("settings.json")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

pub fn put(name: &str, text: &str) -> Result<(), String> {
    let folder = folder();
    let write = || {
        fs::create_dir_all(&folder)?;
        let new = folder.join(format!("{name}.{}.new", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
            options.mode(0o600);
        }
        options.open(&new)?.write_all(text.as_bytes())?;
        fs::rename(&new, folder.join(name))
    };
    write().map_err(|e| format!("{} can't be written: {e}", folder.display()))
}

pub fn fresh(name: &str, age: Duration) -> Option<String> {
    let file = folder().join(name);
    let written = fs::metadata(&file).ok()?.modified().ok()?;
    let old = SystemTime::now().duration_since(written).ok()?;
    (old < age).then(|| fs::read_to_string(&file).ok())?
}

pub fn forget() -> Result<String, String> {
    match fs::remove_dir_all(folder()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(
            "The password, the addresses and everything kept from them are deleted from this \
                 computer."
                .into(),
        ),
    }
}
