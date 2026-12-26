use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use gpui_kit::*;

use crate::app::{Act, Gray, complain};
use crate::remote;
use crate::view::choice;

const IN_TERMINAL: [&str; 10] = [
    "vi", "vim", "nvim", "nano", "hx", "helix", "micro", "kak", "ed", "pico",
];
const KNOWN: [&str; 7] = [
    "zed", "zeditor", "cursor", "code", "codium", "windsurf", "subl",
];
const PLAIN: [&str; 3] = ["gnome-text-editor", "kate", "gedit"];

const TITLES: [(&str, &str); 10] = [
    ("zed", "Zed"),
    ("zeditor", "Zed"),
    ("cursor", "Cursor"),
    ("code", "VS Code"),
    ("codium", "VSCodium"),
    ("windsurf", "Windsurf"),
    ("subl", "Sublime Text"),
    ("gnome-text-editor", "Text Editor"),
    ("kate", "Kate"),
    ("gedit", "gedit"),
];

pub fn installed() -> Vec<(&'static str, &'static str)> {
    let mut out = vec![("Automatic", "auto")];
    for (program, title) in TITLES {
        if found(program) && !out.iter().any(|(t, _)| *t == title) {
            out.push((title, program));
        }
    }
    out
}

fn chosen(program: &str, target: &Path) -> bool {
    let listed = TITLES.iter().any(|(p, _)| *p == program);
    let opens = !target.is_dir() || KNOWN.contains(&program);
    listed && opens && found(program) && start(program, &[], target)
}

fn found(program: &str) -> bool {
    let dirs = env::var_os("PATH").unwrap_or_default();
    Path::new(program).is_file() || env::split_paths(&dirs).any(|d| d.join(program).is_file())
}

fn start(program: &str, args: &[&str], target: &Path) -> bool {
    let child = Command::new(program)
        .args(args)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return false;
    };
    std::thread::spawn(move || child.wait());
    true
}

fn asked(target: &Path) -> bool {
    ["VISUAL", "EDITOR"].iter().any(|name| {
        let line = env::var(name).unwrap_or_default();
        let mut words = line.split_whitespace();
        let Some(program) = words.next() else {
            return false;
        };
        let short = Path::new(program).file_name().and_then(|n| n.to_str());
        if short.is_none_or(|n| IN_TERMINAL.contains(&n)) || !found(program) {
            return false;
        }
        let args: Vec<&str> = words.filter(|w| !["-w", "--wait"].contains(w)).collect();
        start(program, &args, target)
    })
}

fn entry_of(id: &str) -> Option<PathBuf> {
    let home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|h| h.join(".local/share")));
    let shared = env::var("XDG_DATA_DIRS").unwrap_or_default();
    let shared = match shared.is_empty() {
        true => "/usr/local/share:/usr/share".to_string(),
        false => shared,
    };
    home.into_iter()
        .chain(env::split_paths(&shared))
        .map(|d| d.join("applications").join(id))
        .find(|p| p.is_file())
}

fn preferred(target: &Path) -> bool {
    if cfg!(target_os = "macos") {
        return !target.is_dir() && start("open", &["-t"], target);
    }
    let asked = Command::new("xdg-mime")
        .args(["query", "default", "text/plain"])
        .output();
    let Ok(said) = asked else {
        return false;
    };
    let Some(entry) = entry_of(String::from_utf8_lossy(&said.stdout).trim()) else {
        return false;
    };
    let body = fs::read_to_string(&entry).unwrap_or_default();
    if body.lines().any(|l| l.trim() == "Terminal=true") {
        return false;
    }
    let folders = body
        .lines()
        .any(|l| l.starts_with("MimeType=") && l.contains("inode/directory"));
    if target.is_dir() && !folders {
        return false;
    }
    let Some(entry) = entry.to_str() else {
        return false;
    };
    found("gio") && start("gio", &["launch", entry], target)
}

fn known(target: &Path) -> bool {
    let plain: &[&str] = if target.is_dir() { &[] } else { &PLAIN };
    let mut names = KNOWN.iter().chain(plain);
    if names.any(|n| found(n) && start(n, &[], target)) {
        return true;
    }
    cfg!(target_os = "macos")
        && ["Zed", "Cursor", "Visual Studio Code"].iter().any(|app| {
            Command::new("open")
                .args(["-a", app])
                .arg(target)
                .status()
                .is_ok_and(|s| s.success())
        })
}

pub fn menu<E: ParentElement + InteractiveElement + IntoElement + Styled + 'static>(
    on: E,
    folder: PathBuf,
    cx: &mut Context<Gray>,
) -> AnyElement {
    use gpui_kit::component::menu::ContextMenuExt;
    if remote::far(&folder) {
        return on.into_any_element();
    }
    let me = cx.weak_entity();
    on.context_menu(move |menu, _, _| {
        menu.item(choice(&me, "Open in editor", Act::Edit(folder.clone())))
    })
    .into_any_element()
}

impl Gray {
    pub fn edit(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if remote::far(path) {
            return complain(remote::NOT_YET.into(), window, cx);
        }
        if !path.exists() {
            return complain(format!("{} no longer exists.", path.display()), window, cx);
        }
        let wanted = chosen(self.prefs.editor(), path);
        if !(wanted || asked(path) || preferred(path) || known(path)) {
            if !cfg!(target_os = "macos") && !found("xdg-open") {
                return complain("No app was found to open this.".into(), window, cx);
            }
            cx.open_with_system(path);
        }
    }
}
