use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Value, json};

use crate::remote::lock;
use crate::{git, prefs};

pub const PAGE: &str = "projects";
const RULES: &str = "AGENTS.md";

const PLENTY: usize = 40;

#[derive(Clone)]
pub struct Repo {
    pub top: PathBuf,
    pub name: String,
    pub changed: usize,
}

fn file() -> PathBuf {
    prefs::gray_home().join("projects.json")
}

type Listed = BTreeMap<PathBuf, (Option<SystemTime>, Vec<PathBuf>)>;

static LISTED: Mutex<Listed> = Mutex::new(BTreeMap::new());

pub fn extras(project: &Path) -> Vec<PathBuf> {
    let at = std::fs::metadata(file()).and_then(|m| m.modified()).ok();
    if let Some((stamp, found)) = lock(&LISTED).get(project)
        && *stamp == at
    {
        return found.clone();
    }
    let saved = prefs::read_object(&file()).unwrap_or_default();
    let listed = project.to_str().and_then(|p| saved.get(p)?.as_array());
    let folders = listed.into_iter().flatten().filter_map(Value::as_str);
    let found: Vec<PathBuf> = folders.map(PathBuf::from).collect();
    lock(&LISTED).insert(project.to_path_buf(), (at, found.clone()));
    found
}

pub fn set(project: &Path, folder: &Path, add: bool) -> Result<(), String> {
    let mut saved = prefs::read_object(&file())?;
    let (Some(key), Some(value)) = (project.to_str(), folder.to_str()) else {
        return Err("The folder's name cannot be saved.".into());
    };
    let mut folders = match saved.remove(key) {
        None => Vec::new(),
        Some(Value::Array(folders)) => folders,
        Some(_) => return Err("projects.json could not be read.".into()),
    };
    folders.retain(|f| f.as_str() != Some(value));
    if add {
        folders.push(value.into());
    }
    if !folders.is_empty() {
        saved.insert(key.into(), folders.into());
    }
    let written = prefs::write_object(&file(), &saved);
    lock(&LISTED).clear();
    written
}

fn linked(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(".git")).is_ok_and(|said| said.contains("/worktrees/"))
}

fn skipped(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name == "target"
}

pub fn lists(folder: &Path, top: &Path) -> bool {
    let Ok(under) = top.strip_prefix(folder) else {
        return false;
    };
    let parts: Vec<_> = under.iter().map(|p| p.to_string_lossy()).collect();
    (1..=2).contains(&parts.len())
        && git::top(folder).is_none()
        && !parts.iter().any(|p| skipped(p))
        && !(parts.len() == 2 && git::holds(&folder.join(parts[0].as_ref())))
        && !linked(top)
}

fn scan(dir: &Path, deeper: bool, found: &mut Vec<PathBuf>) {
    let mut inside: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !skipped(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    inside.sort();
    for path in inside {
        if found.len() >= PLENTY {
            return;
        }
        if git::holds(&path) {
            if !linked(&path) {
                found.push(path);
            }
        } else if deeper {
            scan(&path, false, found);
        }
    }
}

pub fn repos(cwd: &Path, project: &Path, edited: &[PathBuf], count: bool) -> Vec<Repo> {
    let own = git::top(cwd);
    let mut tops: Vec<PathBuf> = own.iter().cloned().collect();
    let home = std::env::var_os("HOME").is_some_and(|h| Path::new(&h) == cwd);
    if own.is_none() {
        let mut worked: Vec<(usize, PathBuf)> = Vec::new();
        for top in edited.iter().filter_map(|f| git::top(f)) {
            match worked.iter_mut().find(|(_, t)| *t == top) {
                Some((files, _)) => *files += 1,
                None => worked.push((1, top)),
            }
        }
        worked.sort_by_key(|(files, _)| std::cmp::Reverse(*files));
        tops.extend(worked.into_iter().map(|(_, top)| top));
        if !home {
            let mut found = Vec::new();
            scan(cwd, true, &mut found);
            found.retain(|top| !tops.contains(top));
            tops.extend(found);
        }
    }
    for top in extras(project).iter().filter_map(|f| git::top(f)) {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        if !tops.iter().any(|t| real(t) == real(&top)) {
            tops.push(top);
        }
    }
    let short = |top: &Path| match top.strip_prefix(cwd) {
        Ok(under) if !under.as_os_str().is_empty() => under.display().to_string(),
        _ => top
            .file_name()
            .map_or_else(|| top.display(), |n| Path::new(n).display())
            .to_string(),
    };
    let names: Vec<String> = tops.iter().map(|t| short(t)).collect();
    let many = tops.len() > 1;
    tops.into_iter()
        .zip(&names)
        .map(|(top, name)| {
            let shared = names.iter().filter(|n| *n == name).count() > 1;
            let at = if Some(&top) == own.as_ref() {
                cwd
            } else {
                &top
            };
            let changed = (count && many)
                .then(|| git::desk(at).ok())
                .flatten()
                .map_or(0, |d| d.entries.len());
            Repo {
                name: match shared {
                    true => top.display().to_string(),
                    false => name.clone(),
                },
                changed,
                top,
            }
        })
        .collect()
}

pub struct Chat {
    pub id: String,
    pub title: String,
    pub cwd: PathBuf,
}

fn shelf() -> PathBuf {
    prefs::gray_home().join("projects")
}

fn home_of(name: &str) -> Result<PathBuf, String> {
    let bad = name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\n']);
    match bad {
        true => Err("A project's name cannot start with a dot or contain a slash.".into()),
        false => Ok(shelf().join(name)),
    }
}

fn names(dir: &Path) -> Vec<(String, bool)> {
    let inside = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut names: Vec<(String, bool)> = inside
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, e.path().is_dir())
        })
        .filter(|(name, _)| !name.starts_with('.') && name != RULES)
        .collect();
    names.sort_by_key(|(name, _)| name.to_lowercase());
    names
}

