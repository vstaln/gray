use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::system::remote;

pub type Marks = HashMap<String, u64>;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = crate::command("git")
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
    let mut cmd = crate::command("git");
    cmd.arg("-C").arg(dir).args(["switch", "--no-guess"]);
    if create {
        cmd.arg("--create");
    }
    let out = cmd.arg(name).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    Err(refusal(&out))
}

fn refusal(out: &Output) -> String {
    let all = match out.stderr.trim_ascii() {
        [] => &out.stdout,
        _ => &out.stderr,
    };
    let said = uncoloured(&String::from_utf8_lossy(all));
    let said = said.trim();
    let said = said
        .strip_prefix("error: ")
        .or(said.strip_prefix("fatal: "))
        .unwrap_or(said);
    match said.is_empty() {
        true => "Git stopped without saying why.".into(),
        false => said.into(),
    }
}

fn uncoloured(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(|c: char| ('@'..='~').contains(&c));
        out.push_str(end.map_or("", |at| &part[at + 1..]));
    }
    out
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
        let out = crate::command("git")
            .arg("-C")
            .arg(&self.dir)
            .arg("--literal-pathspecs")
            .args(["-c", "core.quotePath=false"])
            .args(["-c", "core.bigFileThreshold=5m"])
            .args(["-c", "diff.noprefix=false"])
            .args(["-c", "diff.relative=false"])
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

pub fn unmerged(dir: &Path) -> Option<(usize, usize)> {
    if remote::far(dir) {
        return None;
    }
    let base = [
        "origin/HEAD",
        "origin/main",
        "origin/master",
        "main",
        "master",
    ]
    .iter()
    .find_map(|main| git(dir, &["merge-base", "HEAD", main]))?;
    let scratch = Scratch::new(dir)?;
    let new = scratch.untracked();
    if !new.is_empty() {
        scratch.run(&["add", "-N", "--"], &new);
    }
    let args = [
        "diff",
        base.trim(),
        "--numstat",
        "--no-ext-diff",
        "--no-textconv",
    ];
    let counts = scratch.run(&args, &[])?;
    Some(counts.lines().fold((0, 0), |(added, removed), line| {
        let mut cells = line.split('\t').map(|n| n.parse().unwrap_or(0));
        (
            added + cells.next().unwrap_or(0),
            removed + cells.next().unwrap_or(0),
        )
    }))
}

pub fn holds(dir: &Path) -> bool {
    let at = dir.join(".git");
    at.is_file() || at.join("HEAD").exists()
}

pub fn top(dir: &Path) -> Option<PathBuf> {
    if remote::far(dir) {
        return remote::top(dir);
    }
    dir.ancestors().find(|d| holds(d)).map(Path::to_path_buf)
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

pub struct Entry {
    pub staged: bool,
    pub unstaged: bool,
    pub conflict: bool,
    pub fixed: bool,
    pub new: bool,
    planned: bool,
    seal: String,
}

pub struct Desk {
    pub dir: PathBuf,
    pub top: PathBuf,
    pub entries: BTreeMap<String, Entry>,
    pub merging: bool,
    pub detached: bool,
    head: String,
}

impl Desk {
    fn seal(&self, path: &str) -> String {
        match self.entries.get(path) {
            Some(entry) => entry.seal.clone(),
            None => stamp(&self.top.join(path)),
        }
    }

    pub fn seals(&self, paths: &[String]) -> Vec<(String, String)> {
        let seals = paths.iter().map(|p| (p.clone(), self.seal(p)));
        seals.collect()
    }

    pub fn index(&self) -> String {
        let staged = self.entries.iter().filter(|(_, e)| e.staged);
        staged.fold(self.head.clone(), |all, (path, entry)| {
            let record = entry.seal.trim_start_matches('+');
            let record = record.split('\0').next().unwrap_or_default();
            let mut parts = record.split(' ');
            let how = parts.next().and_then(|xy| xy.get(..1)).unwrap_or_default();
            let (mode, blob) = (parts.nth(2), parts.nth(2));
            format!("{all}\0{path}\0{how} {mode:?} {blob:?}")
        })
    }
}

fn stamp(path: &Path) -> String {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return "\0gone".into();
    };
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        (meta.ino(), meta.mode(), meta.ctime(), meta.ctime_nsec())
    };
    #[cfg(not(unix))]
    let inode = meta.permissions().readonly();
    let (kind, size, changed) = (meta.file_type(), meta.len(), meta.modified().ok());
    format!("\0{kind:?} {size} {changed:?} {inode:?}")
}

