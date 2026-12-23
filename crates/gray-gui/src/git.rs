use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

pub type Marks = HashMap<String, u64>;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    let ok = out.status.success() || (args.contains(&"--no-index") && out.status.code() == Some(1));
    ok.then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn branch(dir: &Path) -> Option<String> {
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

pub fn diff(dir: &Path) -> String {
    let mut text = git(dir, &["diff", "HEAD", "--no-color", "--no-ext-diff"])
        .or_else(|| git(dir, &["diff", "--no-color", "--no-ext-diff"]))
        .unwrap_or_default();
    let new = git(dir, &["ls-files", "-o", "--exclude-standard", "-z"]).unwrap_or_default();
    for path in new.split('\0').filter(|p| !p.is_empty()).take(200) {
        let args = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-index",
            "--",
            "/dev/null",
            path,
        ];
        text.push_str(&git(dir, &args).unwrap_or_default());
    }
    text
}

pub fn files(dir: &Path) -> Vec<String> {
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
    for line in diff(dir).lines() {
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
