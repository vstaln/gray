use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{git, prefs};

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

pub fn extras(project: &Path) -> Vec<PathBuf> {
    let saved = prefs::read_object(&file()).unwrap_or_default();
    let listed = project.to_str().and_then(|p| saved.get(p)?.as_array());
    let folders = listed.into_iter().flatten().filter_map(Value::as_str);
    folders.map(PathBuf::from).collect()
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
    prefs::write_object(&file(), &saved)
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
        && !(parts.len() == 2 && folder.join(parts[0].as_ref()).join(".git").exists())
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
        if path.join(".git").exists() {
            if !linked(&path) {
                found.push(path);
            }
        } else if deeper {
            scan(&path, false, found);
        }
    }
}

pub fn repos(cwd: &Path, project: &Path, count: bool) -> Vec<Repo> {
    let own = git::top(cwd);
    let mut tops: Vec<PathBuf> = own.iter().cloned().collect();
    if own.is_none() {
        scan(cwd, true, &mut tops);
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
