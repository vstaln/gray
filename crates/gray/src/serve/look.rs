use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Context as _;
use base64::Engine as _;
use serde_json::{Value, json};

const TEXT: u64 = 2_000_000;
const PICTURE: u64 = 10_000_000;
const LARGE: u64 = 5_000_000;
const DIFF: usize = 8_000_000;
const NAMES: usize = 20_000;
const ROWS: usize = 5000;
const NEW: usize = 2000;
const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"];

pub(super) fn answer(asked: &Value) -> anyhow::Result<Value> {
    let text = |key: &str| asked[key].as_str().unwrap_or_default();
    if asked["op"] == "folders" {
        return folders(text("path"));
    }
    let cwd = Path::new(text("cwd"))
        .canonicalize()
        .with_context(|| format!("{} no longer exists", text("cwd")))?;
    match text("op") {
        "files" => {
            let open = asked["open"].as_array().into_iter().flatten();
            let open = open.filter_map(|p| Some(cwd.join(p.as_str()?)));
            let mut out = Vec::new();
            walk(&cwd, &cwd, &open.collect(), 0, &mut out);
            Ok(json!({"files": out}))
        }
        "names" => Ok(json!({"names": names(&cwd)})),
        "read" => read(&cwd, text("path")),
        "tree" => Ok(json!({"tree": Scratch::new(&cwd).and_then(|s| s.tree())})),
        "diff" => Ok(json!({
            "diff": Scratch::new(&cwd).map(|s| s.diff(asked["from"].as_str())),
            "branch": git(&cwd, &["symbolic-ref", "--short", "-q", "HEAD"]).map(trimmed),
            "top": git(&cwd, &["rev-parse", "--show-toplevel"]).map(trimmed),
        })),
        op => anyhow::bail!("this Gray does not know the request {op}"),
    }
}

fn trimmed(said: String) -> String {
    said.trim_end_matches('\n').to_string()
}

fn folders(path: &str) -> anyhow::Result<Value> {
    let home = gray_core::paths::user_home().context("no home folder")?;
    let path = match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None if path.is_empty() => home,
        None => home.join(path),
    };
    let path = path
        .canonicalize()
        .with_context(|| format!("{} does not exist", path.display()))?;
    let mut found: Vec<String> = std::fs::read_dir(&path)
        .with_context(|| format!("{} cannot be opened", path.display()))?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    found.sort_by_key(|name| name.to_lowercase());
    found.truncate(ROWS);
    Ok(json!({"path": path, "folders": found}))
}

fn inside(cwd: &Path, path: &str) -> Option<PathBuf> {
    let path = cwd.join(path).canonicalize().ok()?;
    let kept = gray_core::paths::attachments_dir().and_then(|d| d.canonicalize().ok());
    let allowed = path.starts_with(cwd) || kept.is_some_and(|d| path.starts_with(d));
    (allowed && path.is_file()).then_some(path)
}

fn read(cwd: &Path, path: &str) -> anyhow::Result<Value> {
    let nothing = |why: &str| Ok(json!({"nothing": why}));
    let Some(path) = inside(cwd, path) else {
        return nothing("This file is gone");
    };
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let picture = PICTURES.contains(&kind.to_lowercase().as_str());
    let limit = if picture { PICTURE } else { TEXT };
    let mut bytes = Vec::new();
    let taken = std::fs::File::open(&path).and_then(|f| f.take(limit + 1).read_to_end(&mut bytes));
    if taken.is_err() {
        return nothing("This file cannot be read");
    }
    if bytes.len() as u64 > limit {
        return nothing("This file is too large to show here");
    }
    if picture {
        let picture = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Ok(json!({"picture": picture}));
    }
    match String::from_utf8(bytes) {
        Ok(text) if text.trim().is_empty() => nothing("This file is empty"),
        Ok(text) if !text.contains('\0') => Ok(json!({"text": text})),
        _ => nothing("This file is not text"),
    }
}

fn walk(cwd: &Path, dir: &Path, open: &HashSet<PathBuf>, depth: usize, out: &mut Vec<Value>) {
    let mut found: Vec<(bool, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            (
                !e.path().is_dir(),
                e.file_name().to_string_lossy().into_owned(),
            )
        })
        .filter(|(_, name)| !name.starts_with('.'))
        .collect();
    let skip = ignored(dir, &found);
    found.retain(|(_, name)| !skip.contains(name));
    found.sort_by_key(|(file, name)| (*file, name.to_lowercase()));
    for (file, name) in found {
        if out.len() >= ROWS {
            return;
        }
        let path = dir.join(&name);
        let place = path.strip_prefix(cwd).unwrap_or(&path);
        out.push(json!({"path": place, "name": name, "depth": depth, "folder": !file}));
        if !file && open.contains(&path) {
            walk(cwd, &path, open, depth + 1, out);
        }
    }
}

