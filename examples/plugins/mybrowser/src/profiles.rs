use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::Said;

const BROWSERS: [(&str, &[&str], &str); 5] = [
    (
        "Brave",
        &["brave-browser", "brave-browser-stable", "brave"],
        "Brave Browser",
    ),
    (
        "Chrome",
        &["google-chrome-stable", "google-chrome"],
        "Google Chrome",
    ),
    ("Chromium", &["chromium", "chromium-browser"], "Chromium"),
    (
        "Edge",
        &["microsoft-edge-stable", "microsoft-edge"],
        "Microsoft Edge",
    ),
    ("Vivaldi", &["vivaldi-stable", "vivaldi"], "Vivaldi"),
];

pub struct Profile {
    pub id: String,
    pub name: String,
    pub browser: String,
    pub program: PathBuf,
    pub sites: Vec<String>,
    pub bots: bool,
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn home() -> PathBuf {
    let home = var("GRAY_HOME").unwrap_or_else(|| var("HOME").unwrap_or_default().join(".gray"));
    std::path::absolute(&home).unwrap_or(home)
}

fn root() -> PathBuf {
    home().join("mybrowser")
}

fn private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

pub fn put(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.{}", std::process::id()));
    let _ = std::fs::remove_file(&new);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(text.as_bytes())?;
    std::fs::rename(new, path)
}

fn snap(program: &Path) -> bool {
    std::fs::canonicalize(program)
        .is_ok_and(|real| real.starts_with("/snap") || real.ends_with("bin/snap"))
}

fn installed() -> Vec<(&'static str, PathBuf)> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let apps = [
        PathBuf::from("/Applications"),
        var("HOME").unwrap_or_default().join("Applications"),
    ];
    BROWSERS
        .iter()
        .filter_map(|&(name, commands, app)| {
            let found = if cfg!(target_os = "macos") {
                apps.iter()
                    .map(|dir| dir.join(format!("{app}.app/Contents/MacOS/{app}")))
                    .find(|program| program.is_file())
            } else {
                commands
                    .iter()
                    .flat_map(|command| {
                        std::env::split_paths(&path)
                            .map(|dir| dir.join(command))
                            .collect::<Vec<_>>()
                    })
                    .find(|program| program.is_file() && !snap(program))
            };
            Some((name, found?))
        })
        .collect()
}

impl Profile {
    fn read(folder: &Path) -> Option<Self> {
        let kept: Value =
            serde_json::from_slice(&std::fs::read(folder.join("profile.json")).ok()?).ok()?;
        let text = |key: &str| kept[key].as_str().unwrap_or_default().to_string();
        let sites = kept["sites"].as_array().into_iter().flatten();
        Some(Self {
            id: folder.file_name()?.to_string_lossy().into_owned(),
            name: text("name"),
            browser: text("browser"),
            program: text("program").into(),
            sites: sites.filter_map(Value::as_str).map(String::from).collect(),
            bots: kept["bots"] == true,
        })
    }

    pub fn get(id: &str) -> Said<Self> {
        all()
            .into_iter()
            .find(|profile| profile.id == id)
            .ok_or_else(|| format!("There is no profile {id}."))
    }

    pub fn folder(&self) -> PathBuf {
        root().join("profiles").join(&self.id)
    }

    pub fn data(&self) -> PathBuf {
        self.folder().join("data")
    }

    pub fn door(&self) -> PathBuf {
        self.folder().join("door.json")
    }

    pub fn save(&self) -> Said<()> {
        let kept = json!({"name": self.name, "browser": self.browser, "program": self.program,
            "sites": self.sites, "bots": self.bots});
        put(&self.folder().join("profile.json"), &kept.to_string()).map_err(|e| e.to_string())
    }

    fn running(&self) -> bool {
        let Ok(owner) = std::fs::read_link(self.data().join("SingletonLock")) else {
            return false;
        };
        let owner = owner.to_string_lossy().into_owned();
        let Some((_, pid)) = owner.rsplit_once('-') else {
            return true;
        };
        let alive = Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status();
        alive.is_ok_and(|status| status.success())
    }

    pub fn claim(&self) -> Option<File> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.folder().join("lock"))
            .ok()?;
        lock.try_lock().is_ok().then_some(lock)
    }

    pub fn called(&self) -> String {
        format!("{} in {}", self.name, self.browser)
    }
}

pub fn all() -> Vec<Profile> {
    let mut all: Vec<Profile> = std::fs::read_dir(root().join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Profile::read(&entry.path()))
        .collect();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    all
}