fn some(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

fn list(chats: &[Chat]) -> Value {
    let rows: Vec<Value> = names(&shelf())
        .into_iter()
        .filter(|(_, folder)| *folder)
        .map(|(name, _)| {
            let dir = shelf().join(&name);
            let chats = chats.iter().filter(|c| c.cwd == dir).count();
            let files = names(&dir).len();
            json!({
                "title": name,
                "detail": format!("{}, {}", some(chats, "chat"), some(files, "file")),
                "open": ["show", name],
                "actions": [{"label": "New chat", "folder": dir}],
            })
        })
        .collect();
    json!({
        "version": 1,
        "title": "Projects",
        "about": "Chats in a project share its instructions and files.",
        "sections": [{
            "rows": rows,
            "empty": "No projects yet",
        }],
        "actions": [{
            "label": "New project",
            "argv": ["new"],
            "edit": "",
            "hint": "Name the project",
            "save": "Create",
            "primary": true,
        }],
    })
}

fn show(name: &str, chats: &[Chat]) -> Result<Value, String> {
    let dir = home_of(name)?;
    if !dir.is_dir() {
        return Err("This project's folder is gone.".into());
    }
    let rules = std::fs::read_to_string(dir.join(RULES)).unwrap_or_default();
    let rules = rules.trim();
    let mut write = vec![json!({
        "label": if rules.is_empty() { "Add instructions" } else { "Edit" },
        "argv": ["rules", name],
        "edit": rules,
        "hint": "What should every chat in this project know?",
    })];
    if !rules.is_empty() {
        write.push(json!({
            "label": "Remove",
            "argv": ["unrule", name],
            "confirm": "Remove the instructions?",
        }));
    }
    let files: Vec<Value> = names(&dir)
        .into_iter()
        .map(|(file, folder)| match folder {
            true => json!({"title": format!("{file}/")}),
            false => json!({"title": file, "actions": [{
                "label": "Delete",
                "argv": ["drop", name, file],
                "confirm": "Delete the project's copy?",
            }]}),
        })
        .collect();
    let folders: Vec<Value> = extras(&dir)
        .iter()
        .map(|folder| {
            json!({"title": folder, "actions": [{"label": "Remove", "argv": ["unlink", name, folder]}]})
        })
        .collect();
    let chats: Vec<Value> = chats
        .iter()
        .filter(|c| c.cwd == dir)
        .map(|c| json!({"title": c.title, "actions": [{"label": "Open", "session": c.id}]}))
        .collect();
    Ok(json!({
        "version": 1,
        "title": name,
        "actions": [{"label": "New chat", "folder": dir, "primary": true}],
        "sections": [
            {
                "title": "Instructions",
                "id": "rules",
                "text": rules,
                "empty": if rules.is_empty() { "Every chat in the project reads these." } else { "" },
                "actions": write,
            },
            {
                "title": "Files",
                "id": "files",
                "rows": files,
                "empty": "Files you add are copied here, and every chat can read them.",
                "actions": [{"label": "Add files", "argv": ["add", name], "pick": "files"}],
            },
            {
                "title": "Folders",
                "id": "folders",
                "rows": folders,
                "empty": "Folders you add stay where they are.",
                "actions": [{"label": "Add a folder", "argv": ["link", name], "pick": "folder"}],
            },
            {"title": "Chats", "id": "chats", "rows": chats, "empty": "No chats yet"},
        ],
    }))
}

fn add(dir: &Path, from: &Path) -> Result<(), String> {
    let name = from.file_name().ok_or("That file has no name.")?;
    let shown = name.to_string_lossy();
    if shown.starts_with('.') || shown == RULES {
        return Err(format!(
            "{shown} was not added. Use Instructions for {RULES}, and rename files that start with a dot."
        ));
    }
    let to = dir.join(name);
    if to.exists() {
        return Err(format!("The project already has {shown}."));
    }
    let copied = std::fs::copy(from, &to);
    copied
        .map(drop)
        .map_err(|e| format!("{shown} was not added: {e}."))
}

pub fn answer(words: &[&str], chats: &[Chat]) -> Result<Value, String> {
    let lost = |e: std::io::Error| format!("The project could not be changed: {e}.");
    match words {
        ["list"] => return Ok(list(chats)),
        ["show", name] => return show(name, chats),
        ["new", name] => {
            let dir = home_of(name)?;
            if dir.exists() {
                return Err(format!("There is already a project called {name}."));
            }
            std::fs::create_dir_all(dir).map_err(lost)?;
        }
        ["rules", name, text] => {
            std::fs::write(home_of(name)?.join(RULES), format!("{text}\n")).map_err(lost)?
        }
        ["unrule", name] => std::fs::remove_file(home_of(name)?.join(RULES)).map_err(lost)?,
        ["add", name, files @ ..] => {
            let dir = home_of(name)?;
            for file in files {
                add(&dir, Path::new(file))?;
            }
        }
        ["drop", name, file] => std::fs::remove_file(home_of(name)?.join(file)).map_err(lost)?,
        ["link", name, folder] => set(&home_of(name)?, Path::new(folder), true)?,
        ["unlink", name, folder] => set(&home_of(name)?, Path::new(folder), false)?,
        _ => return Err("Projects cannot do that.".into()),
    }
    Ok(Value::Null)
}
