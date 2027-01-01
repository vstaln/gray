use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::chat::model::text_of;
use crate::system::b64;
use crate::system::mend::fingerprint;

pub const NOT_YET: &str = "This does not work yet for chats on another machine.";
pub const HERE: &str = "this machine";
const SPEAKS: u64 = 1;
pub static OFF: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
const GREETING: Duration = Duration::from_secs(20);
const ANSWER: Duration = Duration::from_secs(90);
#[cfg(unix)]
const LONGEST_SOCKET: usize = 104;
const SPARE: usize = 3;
const TRIES: usize = 4;
const PAUSE: Duration = Duration::from_secs(2);
const CHUNK: usize = 512 * 1024;
const LARGEST: u64 = 200_000_000;
const UNKNOWN: &str = "does not know the request";
const NOWHERE: &str = " no longer exists";

pub fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn split(path: &Path) -> Option<(String, PathBuf)> {
    let text = path.to_str()?.strip_prefix("ssh:")?;
    let text = text.trim_start_matches('/');
    let (machine, rest) = text.split_once('/').unwrap_or((text, ""));
    proper(machine).then(|| (machine.to_string(), PathBuf::from(format!("/{rest}"))))
}

pub fn machine(path: &Path) -> Option<String> {
    split(path).map(|(machine, _)| machine)
}

pub fn far(path: &Path) -> bool {
    path.starts_with("ssh:")
}

pub fn join(machine: &str, path: &str) -> PathBuf {
    format!("ssh://{machine}/{}", path.trim_start_matches('/')).into()
}

pub fn placed(cwd: &Path, path: PathBuf) -> PathBuf {
    match split(cwd).zip(path.to_str()) {
        Some(((machine, _), text)) if !far(&path) => join(&machine, text),
        _ => path,
    }
}

pub fn proper(machine: &str) -> bool {
    let letters = |c: char| c.is_ascii_alphanumeric() || "._-@:%[]+".contains(c);
    !machine.is_empty()
        && machine.chars().all(letters)
        && machine
            .split('@')
            .all(|part| !part.is_empty() && !part.starts_with('-'))
}

pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[derive(Clone, PartialEq, Eq)]
pub enum Cure {
    Trust(String),
    Password,
    SignIn(String),
    Install,
    Share,
    Skip,
}

pub struct Problem {
    pub text: String,
    pub lasting: bool,
    pub cure: Option<Cure>,
}

impl Problem {
    fn cured(self, cure: Cure) -> Self {
        Self {
            cure: Some(cure),
            ..self
        }
    }
}

pub struct Line {
    pub greeting: Value,
    machine: String,
    child: Child,
    feed: Sender<String>,
    lines: Receiver<String>,
}

impl Drop for Line {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn sharing() -> Option<String> {
    static PLACE: OnceLock<Option<String>> = OnceLock::new();
    PLACE.get_or_init(place).clone()
}

#[cfg(unix)]
fn place() -> Option<String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let around = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("gray-ssh"));
    let short = |dir: &PathBuf| dir.as_os_str().len() + 58 < LONGEST_SOCKET;
    [Some(crate::data_dir().join("ssh")), around]
        .into_iter()
        .flatten()
        .filter(short)
        .find_map(|dir| {
            let mut made = std::fs::DirBuilder::new();
            made.recursive(true).mode(0o700).create(&dir).ok()?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
            let dir = dir.to_str()?.replace('%', "%%");
            (!dir.contains([' ', '"'])).then(|| format!("ControlPath={dir}/%C"))
        })
}

#[cfg(not(unix))]
fn place() -> Option<String> {
    None
}

pub fn ssh(machine: &str) -> Command {
    let mut ssh = crate::command("ssh");
    ssh.arg("-T");
    for option in [
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "ServerAliveInterval=5",
        "ServerAliveCountMax=3",
        "ConnectTimeout=10",
        "ClearAllForwardings=yes",
    ] {
        ssh.args(["-o", option]);
    }
    if let Some(path) = sharing() {
        ssh.args(["-o", "ControlMaster=auto", "-o", "ControlPersist=60"]);
        ssh.args(["-o", &path]);
    }
    ssh.args(["--", machine]);
    ssh
}