pub fn add(browser: &str, name: &str) -> Said<Profile> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(40).collect();
    let (browser, program) = if Path::new(browser).is_absolute() {
        let program = PathBuf::from(browser);
        let called = program.file_name().unwrap_or_default().to_string_lossy();
        (called.into_owned(), program)
    } else {
        installed()
            .into_iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(browser))
            .map(|(known, program)| (known.to_string(), program))
            .ok_or_else(|| format!("{browser} is not installed here."))?
    };
    let plain: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let plain = plain.trim_matches('-');
    if plain.is_empty() {
        return Err("Give the profile a name with letters or numbers.".into());
    }
    let taken = all();
    if taken
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(&name) || p.id == plain)
    {
        return Err(format!("There is a profile called {name} already."));
    }
    let profile = Profile {
        id: plain.into(),
        name,
        browser,
        program,
        sites: Vec::new(),
        bots: false,
    };
    private(&root())
        .and_then(|()| private(&profile.folder()))
        .map_err(|e| e.to_string())?;
    profile.save()?;
    Ok(profile)
}

pub fn pick(name: Option<&str>) -> Said<Profile> {
    let mut all = all();
    let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
        if !all.is_empty() {
            return Ok(all.swap_remove(0));
        }
        let Some((browser, _)) = installed().into_iter().next() else {
            return Err(
                "No Brave, Chrome, Chromium, Edge or Vivaldi was found. One installed as a Snap or \
                 Flatpak doesn't work. Another can be added with `gray mybrowser add /path/to/it Gray`."
                    .into(),
            );
        };
        return add(browser, "Gray");
    };
    let names: Vec<String> = all.iter().map(Profile::called).collect();
    all.into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()) || p.id == name.trim())
        .ok_or_else(|| {
            format!("There is no profile {name}. The user has: {}. They make one in Gray under Plugins, Your browser.",
                if names.is_empty() { "none".into() } else { names.join(", ") })
        })
}

pub fn open(id: &str) -> Said<()> {
    let profile = Profile::get(id)?;
    let mut folder = std::ffi::OsString::from("--user-data-dir=");
    folder.push(profile.data());
    let mut command = Command::new(&profile.program);
    command
        .arg(folder)
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--new-window",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
        .spawn()
        .map_err(|e| format!("{} could not start: {e}", profile.browser))?;
    Ok(())
}

pub fn bots(id: &str, on: bool) -> Said<()> {
    let mut profile = Profile::get(id)?;
    profile.bots = on;
    profile.save()
}

pub fn forget(id: &str, site: &str) -> Said<()> {
    let mut profile = Profile::get(id)?;
    profile.sites.retain(|kept| kept != site);
    profile.save()
}

pub fn delete(id: &str) -> Said<()> {
    let profile = Profile::get(id)?;
    let busy = || format!("Close the window of {} first.", profile.called());
    let _lock = profile.claim().ok_or_else(busy)?;
    if profile.running() {
        return Err(busy());
    }
    std::fs::remove_dir_all(profile.folder()).map_err(|e| e.to_string())
}

pub fn page() -> Value {
    let all = all();
    let mut sections: Vec<Value> = all
        .iter()
        .map(|profile| {
            let id = &profile.id;
            let mut rows = vec![
                json!({"id": "open", "title": profile.browser,
                    "actions": [{"label": "Open", "argv": ["open", id], "primary": profile.sites.is_empty()},
                        {"label": "Delete", "argv": ["delete", id], "confirm": "Delete it and its sign-ins"}]}),
                json!({"id": "bots", "title": "Bots may use it", "on": profile.bots,
                    "toggle": ["bots", id, if profile.bots { "off" } else { "on" }]}),
            ];
            rows.extend(profile.sites.iter().map(|site| {
                json!({"id": site, "title": shown(site), "detail": "Always allowed",
                    "actions": [{"label": "Remove", "argv": ["forget", id, site]}]})
            }));
            json!({"title": profile.name, "rows": rows})
        })
        .collect();
    let installed = installed();
    if installed.is_empty() && all.is_empty() {
        sections.push(json!({"title": "Profiles", "empty": "No Brave, Chrome, Chromium, Edge or Vivaldi found.", "rows": []}));
    }
    let first = if all.is_empty() { "Gray" } else { "" };
    let new: Vec<Value> = installed
        .iter()
        .map(|(name, _)| json!({"label": format!("New in {name}"), "argv": ["add", name], "edit": first}))
        .collect();
    json!({"version": 1, "about": "Open a profile and sign in once. It stays signed in, apart from your own browser.",
        "actions": new, "sections": sections})
}

pub fn site(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host = host.strip_suffix('.').unwrap_or(host);
    let plain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_');
    let six = host.starts_with('[')
        && host.ends_with(']')
        && host[1..host.len() - 1]
            .bytes()
            .all(|c| c.is_ascii_hexdigit() || c == b':');
    ((!host.is_empty() && host.bytes().all(plain)) || six).then(|| format!("{scheme}://{host}"))
}

pub fn shown(site: &str) -> &str {
    site.strip_prefix("https://").unwrap_or(site)
}