fn ignored(dir: &Path, found: &[(bool, String)]) -> HashSet<String> {
    let child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return HashSet::new();
    };
    let names: Vec<&str> = found.iter().map(|(_, name)| name.as_str()).collect();
    let list = names.join("\0");
    let feed = child
        .stdin
        .take()
        .map(|mut pipe| std::thread::spawn(move || pipe.write_all(list.as_bytes())));
    let out = child.wait_with_output().map(|o| o.stdout);
    if let Some(feed) = feed {
        let _ = feed.join();
    }
    split(&out.unwrap_or_default()).collect()
}

fn split(out: &[u8]) -> impl Iterator<Item = String> + '_ {
    out.split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn names(cwd: &Path) -> Vec<String> {
    if let Some(list) = git(cwd, &["ls-files", "-co", "--exclude-standard", "-z"]) {
        return split(list.as_bytes()).take(NAMES).collect();
    }
    let mut found = Vec::new();
    let mut pending = vec![cwd.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => {
                    let place = path.strip_prefix(cwd).unwrap_or(&path);
                    found.push(place.to_string_lossy().into_owned());
                }
                _ => {}
            }
            if found.len() >= ROWS {
                return found;
            }
        }
    }
    found
}

struct Scratch {
    dir: PathBuf,
    index: PathBuf,
    objects: PathBuf,
    real: PathBuf,
}

impl Scratch {
    fn new(dir: &Path) -> Option<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let within = |name: &str| {
            let path = git(dir, &["rev-parse", "--git-path", name])?;
            Some(dir.join(path.trim_end_matches('\n')))
        };
        let (from, real) = (within("index")?, within("objects")?);
        let place = super::folder().ok()?.join("scratch");
        let objects = place.join("objects");
        std::fs::create_dir_all(&objects).ok()?;
        let index = place.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
        if from.exists() {
            std::fs::copy(from, &index).ok()?;
        }
        Some(Self {
            dir: dir.to_path_buf(),
            index,
            objects,
            real: real.canonicalize().ok()?,
        })
    }

    fn run(&self, args: &[&str], paths: &[String]) -> Option<Vec<u8>> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .arg("--literal-pathspecs")
            .args(["-c", "core.quotePath=false"])
            .args(["-c", "core.bigFileThreshold=5m"])
            .args(["-c", "diff.noprefix=false"])
            .args(["-c", "diff.mnemonicPrefix=false"])
            .args(args)
            .args(paths)
            .stdin(Stdio::null())
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_OBJECT_DIRECTORY", &self.objects)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.real)
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)
    }

    fn untracked(&self) -> Vec<String> {
        let list = self.run(&["ls-files", "-o", "--exclude-standard", "-z"], &[]);
        split(&list.unwrap_or_default())
            .filter(|p| !p.ends_with('/'))
            .take(NEW)
            .collect()
    }

    fn tree(&self) -> Option<String> {
        self.run(&["add", "-u"], &[])?;
        let mut new = self.untracked();
        new.retain(|p| std::fs::symlink_metadata(self.dir.join(p)).is_ok_and(|m| m.len() < LARGE));
        if !new.is_empty() {
            self.run(&["add", "--"], &new)?;
        }
        let tree = self.run(&["write-tree"], &[])?;
        Some(String::from_utf8_lossy(&tree).trim().to_string())
    }

    fn diff(&self, from: Option<&str>) -> String {
        let new = self.untracked();
        if !new.is_empty() {
            self.run(&["add", "-N", "--"], &new);
        }
        let against = |base: &str| {
            let args = ["diff", base, "--no-color", "--no-ext-diff", "--no-textconv"];
            self.run(&args, &[])
        };
        let known = |tree: &str| tree.len() >= 40 && tree.bytes().all(|b| b.is_ascii_hexdigit());
        let out = match from {
            Some(tree) if known(tree) => against(tree),
            Some(_) => None,
            None => against("HEAD").or_else(|| against(EMPTY)),
        };
        let mut text = String::from_utf8_lossy(&out.unwrap_or_default()).into_owned();
        if text.len() > DIFF {
            text.truncate(text.floor_char_boundary(DIFF));
            text.truncate(text.rfind("\ndiff --git ").map_or(0, |at| at + 1));
        }
        text
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.index);
    }
}