pub fn hang_up(machine: &str) {
    if machine == HERE {
        return;
    }
    let Some(path) = sharing() else { return };
    let _ = crate::command("ssh")
        .args(["-o", &path, "-O", "exit", "--", machine])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn shell(cwd: &Path) -> Option<Vec<String>> {
    let (machine, path) = split(cwd)?;
    let mut args = vec!["-t".to_string()];
    if let Some(path) = sharing() {
        args.extend(["-o".into(), path]);
    }
    let inside = format!(
        "cd {} && exec \"${{SHELL:-/bin/sh}}\" -l",
        quote(path.to_str()?)
    );
    let run = format!("exec sh -c {}", quote(&inside));
    args.extend(["--".into(), machine, run]);
    Some(args)
}

fn attach() -> String {
    let find = "PATH=\"$PATH:$HOME/.local/bin:$HOME/.cargo/bin\"; export PATH; \
        command -v gray >/dev/null 2>&1 || exit 127; exec gray serve attach";
    let logged_in = format!("exec sh -c {}", quote(find));
    let outer = format!("exec \"${{SHELL:-/bin/sh}}\" -lc {}", quote(&logged_in));
    format!("sh -c {}", quote(&outer))
}

fn problem(machine: &str, said: &str, ended: Option<ExitStatus>) -> Problem {
    let lasting = |text: String| Problem {
        text,
        lasting: true,
        cure: None,
    };
    let passing = |text: String| Problem {
        text,
        lasting: false,
        cure: None,
    };
    let last = said.lines().last().unwrap_or_default();
    if said.contains("IDENTIFICATION HAS CHANGED") {
        return lasting(format!(
            "The host key of {machine} has changed. If you did not expect that, do not connect. If you did, run ssh {machine} in a terminal and follow what it says."
        ));
    }
    if said.contains("Host key verification failed") {
        let Some(print) = fingerprint(machine) else {
            return lasting(format!(
                "This machine does not know {machine} yet. Run ssh {machine} once in a terminal, check its key and accept it."
            ));
        };
        return lasting(format!(
            "This machine has not connected to {machine} before. Its key is {print}. Continue only if {machine} is yours."
        ))
        .cured(Cure::Trust(print));
    }
    if said.contains("Permission denied") {
        return lasting(format!(
            "{machine} did not accept your SSH key. Sign in once with its password and Gray adds your key there. If your key has a passphrase, unlock it with ssh-add instead."
        ))
        .cured(Cure::Password);
    }
    if said.contains("Could not resolve hostname") {
        return passing(format!("No machine named {machine} was found."));
    }
    match ended.and_then(|s| s.code()) {
        Some(255) | None => passing(match last {
            "" => format!("{machine} did not answer."),
            last => {
                let why = last.rsplit(": ").next().unwrap_or(last);
                format!(
                    "{machine} cannot be reached. {}.",
                    why.trim_end_matches('.')
                )
            }
        }),
        Some(127) => {
            lasting(format!("Gray is not installed on {machine} yet.")).cured(Cure::Install)
        }
        _ => lasting(match last {
            "" => old(machine),
            last => format!("{} It said: {last}", old(machine)),
        })
        .cured(Cure::Install),
    }
}

fn old(machine: &str) -> String {
    format!("Gray on {machine} is too old or did not start.")
}

impl Line {
    pub fn open(machine: &str) -> Result<Self, Problem> {
        let failed = |text: String| Problem {
            text,
            lasting: true,
            cure: None,
        };
        let here = machine == HERE;
        if !here && !proper(machine) {
            return Err(failed(format!("{machine} is not a machine name.")));
        }
        if lock(&OFF).contains(machine) {
            return Err(failed(format!("{machine} is not running.")));
        }
        let mut command = match here {
            true => {
                let mut gray = crate::command(crate::system::engine::binary());
                gray.args(["serve", "attach"]);
                gray
            }
            false => {
                let mut ssh = ssh(machine);
                ssh.arg(attach());
                ssh
            }
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound if here => {
                    failed("Gray is not installed or not on your PATH".into())
                }
                std::io::ErrorKind::NotFound => {
                    failed("ssh is not installed on this machine.".into())
                }
                _ => failed(format!("ssh did not start: {e}")),
            })?;
        let (feed, fed) = channel::<String>();
        if let Some(mut stdin) = child.stdin.take() {
            thread::spawn(move || {
                for row in fed {
                    if writeln!(stdin, "{row}")
                        .and_then(|_| stdin.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        let (say, lines) = channel();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if say.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        let said = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let said = said.clone();
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut said = lock(&said);
                    if said.len() < 16_000 && !line.trim().is_empty() {
                        said.push_str(line.trim());
                        said.push('\n');
                    }
                }
            });
        }
        let mut line = Self {
            greeting: Value::Null,
            machine: machine.to_string(),
            child,
            feed,
            lines,
        };
        let until = Instant::now() + GREETING;
        loop {
            match line
                .lines
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(text) => {
                    let row: Value = serde_json::from_str(&text).unwrap_or_default();
                    if row["type"] == "serve" {
                        line.greeting = row;
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    drop(line);
                    hang_up(machine);
                    return Err(Problem {
                        text: format!("{machine} did not answer."),
                        lasting: false,
                        cure: None,
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let ended = line.ended();
                    let said = lock(&said).clone();
                    return Err(problem(machine, &said, ended));
                }
            }
        }
        if line.greeting["serve"] != SPEAKS {
            return Err(failed(format!(
                "Gray on {machine} and this window are different versions. Update both."
            )));
        }
        if here && line.greeting["near"] != true {
            return Err(failed(
                "An older Gray is still keeping chats running in the background. Wait for them to finish, then try again.".into(),
            ));
        }
        Ok(line)
    }

    fn ended(&mut self) -> Option<ExitStatus> {
        for _ in 0..50 {
            if let Ok(Some(status)) = self.child.try_wait() {
                thread::sleep(Duration::from_millis(50));
                return Some(status);
            }
            thread::sleep(Duration::from_millis(20));
        }
        None
    }

    pub fn feed(&self) -> Sender<String> {
        self.feed.clone()
    }

    pub fn process(&self) -> u32 {
        self.child.id()
    }

    pub fn hear(&self) -> Option<Value> {
        self.lines
            .recv()
            .ok()
            .map(|line| serde_json::from_str(&line).unwrap_or_default())
    }

    pub fn hear_within(&self, limit: Duration) -> Result<Value, RecvTimeoutError> {
        let line = self.lines.recv_timeout(limit)?;
        Ok(serde_json::from_str(&line).unwrap_or_default())
    }

    fn ask(&self, asked: &Value) -> Option<Value> {
        self.feed.send(asked.to_string()).ok()?;
        self.hear_within(ANSWER).ok()
    }
}

fn spare() -> &'static Mutex<HashMap<String, Vec<Line>>> {
    static SPARES: OnceLock<Mutex<HashMap<String, Vec<Line>>>> = OnceLock::new();
    SPARES.get_or_init(Mutex::default)
}

pub fn forget(machine: &str) {
    let lines = lock(spare()).remove(machine);
    drop(lines);
}

fn kept(machine: &str) -> Option<Line> {
    let mut spares = lock(spare());
    let lines = spares.get_mut(machine)?;
    while let Some(mut line) = lines.pop() {
        if matches!(line.child.try_wait(), Ok(None)) {
            return Some(line);
        }
    }
    None
}

pub fn ask_once(machine: &str, mut asked: Value) -> Result<Value, Problem> {
    asked["once"] = json!(token());
    ask(machine, &asked)
}

pub fn ask(machine: &str, asked: &Value) -> Result<Value, Problem> {
    let once = asked["once"].is_string();
    let lost = || Problem {
        text: match once {
            true => format!(
                "Lost the connection to {machine} before it answered. Check there before you try again."
            ),
            false => format!("Lost the connection to {machine}."),
        },
        lasting: false,
        cure: None,
    };
    let old = kept(machine);
    let mut left = match (once, &old) {
        (true, _) => TRIES,
        (false, Some(_)) => 1,
        (false, None) => 0,
    };
    let mut line = match old {
        Some(line) => line,
        None => Line::open(machine)?,
    };
    let mut answer = loop {
        if let Some(answer) = line.ask(asked) {
            break answer;
        }
        let env_id = line.greeting["env_id"].take();
        let boot = line.greeting["boot"].take();
        line = loop {
            if left == 0 {
                return Err(lost());
            }
            left -= 1;
            match Line::open(machine) {
                Ok(new)
                    if !env_id.is_null()
                        && !new.greeting["env_id"].is_null()
                        && new.greeting["env_id"] != env_id =>
                {
                    return Err(Problem {
                        text: format!("The computer at {machine} changed identity."),
                        lasting: true,
                        cure: None,
                    });
                }
                Ok(new) if once && new.greeting["boot"] != boot => return Err(lost()),
                Ok(new) => break new,
                Err(problem) if !once => return Err(problem),
                Err(_) => thread::sleep(PAUSE),
            }
        };
    };
    {
        let mut spares = lock(spare());
        let lines = spares.entry(line.machine.clone()).or_default();
        if lines.len() < SPARE {
            lines.push(line);
        }
    }
    match answer["ok"] == true {
        true => Ok(answer),
        false => Err(Problem {
            text: match answer["error"].take() {
                Value::String(text) if text.contains(UNKNOWN) || text.starts_with(NOWHERE) => {
                    format!("Gray on {machine} is too old for this. Update it there.")
                }
                Value::String(text) => text,
                _ => format!("{machine} did not answer."),
            },
            lasting: true,
            cure: None,
        }),
    }
}

pub fn look(cwd: &Path, op: &str, mut asked: Value) -> Option<Result<Value, Problem>> {
    let (machine, path) = split(cwd)?;
    asked["op"] = json!(op);
    asked["cwd"] = json!(path);
    Some(ask(&machine, &asked))
}

pub fn held() -> Vec<(String, PathBuf)> {
    if !crate::config::prefs::gray_home()
        .join("serve")
        .join("socket")
        .exists()
    {
        return Vec::new();
    }
    let Ok(said) = ask(HERE, &json!({"op": "held"})) else {
        return Vec::new();
    };
    let rows = said["held"].as_array().into_iter().flatten();
    rows.filter_map(|r| Some((r["session"].as_str()?.into(), r["cwd"].as_str()?.into())))
        .collect()
}

type About = (Option<String>, Option<PathBuf>);

fn known() -> &'static Mutex<HashMap<PathBuf, About>> {
    static KNOWN: OnceLock<Mutex<HashMap<PathBuf, About>>> = OnceLock::new();
    KNOWN.get_or_init(Mutex::default)
}

pub fn diff(cwd: &Path, from: Option<&str>) -> String {
    let Some(Ok(said)) = look(cwd, "diff", json!({"from": from})) else {
        return String::new();
    };
    let machine = split(cwd).map(|(m, _)| m).unwrap_or_default();
    let about = (
        said["branch"].as_str().map(str::to_string),
        said["top"].as_str().map(|top| join(&machine, top)),
    );
    lock(known()).insert(cwd.to_path_buf(), about);
    said["diff"].as_str().unwrap_or_default().to_string()
}

pub fn branch(cwd: &Path) -> Option<String> {
    lock(known()).get(cwd)?.0.clone()
}

pub fn top(cwd: &Path) -> Option<PathBuf> {
    lock(known()).get(cwd)?.1.clone()
}

pub fn tree(cwd: &Path) -> Option<String> {
    let said = look(cwd, "tree", json!({}))?.ok()?;
    said["tree"].as_str().map(str::to_string)
}

pub fn names(cwd: &Path) -> Vec<String> {
    let said = match look(cwd, "names", json!({})) {
        Some(Ok(said)) => said,
        _ => return Vec::new(),
    };
    let names = said["names"].as_array().into_iter().flatten();
    names.filter_map(|n| Some(n.as_str()?.into())).collect()
}

fn drawn() -> &'static Mutex<HashMap<PathBuf, PathBuf>> {
    static DRAWN: OnceLock<Mutex<HashMap<PathBuf, PathBuf>>> = OnceLock::new();
    DRAWN.get_or_init(Mutex::default)
}