fn tell(dir: &Path, args: &[&str], paths: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = crate::command("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(paths);
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    match out.status.success() {
        true => Ok(out.stdout),
        false => Err(refusal(&out)),
    }
}

const LISTED: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

fn listed<'a>(paths: impl IntoIterator<Item = &'a String>) -> Vec<u8> {
    let mut out = Vec::new();
    for path in paths {
        out.extend_from_slice(path.as_bytes());
        out.push(0);
    }
    out
}

pub fn desk(dir: &Path) -> Result<Desk, String> {
    let asked = [
        "rev-parse",
        "--show-toplevel",
        "--absolute-git-dir",
        "--show-prefix",
    ];
    let said = String::from_utf8(tell(dir, &asked, &[])?).map_err(|e| e.to_string())?;
    let lines: Vec<&str> = said.split('\n').collect();
    let &[top, inside, prefix, ""] = lines.as_slice() else {
        return Err("The folder's name cannot be read.".into());
    };
    let top = PathBuf::from(top);
    let args = [
        "--no-optional-locks",
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--no-ahead-behind",
        "--no-renames",
        "--untracked-files=all",
    ];
    let list = tell(dir, &args, &[])?;
    let mut desk = Desk {
        dir: dir.to_path_buf(),
        merging: Path::new(inside).join("MERGE_HEAD").exists(),
        detached: false,
        head: String::new(),
        entries: BTreeMap::new(),
        top,
    };
    for row in list.split(|b| *b == 0) {
        let Ok(row) = std::str::from_utf8(row) else {
            continue;
        };
        let Some((kind, rest)) = row.split_once(' ') else {
            continue;
        };
        let count = match kind {
            "1" => 8,
            "u" => 10,
            "?" => 1,
            "#" => {
                desk.detached |= rest == "branch.head (detached)";
                desk.head.push_str(rest);
                desk.head.push('\n');
                continue;
            }
            _ => continue,
        };
        let Some(path) = rest.splitn(count, ' ').last() else {
            continue;
        };
        let record = rest[..rest.len() - path.len()].trim_end();
        let parts: Vec<&str> = record.split(' ').collect();
        let new = kind == "?";
        if new && (path.ends_with('/') || !path.starts_with(prefix)) {
            continue;
        }
        let how = parts.first().copied().unwrap_or_default();
        let module = parts.get(1).copied().unwrap_or("N...");
        let inner = module.starts_with('S') && !module.starts_with("SC");
        let conflict = kind == "u";
        let entry = Entry {
            staged: kind == "1" && !how.starts_with('.'),
            unstaged: new || conflict || (!how.ends_with('.') && !(inner && how.ends_with('M'))),
            conflict,
            fixed: module.starts_with('S'),
            new: new || (kind == "1" && parts.get(2) == Some(&"000000")),
            planned: how == ".A",
            seal: format!("{record}{}", stamp(&desk.top.join(path))),
        };
        if let Some(before) = desk.entries.get_mut(path) {
            before.unstaged = true;
            before.seal.insert(0, '+');
            continue;
        }
        desk.entries.insert(path.to_string(), entry);
    }
    Ok(desk)
}

pub fn stage(top: &Path, paths: &[String]) -> Result<(), String> {
    let args = [["add", "-A"], LISTED].concat();
    tell(top, &args, &listed(paths)).map(drop)
}

pub fn unstage(top: &Path, paths: &[String]) -> Result<(), String> {
    let args = [["reset", "-q"], LISTED].concat();
    tell(top, &args, &listed(paths)).map(drop)
}

