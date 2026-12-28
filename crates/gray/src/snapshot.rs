use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use gray_core::message::{ContentBlock, Message, Role};
use serde::{Deserialize, Serialize};

const MAX_UNTRACKED_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SAVED_TURNS: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Repo {
    work: PathBuf,
    git_dir: PathBuf,
    scope: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Turn {
    session: Option<String>,
    at: usize,
    prompt: String,
    repo: Repo,
    start: String,
    end: String,
    files: Vec<String>,
}

struct Undone {
    session: Option<String>,
    at: usize,
    prompt: String,
    dropped: Vec<Message>,
    turns: Vec<Turn>,
    files: Vec<String>,
    before: Option<String>,
}

#[derive(Clone)]
struct Meta {
    work: PathBuf,
    common: PathBuf,
    exclude: PathBuf,
    scope: String,
}

static METAS: Mutex<BTreeMap<PathBuf, Meta>> = Mutex::new(BTreeMap::new());
static TURNS: Mutex<Vec<Turn>> = Mutex::new(Vec::new());
static LOADED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static UNDONE: Mutex<Vec<Undone>> = Mutex::new(Vec::new());

fn safe_session_key(session: &str) -> Option<&str> {
    (!session.is_empty()
        && session.len() <= 128
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(session)
}

fn turns_file(session: &str) -> Option<PathBuf> {
    let key = safe_session_key(session)?;
    Some(
        gray_core::paths::gray_home()?
            .join("snapshot")
            .join("sessions")
            .join(format!("{key}.json")),
    )
}

fn anchor_refs(turn: &Turn) {
    let Some(sid) = turn.session.as_deref().and_then(safe_session_key) else {
        return;
    };
    for (suffix, tree) in [("start", &turn.start), ("end", &turn.end)] {
        let mut cmd = git(&turn.repo);
        cmd.args([
            "update-ref",
            &format!("refs/gray/turns/{sid}/{}-{suffix}", turn.at),
            tree,
        ]);
        let _ = run(cmd);
    }
}

fn ensure_loaded(session: Option<&str>) {
    let Some(sid) = session.and_then(safe_session_key) else {
        return;
    };
    {
        let mut loaded = LOADED.lock().expect("undo lock");
        if !loaded.insert(sid.to_string()) {
            return;
        }
    }
    let Some(path) = turns_file(sid) else {
        return;
    };
    let Ok(raw) = std::fs::read(&path) else {
        return;
    };
    let Ok(saved) = serde_json::from_slice::<Vec<Turn>>(&raw) else {
        return;
    };
    let mut all = TURNS.lock().expect("undo lock");
    for turn in saved {
        if turn.repo.git_dir.join("HEAD").is_file()
            && !all
                .iter()
                .any(|existing| existing.session == turn.session && existing.at == turn.at)
        {
            all.push(turn);
        }
    }
}

fn persist_session(session: Option<&str>) {
    let Some(sid) = session.and_then(safe_session_key) else {
        return;
    };
    let Some(path) = turns_file(sid) else {
        return;
    };
    let mut mine: Vec<Turn> = TURNS
        .lock()
        .expect("undo lock")
        .iter()
        .filter(|t| t.session.as_deref() == Some(sid))
        .cloned()
        .collect();
    if mine.len() > MAX_SAVED_TURNS {
        mine.drain(..mine.len() - MAX_SAVED_TURNS);
    }
    if mine.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&mine) else {
        return;
    };
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub(crate) fn is_prompt(message: &Message) -> bool {
    message.role == Role::User
        && !message.injected
        && !message
            .content
            .iter()
            .any(|block| matches!(block, ContentBlock::ToolResult { .. }))
}

fn git(repo: &Repo) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_remove("GIT_INDEX_FILE");
    cmd.arg("--git-dir")
        .arg(&repo.git_dir)
        .arg("--work-tree")
        .arg(&repo.work)
        .args([
            "--literal-pathspecs",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.quotepath=false",
            "-c",
            "advice.addEmbeddedRepo=false",
        ])
        .current_dir(&repo.work)
        .stdin(Stdio::null())
        .stderr(Stdio::piped());
    cmd
}

fn run(mut cmd: Command) -> anyhow::Result<Vec<u8>> {
    let out = cmd.output()?;
    if !out.status.success() {
        anyhow::bail!(
            "git failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

fn source_git(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn metadata(cwd: &Path) -> Option<Meta> {
    let cached = METAS.lock().expect("repo lock").get(cwd).cloned();
    if let Some(meta) = cached
        && cwd.ancestors().find(|dir| dir.join(".git").exists()) == Some(meta.work.as_path())
    {
        return Some(meta);
    }
    let work = std::fs::canonicalize(source_git(cwd, &["rev-parse", "--show-toplevel"])?).ok()?;
    let scope = cwd.strip_prefix(&work).ok()?.to_str()?.to_owned();
    let scope = if scope.is_empty() {
        ".".to_string()
    } else {
        scope
    };
    let common = PathBuf::from(source_git(
        cwd,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?);
    let exclude = PathBuf::from(source_git(
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
        ],
    )?);
    let meta = Meta {
        work,
        common,
        exclude,
        scope,
    };
    METAS
        .lock()
        .expect("repo lock")
        .insert(cwd.to_path_buf(), meta.clone());
    Some(meta)
}

fn open(cwd: &Path) -> Option<Repo> {
    let cwd = std::fs::canonicalize(cwd).ok()?;
    let home = gray_core::paths::user_home().and_then(|h| std::fs::canonicalize(h).ok());
    if cwd.parent().is_none() || home.as_deref() == Some(cwd.as_path()) {
        return None;
    }
    let Meta {
        work,
        common,
        exclude,
        scope,
    } = metadata(&cwd)?;
    use sha2::Digest;
    let key = sha2::Sha256::digest(work.to_string_lossy().as_bytes());
    let name: String = key[..8].iter().map(|b| format!("{b:02x}")).collect();
    let git_dir = gray_core::paths::gray_home()?.join("snapshot").join(name);
    let repo = Repo {
        work,
        git_dir,
        scope,
    };
    if !repo.git_dir.join("HEAD").exists() {
        std::fs::create_dir_all(&repo.git_dir).ok()?;
        let mut init = Command::new("git");
        init.arg("init")
            .arg("--quiet")
            .arg("--bare")
            .arg(&repo.git_dir)
            .stdin(Stdio::null())
            .stderr(Stdio::piped());
        run(init).ok()?;
        let alternates = repo.git_dir.join("objects/info/alternates");
        std::fs::write(
            alternates,
            format!("{}\n", common.join("objects").display()),
        )
        .ok()?;
    }
    let mut excludes = std::fs::read_to_string(&exclude).unwrap_or_default();
    let mut list = git(&repo);
    list.args(["ls-files", "-z", "--others", "--exclude-standard", "--"])
        .arg(&repo.scope);
    for path in run(list).ok()?.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(path);
        let big = std::fs::symlink_metadata(repo.work.join(path.as_ref()))
            .is_ok_and(|m| m.is_file() && m.len() > MAX_UNTRACKED_BYTES);
        if big {
            excludes.push_str(&format!(
                "\n/{}",
                path.replace(['*', '?', '[', '\\', '!', '#'], "?")
            ));
        }
    }
    let ours = repo.git_dir.join("info/exclude");
    if std::fs::read_to_string(&ours).ok().as_deref() != Some(excludes.as_str()) {
        std::fs::create_dir_all(repo.git_dir.join("info")).ok()?;
        std::fs::write(ours, excludes).ok()?;
    }
    Some(repo)
}

fn capture_in(repo: &Repo) -> anyhow::Result<String> {
    let mut add = git(repo);
    add.args(["add", "--all", "--"]).arg(&repo.scope);
    run(add)?;
    let mut tree = git(repo);
    tree.arg("write-tree");
    Ok(String::from_utf8_lossy(&run(tree)?).trim().to_string())
}

fn changed(repo: &Repo, from: &str, to: &str) -> anyhow::Result<Vec<String>> {
    let mut diff = git(repo);
    diff.args([
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        from,
        to,
        "--",
        &repo.scope,
    ]);
    run(diff)?
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| Ok(std::str::from_utf8(p)?.to_owned()))
        .collect()
}

const PATHS_PER_GIT: usize = 100;

fn restore(repo: &Repo, tree: &str, files: &[String]) -> anyhow::Result<()> {
    for file in files {
        if !repo.work.join(file).starts_with(&repo.work) || file.split('/').any(|part| part == "..")
        {
            anyhow::bail!("refusing to restore a path outside the worktree: {file}");
        }
    }
    let mut listed = BTreeSet::new();
    for chunk in files.chunks(PATHS_PER_GIT) {
        let mut probe = git(repo);
        probe
            .args(["ls-tree", "-z", "--full-tree", "--name-only", tree, "--"])
            .args(chunk);
        listed.extend(
            run(probe)?
                .split(|b| *b == 0)
                .filter(|p| !p.is_empty())
                .map(<[u8]>::to_vec),
        );
    }
    let (present, absent): (Vec<&String>, Vec<&String>) = files
        .iter()
        .partition(|file| listed.contains(file.as_bytes()));
    for file in absent {
        let target = repo.work.join(file);
        let holds_restored = || {
            let prefix = format!("{file}/");
            present.iter().any(|p| p.starts_with(&prefix))
        };
        match std::fs::remove_file(&target) {
            Err(e)
                if e.kind() != std::io::ErrorKind::NotFound
                    && !(target.is_dir() && holds_restored()) =>
            {
                return Err(e.into());
            }
            _ => {}
        }
    }
    for chunk in present.chunks(PATHS_PER_GIT) {
        let mut checkout = git(repo);
        checkout.args(["checkout", tree, "--"]).args(chunk);
        run(checkout)?;
    }
    Ok(())
}

pub(crate) struct Start {
    repo: Repo,
    tree: String,
    at: usize,
}

pub(crate) async fn begin(cwd: &Path, session: Option<&str>, at: usize) -> Option<Start> {
    UNDONE
        .lock()
        .expect("undo lock")
        .retain(|u| u.session.as_deref() != session);
    let cwd = cwd.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let repo = open(&cwd)?;
        match capture_in(&repo) {
            Ok(tree) => Some(Start { repo, tree, at }),
            Err(e) => {
                log::warn!("snapshot capture failed: {e}");
                None
            }
        }
    })
    .await
    .ok()
    .flatten()
}

pub(crate) async fn finish(
    start: Start,
    session: Option<&str>,
    messages: &[Message],
) -> Vec<String> {
    let Some(at) = (start.at..messages.len()).find(|&i| is_prompt(&messages[i])) else {
        return Vec::new();
    };
    let prompt = messages[at].text_content();
    let session = session.map(str::to_string);
    let files = tokio::task::spawn_blocking(move || {
        let end = capture_in(&start.repo)?;
        let files = changed(&start.repo, &start.tree, &end)?;
        anyhow::Ok((start, end, files))
    })
    .await;
    match files {
        Ok(Ok((start, end, files))) if !files.is_empty() => {
            let scope = Path::new(&start.repo.scope);
            let shown = files
                .iter()
                .map(|file| {
                    Path::new(file)
                        .strip_prefix(scope)
                        .unwrap_or(Path::new(file))
                })
                .map(|file| file.display().to_string())
                .collect();
            let turn = Turn {
                session: session.clone(),
                at,
                prompt,
                repo: start.repo,
                start: start.tree,
                end,
                files,
            };
            let to_anchor = turn.clone();
            let _ = tokio::task::spawn_blocking(move || anchor_refs(&to_anchor)).await;
            ensure_loaded(session.as_deref());
            {
                let mut all = TURNS.lock().expect("undo lock");
                all.retain(|t| !(t.session == turn.session && t.at == turn.at));
                all.push(turn);
            }
            persist_session(session.as_deref());
            return shown;
        }
        Ok(Err(e)) => log::warn!("snapshot capture failed: {e}"),
        _ => {}
    }
    Vec::new()
}

pub(crate) struct Undo {
    pub(crate) files: Vec<String>,
    pub(crate) error: Option<String>,
    pub(crate) replace_draft: Option<String>,
}

pub(crate) struct Touched {
    pub(crate) path: String,
    pub(crate) edited: bool,
}

fn belongs(turn: &Turn, session: Option<&str>, cut: usize) -> bool {
    turn.session.as_deref() == session && turn.at >= cut
}

fn matches(turn: &Turn, messages: &[Message]) -> bool {
    messages
        .get(turn.at)
        .is_some_and(|m| is_prompt(m) && m.text_content() == turn.prompt)
}

pub(crate) async fn touched(
    session: Option<&str>,
    cut: usize,
    messages: &[Message],
) -> anyhow::Result<Vec<Touched>> {
    ensure_loaded(session);
    let turns: Vec<Turn> = TURNS
        .lock()
        .expect("undo lock")
        .iter()
        .filter(|t| belongs(t, session, cut) && matches(t, messages))
        .cloned()
        .collect();
    tokio::task::spawn_blocking(move || {
        let mut out: Vec<Touched> = Vec::new();
        for (i, turn) in turns.iter().enumerate() {
            for file in &turn.files {
                if !out.iter().any(|t| t.path == *file) {
                    out.push(Touched {
                        path: file.clone(),
                        edited: false,
                    });
                }
            }
            let next = match turns.get(i + 1) {
                Some(next) => next.start.clone(),
                None => capture_in(&turn.repo)?,
            };
            let by_hand = changed(&turn.repo, &turn.end, &next)?;
            for file in out.iter_mut().filter(|t| by_hand.contains(&t.path)) {
                file.edited = true;
            }
        }
        Ok(out)
    })
    .await?
}

pub(crate) async fn undo(
    session: Option<&str>,
    cut: usize,
    messages: &[Message],
    only: Option<&[String]>,
    draft: &str,
) -> Undo {
    ensure_loaded(session);
    let turns: Vec<Turn> = {
        let mut all = TURNS.lock().expect("undo lock");
        let (mine, rest): (Vec<Turn>, Vec<Turn>) =
            all.drain(..).partition(|t| belongs(t, session, cut));
        *all = rest;
        mine.into_iter().filter(|t| matches(t, messages)).collect()
    };
    persist_session(session);
    let prompt = messages[cut].text_content();
    let replace = {
        let undone = UNDONE.lock().expect("undo lock");
        draft.trim().is_empty()
            || undone
                .iter()
                .rev()
                .find(|u| u.session.as_deref() == session)
                .is_some_and(|u| u.prompt == draft)
    };
    let wanted = |file: &String| only.is_none_or(|only| only.contains(file));
    let mut files: Vec<String> = Vec::new();
    for file in turns.iter().flat_map(|t| &t.files) {
        if wanted(file) && !files.contains(file) {
            files.push(file.clone());
        }
    }
    let mut before = None;
    let mut error = None;
    if !files.is_empty() {
        let mut work = turns.clone();
        for turn in &mut work {
            turn.files.retain(wanted);
        }
        let result = tokio::task::spawn_blocking(move || {
            let before = capture_in(&work[0].repo)?;
            let restored = work
                .iter()
                .rev()
                .try_for_each(|turn| restore(&turn.repo, &turn.start, &turn.files));
            anyhow::Ok((before, restored))
        })
        .await
        .map_err(anyhow::Error::from)
        .and_then(|r| r);
        match result {
            Ok((tree, restored)) => {
                before = Some(tree);
                error = restored.err().map(|e| e.to_string());
            }
            Err(e) => error = Some(e.to_string()),
        }
    }
    UNDONE.lock().expect("undo lock").push(Undone {
        session: session.map(str::to_string),
        at: cut,
        prompt: prompt.clone(),
        dropped: messages[cut..].to_vec(),
        turns,
        files: files.clone(),
        before,
    });
    Undo {
        files,
        error,
        replace_draft: replace.then_some(prompt),
    }
}

pub(crate) struct Redo {
    pub(crate) dropped: Vec<Message>,
    pub(crate) prompt: String,
    pub(crate) files: usize,
    pub(crate) error: Option<String>,
}

pub(crate) async fn redo(session: Option<&str>, len: usize) -> Option<Redo> {
    let undone = {
        let mut all = UNDONE.lock().expect("undo lock");
        let i = all
            .iter()
            .rposition(|u| u.session.as_deref() == session && u.at == len)?;
        all.remove(i)
    };
    let mut error = None;
    let mut files = 0;
    if let Some(before) = undone.before.clone() {
        let repo = undone.turns.first().map(|t| t.repo.clone());
        let back = undone.files.clone();
        let result = tokio::task::spawn_blocking(move || {
            let (mut done, mut failed) = (0, None);
            if let Some(repo) = repo {
                if restore(&repo, &before, &back).is_ok() {
                    return (back.len(), None);
                }
                for file in &back {
                    match restore(&repo, &before, std::slice::from_ref(file)) {
                        Ok(()) => done += 1,
                        Err(e) => failed = failed.or(Some(e.to_string())),
                    }
                }
            }
            (done, failed)
        })
        .await;
        match result {
            Ok((done, failed)) => {
                files = done;
                error = failed;
            }
            Err(e) => error = Some(e.to_string()),
        }
    }
    TURNS.lock().expect("undo lock").extend(undone.turns);
    persist_session(session);
    Some(Redo {
        dropped: undone.dropped,
        prompt: undone.prompt,
        files,
        error,
    })
}