pub fn picture(path: &Path) -> Option<PathBuf> {
    match far(path) {
        true => lock(drawn()).get(path).cloned(),
        false => Some(path.to_path_buf()),
    }
}

pub fn keep_picture(path: &Path, data: &str) -> Option<()> {
    let bytes = b64::decode(data)?;
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let dir = crate::code::git::scratch().join("pictures");
    std::fs::create_dir_all(&dir).ok()?;
    let kind = path.extension()?.to_str()?;
    let kept = dir.join(format!("{:x}.{kind}", hasher.finish()));
    std::fs::write(&kept, bytes).ok()?;
    lock(drawn()).insert(path.to_path_buf(), kept);
    Some(())
}

pub fn fetch_picture(cwd: &Path, path: &Path) -> Option<()> {
    let (_, inner) = split(path)?;
    let said = look(cwd, "read", json!({"path": inner}))?.ok()?;
    keep_picture(path, said["picture"].as_str()?)
}

fn portable(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let odd = |c: char| c.is_control() || c.is_whitespace() || "/\\".contains(c);
    let name: String = name.chars().map(|c| if odd(c) { '-' } else { c }).collect();
    let long = name.chars().count().saturating_sub(48);
    let name: String = name.chars().skip(long).collect();
    match name.trim_start_matches('.') {
        "" => "file".into(),
        name => name.to_string(),
    }
}