pub fn commit(dir: &Path, index: &str, message: &str) -> Result<(), String> {
    if desk(dir)?.index() != index {
        return Err("What is staged has changed. Check it, then commit again.".into());
    }
    let out = crate::command("git")
        .arg("-C")
        .arg(dir)
        .args(["commit", "-m", message])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    match out.status.success() {
        true => Ok(()),
        false => Err(refusal(&out)),
    }
}

enum Kept {
    Gone,
    File(PathBuf),
    #[cfg_attr(not(unix), allow(dead_code))]
    Link(PathBuf),
}

struct Saved {
    path: String,
    kept: Kept,
    index: Vec<u8>,
    planned: bool,
}

pub struct Lost {
    pub top: PathBuf,
    pub name: String,
    files: Vec<Saved>,
    after: Vec<(String, String)>,
}

impl Lost {
    fn settle(&mut self, dir: &Path) -> Result<(), String> {
        let paths: Vec<String> = self.files.iter().map(|f| f.path.clone()).collect();
        self.after = desk(dir)?.seals(&paths);
        Ok(())
    }
}

fn reachable(top: &Path, path: &str) -> Result<PathBuf, String> {
    let near = Path::new(path);
    let odd = |c: Component| {
        !matches!(c, Component::Normal(_)) || c.as_os_str().eq_ignore_ascii_case(".git")
    };
    if path.is_empty() || near.components().any(odd) {
        return Err(format!("{path} is outside the repository."));
    }
    for above in near
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        let name = above.display();
        match std::fs::symlink_metadata(top.join(above)) {
            Ok(meta) if meta.is_symlink() => {
                return Err(format!("{name} is a link, so {path} was left alone."));
            }
            Ok(meta) if !meta.is_dir() => {
                return Err(format!("{name} is a file, so {path} was left alone."));
            }
            _ => {}
        }
    }
    let full = top.join(near);
    match std::fs::symlink_metadata(&full) {
        Ok(meta) if meta.is_dir() => Err(format!("{path} is a folder now, so it was left alone.")),
        Ok(meta) if !meta.is_file() && !(cfg!(unix) && meta.is_symlink()) => {
            Err(format!("{path} cannot be saved, so it was left alone."))
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{path}: {e}")),
        _ => Ok(full),
    }
}

fn keep(full: &Path, into: PathBuf) -> std::io::Result<Kept> {
    match std::fs::symlink_metadata(full) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::Gone),
        Err(e) => Err(e),
        Ok(meta) if meta.is_symlink() => Ok(Kept::Link(std::fs::read_link(full)?)),
        Ok(meta) => match std::fs::copy(full, &into)? == meta.len() {
            true => Ok(Kept::File(into)),
            false => Err(std::io::Error::other("the file is being written")),
        },
    }
}

