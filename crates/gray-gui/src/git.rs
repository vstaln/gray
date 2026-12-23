use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::remote;

pub type Marks = HashMap<String, u64>;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn branch(dir: &Path) -> Option<String> {
    if remote::far(dir) {
        return remote::branch(dir);
    }
    let dot = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|d| d.exists())?;
    let git = if dot.is_dir() {
        dot
    } else {
        let said = std::fs::read_to_string(&dot).ok()?;
        dot.parent()?.join(said.strip_prefix("gitdir:")?.trim())
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let name = head.trim().strip_prefix("ref: refs/heads/")?;
    Some(name.to_string())
}

pub fn branches(dir: &Path) -> Vec<(String, Option<PathBuf>)> {
    let shape = "--format=%(refname:short)%09%(worktreepath)";
    let args = ["for-each-ref", "--sort=-committerdate", shape, "refs/heads"];
    git(dir, &args)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (name, place) = line.split_once('\t')?;
            let place = Some(PathBuf::from(place)).filter(|p| p.is_dir());
            Some((name.to_string(), place))
        })
        .collect()
}

pub fn switch(dir: &Path, name: &str, create: bool) -> Result<(), String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(["switch", "--no-guess"]);
    if create {
        cmd.arg("--create");
    }
    let out = cmd.arg(name).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = said.trim();
    Err(said
        .strip_prefix("error: ")
        .or(said.strip_prefix("fatal: "))
        .unwrap_or(said)
        .to_string())
}

const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const LARGE: u64 = 5_000_000;
const PLENTY: usize = 2000;

struct Scratch {
    dir: PathBuf,
    index: PathBuf,
    real: PathBuf,
}

impl Scratch {
    fn new(dir: &Path) -> Option<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let inside = |name: &str| {
            let path = git(dir, &["rev-parse", "--git-path", name])?;
            Some(dir.join(path.trim_end_matches('\n')))
        };
        let (from, real) = (inside("index")?, inside("objects")?);
        sweep();
        std::fs::create_dir_all(scratch().join("objects")).ok()?;
        let index = scratch().join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
        if from.exists() {
            std::fs::copy(from, &index).ok()?;
        }
        Some(Self {
            dir: dir.to_path_buf(),
            index,
            real: real.canonicalize().ok()?,
        })
    }

    fn run(&self, args: &[&str], paths: &[String]) -> Option<String> {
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
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_OBJECT_DIRECTORY", scratch().join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.real)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn untracked(&self) -> Vec<String> {
        let list = self.run(&["ls-files", "-o", "--exclude-standard", "-z"], &[]);
        list.unwrap_or_default()
            .split('\0')
            .filter(|p| !p.is_empty() && !p.ends_with('/'))
            .take(PLENTY)
            .map(str::to_string)
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.index);
    }
}

pub fn scratch() -> PathBuf {
    crate::data_dir()
        .join("scratch")
        .join(std::process::id().to_string())
}

fn sweep() {
    static SWEPT: Once = Once::new();
    SWEPT.call_once(|| {
        let old = |e: &std::fs::DirEntry| {
            let changed = e.metadata().and_then(|m| m.modified()).ok();
            changed
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(3 * 86400))
        };
        let around = scratch().parent().map(std::fs::read_dir);
        for entry in around.into_iter().flatten().flatten().flatten() {
            if old(&entry) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    });
}

pub fn tree(dir: &Path) -> Option<String> {
    if remote::far(dir) {
        return remote::tree(dir);
    }
    let scratch = Scratch::new(dir)?;
    scratch.run(&["add", "-u"], &[])?;
    let mut new = scratch.untracked();
    new.retain(|p| std::fs::symlink_metadata(dir.join(p)).is_ok_and(|m| m.len() < LARGE));
    if !new.is_empty() {
        scratch.run(&["add", "--"], &new)?;
    }
    Some(scratch.run(&["write-tree"], &[])?.trim().to_string())
}

pub fn diff(dir: &Path, from: Option<&str>) -> String {
    if remote::far(dir) {
        return remote::diff(dir, from);
    }
    let Some(scratch) = Scratch::new(dir) else {
        return String::new();
    };
    let new = scratch.untracked();
    if !new.is_empty() {
        scratch.run(&["add", "-N", "--"], &new);
    }
    let against = |base| {
        let args = ["diff", base, "--no-color", "--no-ext-diff", "--no-textconv"];
        scratch.run(&args, &[])
    };
    match from {
        Some(tree) => against(tree),
        None => against("HEAD").or_else(|| against(EMPTY)),
    }
    .unwrap_or_default()
}

pub fn top(dir: &Path) -> Option<PathBuf> {
    if remote::far(dir) {
        return remote::top(dir);
    }
    dir.ancestors()
        .find(|d| d.join(".git").exists())
        .map(Path::to_path_buf)
}

pub fn files(dir: &Path) -> Vec<String> {
    if remote::far(dir) {
        return remote::names(dir);
    }
    if let Some(list) = git(dir, &["ls-files", "-co", "--exclude-standard", "-z"]) {
        return list
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
    }
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => {
                    if let Ok(rel) = path.strip_prefix(dir) {
                        found.push(rel.to_string_lossy().into_owned());
                    }
                }
                _ => {}
            }
            if found.len() >= 5000 {
                return found;
            }
        }
    }
    found
}

pub fn marks(dir: &Path) -> Marks {
    let mut out: Marks = HashMap::new();
    let mut file = String::new();
    let mut hasher = DefaultHasher::new();
    for line in diff(dir, None).lines() {
        if line.starts_with("diff --git ") {
            if !file.is_empty() {
                out.insert(std::mem::take(&mut file), hasher.finish());
            }
            hasher = DefaultHasher::new();
            file = line.into();
        }
        line.hash(&mut hasher);
    }
    if !file.is_empty() {
        out.insert(file, hasher.finish());
    }
    out
}

pub fn differing(before: &Marks, after: &Marks) -> usize {
    let changed = after.iter().filter(|(f, h)| before.get(*f) != Some(h));
    let undone = before.keys().filter(|f| !after.contains_key(*f));
    changed.count() + undone.count()
}