pub fn put(machine: &str, path: &Path) -> Result<PathBuf, String> {
    let unread = |e: std::io::Error| format!("It could not be read: {e}.");
    let mut file = std::fs::File::open(path).map_err(unread)?;
    if file.metadata().map_err(unread)?.len() > LARGEST {
        return Err("It is larger than 200 MB.".into());
    }
    let (key, name) = (token(), portable(path));
    let (mut at, mut there) = (0, String::new());
    loop {
        let mut bytes = Vec::with_capacity(CHUNK);
        let read = (&mut file).take(CHUNK as u64).read_to_end(&mut bytes);
        read.map_err(unread)?;
        if bytes.is_empty() && at > 0 {
            break;
        }
        let data = b64::encode(&bytes);
        let row = json!({"op": "put", "key": key, "name": name, "at": at, "data": data});
        let mut said = ask(machine, &row);
        for _ in 0..TRIES {
            if said.as_ref().map_or_else(|p| p.lasting, |_| true) {
                break;
            }
            thread::sleep(PAUSE);
            said = ask(machine, &row);
        }
        there = text_of(&said.map_err(|problem| problem.text)?, "path");
        at += bytes.len();
        if bytes.len() < CHUNK {
            break;
        }
    }
    let there = join(machine, &there);
    lock(drawn()).insert(there.clone(), path.to_path_buf());
    Ok(there)
}