fn put(kept: &Kept, full: &Path) -> std::io::Result<()> {
    let Some(folder) = full.parent().filter(|_| !matches!(kept, Kept::Gone)) else {
        return match std::fs::remove_file(full) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(folder)?;
    let part = folder.join(format!(".gray-undo-{}", std::process::id()));
    let made = match kept {
        Kept::File(from) => std::fs::copy(from, &part).map(drop),
        #[cfg(unix)]
        Kept::Link(to) => std::os::unix::fs::symlink(to, &part),
        _ => Err(std::io::ErrorKind::Unsupported.into()),
    };
    let done = made.and_then(|()| std::fs::rename(&part, full));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

pub fn discard(
    dir: &Path,
    top: &Path,
    name: &str,
    shown: &[(String, String)],
) -> Result<Lost, (Option<Lost>, String)> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let stop = |said: String| (None, said);
    let desk = desk(dir).map_err(stop)?;
    let moved = || format!("{name} has changed since it was shown, so nothing was discarded.");
    if desk.top != top || shown.iter().any(|(path, seal)| desk.seal(path) != *seal) {
        return Err(stop(moved()));
    }
    let held = |(path, _): &(String, String)| {
        let entry = desk.entries.get(path);
        entry.is_none_or(|e| e.conflict || e.fixed)
    };
    if desk.merging || shown.iter().any(held) {
        return Err(stop(format!("{name} cannot be discarded.")));
    }
    let safe = scratch()
        .join("discarded")
        .join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir_all(&safe).map_err(|e| stop(e.to_string()))?;
    let mut lost = Lost {
        top: top.to_path_buf(),
        name: name.to_string(),
        files: Vec::new(),
        after: Vec::new(),
    };
    for (i, (path, _)) in shown.iter().enumerate() {
        let full = reachable(top, path).map_err(stop)?;
        let kept = keep(&full, safe.join(i.to_string())).map_err(|e| {
            stop(format!(
                "{path} could not be saved, so it was left alone: {e}"
            ))
        })?;
        let index = tell(top, &["ls-files", "-s", "-z", "--", path], &[]).map_err(stop)?;
        let own = |row: &&[u8]| {
            let at = row.iter().position(|b| *b == b'\t');
            at.is_some_and(|at| row[at + 1..] == *path.as_bytes())
        };
        let mut rows = index.split(|b| *b == 0).filter(own).collect::<Vec<_>>();
        rows.push(b"");
        lost.files.push(Saved {
            path: path.clone(),
            kept,
            index: rows.join(&b'\0'),
            planned: desk.entries.get(path).is_some_and(|e| e.planned),
        });
    }
    let same = |(path, seal): &(String, String)| seal.ends_with(&stamp(&top.join(path)));
    if !shown.iter().all(same) {
        return Err(stop(moved()));
    }
    let done = clear(&desk, top, &lost.files).and_then(|()| lost.settle(dir));
    let Err(said) = done else {
        return Ok(lost);
    };
    let _ = lost.settle(dir);
    let touched = lost.after != shown;
    Err((touched.then_some(lost), said))
}

fn clear(desk: &Desk, top: &Path, files: &[Saved]) -> Result<(), String> {
    let paths = files.iter().map(|f| &f.path);
    let indexed = files.iter().filter(|f| !f.index.is_empty());
    let indexed: Vec<String> = indexed.map(|f| f.path.clone()).collect();
    if !indexed.is_empty() {
        unstage(top, &indexed)?;
    }
    let (new, old): (Vec<_>, Vec<_>) =
        paths.partition(|p| desk.entries.get(*p).is_some_and(|e| e.new));
    for path in new {
        let full = reachable(top, path)?;
        put(&Kept::Gone, &full).map_err(|e| format!("{path}: {e}"))?;
    }
    if !old.is_empty() {
        for path in &old {
            reachable(top, path)?;
        }
        let args = [["checkout", "-q", "HEAD"].as_slice(), &LISTED].concat();
        tell(top, &args, &listed(old))?;
    }
    Ok(())
}

pub fn restore(dir: &Path, lost: &mut Lost) -> Result<(), String> {
    let name = &lost.name;
    let desk = desk(dir)?;
    if desk.top != lost.top || lost.after.iter().any(|(p, seal)| desk.seal(p) != *seal) {
        return Err(format!(
            "{name} has changed since it was discarded, so it was left alone."
        ));
    }
    let done = refill(lost);
    if done.is_err() {
        let _ = lost.settle(dir);
    }
    done
}

fn refill(lost: &Lost) -> Result<(), String> {
    let top = &lost.top;
    let mut places = Vec::new();
    for file in &lost.files {
        places.push((file, reachable(top, &file.path)?));
    }
    let gone = listed(lost.files.iter().map(|f| &f.path));
    tell(
        top,
        &["update-index", "-z", "--force-remove", "--stdin"],
        &gone,
    )?;
    let plain = lost.files.iter().filter(|f| !f.planned);
    let rows: Vec<u8> = plain.flat_map(|f| f.index.clone()).collect();
    tell(top, &["update-index", "-z", "--index-info"], &rows)?;
    for (file, full) in &places {
        put(&file.kept, full).map_err(|e| format!("{}: {e}", file.path))?;
    }
    for file in lost.files.iter().filter(|f| f.planned) {
        tell(top, &["add", "-N", "--", &file.path], &[])?;
    }
    Ok(())
}