pub fn token() -> String {
    let random = || RandomState::new().hash_one(Instant::now());
    format!("{:016x}{:016x}", random(), random())
}

pub fn configured() -> Vec<String> {
    let home = crate::app::home().join(".ssh");
    let mut found = Vec::new();
    hosts(&home, &home.join("config"), 0, &mut found);
    found
}

fn hosts(ssh: &Path, file: &Path, depth: usize, found: &mut Vec<String>) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut block = found.len();
    for line in text.lines() {
        let mut words = line.split([' ', '\t', '=']).filter(|w| !w.is_empty());
        let key = words.next().unwrap_or_default().to_lowercase();
        if ["host", "match", "include"].contains(&key.as_str()) {
            block = found.len();
        }
        for word in words.map(|w| w.trim_matches('"')) {
            if key == "host" && proper(word) && !found.iter().any(|f| f == word) {
                found.push(word.to_string());
            }
            if key == "hostname" && !word.contains('%') {
                found.truncate(block + 1);
            }
            if key == "include" && depth < 4 {
                let path = match word.strip_prefix("~/") {
                    Some(rest) => crate::app::home().join(rest),
                    None => ssh.join(word),
                };
                match path.to_str().and_then(|p| p.strip_suffix("/*")) {
                    Some(dir) => {
                        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
                        let mut files: Vec<PathBuf> = entries.map(|e| e.path()).collect();
                        files.sort();
                        files.iter().for_each(|f| hosts(ssh, f, depth + 1, found));
                    }
                    None => hosts(ssh, &path, depth + 1, found),
                }
            }
        }
    }
}
