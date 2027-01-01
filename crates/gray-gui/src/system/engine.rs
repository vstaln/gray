use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};

use crate::system::link::Link;
use crate::system::remote;

pub enum EngineMsg {
    Row(Value),
    Died(String),
    Link(Option<String>),
}

pub struct Engine {
    stdin: Option<ChildStdin>,
    child: Option<Child>,
    next_req: u64,
    link: Option<Link>,
    near: bool,
}

pub const LASTING: &str = "lasting_chats";

pub fn lasting() -> bool {
    cfg!(unix) && crate::config::basics::on(LASTING, true)
}

pub fn binary() -> String {
    if let Ok(chosen) = std::env::var("GRAY_GUI_GRAY_BIN") {
        return chosen;
    }
    let beside = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(format!("gray{}", std::env::consts::EXE_SUFFIX)))
        .filter(|gray| gray.is_file());
    beside.map_or_else(|| "gray".into(), |gray| gray.to_string_lossy().into_owned())
}

fn command(cwd: &Path, args: &[&str]) -> Command {
    let mut cmd = crate::command(binary());
    cmd.arg("--stdio")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    cmd
}

fn started(cwd: &Path, e: std::io::Error) -> String {
    if !cwd.is_dir() {
        return format!("{} no longer exists", cwd.display());
    }
    match e.kind() {
        std::io::ErrorKind::NotFound => "Gray is not installed or not on your PATH".into(),
        _ => format!("Gray did not start: {e}"),
    }
}

fn parse(line: &str) -> Option<Result<Value, String>> {
    let row: Value = serde_json::from_str(line.trim()).ok()?;
    if row["protocol"] == 2 {
        return Some(Ok(row));
    }
    Some(Err(
        "The app and the gray command are different versions. Update both, then restart.".into(),
    ))
}

type Answers = Result<(Value, Vec<Value>), String>;

pub fn query(cwd: &Path, requests: &[Value]) -> Answers {
    ask(cwd, &["--bare"], requests)
}

pub fn query_with_plugins(cwd: &Path, requests: &[Value]) -> Answers {
    ask(cwd, &[], requests)
}

fn ask(cwd: &Path, args: &[&str], requests: &[Value]) -> Answers {
    let far = json!({"plugins": args.is_empty(), "requests": requests});
    if let Some(said) = remote::look(cwd, "query", far) {
        let mut said = said.map_err(|p| p.text)?;
        let answers = said["answers"].as_array().cloned().unwrap_or_default();
        return Ok((said["hello"].take(), answers));
    }
    let mut child = command(cwd, args)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| started(cwd, e))?;
    let mut answers = Vec::new();
    let mut hello = Value::Null;
    let mut failure = None;
    if let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) {
        for (id, request) in requests.iter().enumerate() {
            let mut request = request.clone();
            request["id"] = json!(id);
            let _ = writeln!(stdin, "{request}");
        }
        let _ = stdin.flush();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            match parse(&line) {
                Some(Ok(row)) if row["type"] == "hello" => hello = row,
                Some(Ok(row)) if row["type"] == "result" => answers.push(row),
                Some(Err(e)) => failure = Some(e),
                _ => {}
            }
            if failure.is_some() || (!hello.is_null() && answers.len() == requests.len()) {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    match failure {
        Some(e) => Err(e),
        None if hello.is_null() || answers.len() < requests.len() => {
            Err("Gray stopped before it answered".into())
        }
        None => Ok((hello, answers)),
    }
}

impl Engine {
    fn linked(link: Link, near: bool) -> Self {
        Self {
            stdin: None,
            child: None,
            next_req: 1,
            link: Some(link),
            near,
        }
    }

    pub fn open(cwd: &Path, session: Option<&str>) -> Result<(Self, Receiver<EngineMsg>), String> {
        if remote::far(cwd) || !lasting() {
            return Self::spawn(cwd, session);
        }
        if !cwd.is_dir() {
            return Err(format!("{} no longer exists", cwd.display()));
        }
        let (link, rx) = Link::near(cwd, session);
        Ok((Self::linked(link, true), rx))
    }

    pub fn near(&self) -> bool {
        self.near
    }

    pub fn settled(&self) -> bool {
        self.link.as_ref().is_some_and(Link::settled)
    }

    pub fn renew(&self) -> bool {
        match self
            .link
            .as_ref()
            .filter(|link| self.near && link.settled())
        {
            Some(link) => {
                link.renew();
                true
            }
            None => false,
        }
    }

    pub fn spawn(cwd: &Path, session: Option<&str>) -> Result<(Self, Receiver<EngineMsg>), String> {
        if let Some((link, rx)) = Link::open(cwd, session) {
            return Ok((Self::linked(link, false), rx));
        }
        let args: Vec<&str> = session.map(|s| vec!["--session", s]).unwrap_or_default();
        let mut child = command(cwd, &args)
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| started(cwd, e))?;
        let (tx, rx) = unbounded();
        let tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = tail.clone();
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let line = line.trim_start_matches(['⬢', '✗', '└', ' ']).trim_end();
                    if let Ok(mut last) = tail.lock()
                        && !line.is_empty()
                    {
                        let mut kept: Vec<&str> = last.lines().chain([line]).collect();
                        kept.drain(..kept.len().saturating_sub(3));
                        *last = kept.join("\n");
                    }
                }
            });
        }
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || pump(stdout, tx, tail));
        }
        Ok((
            Self {
                stdin: child.stdin.take(),
                child: Some(child),
                next_req: 1,
                link: None,
                near: false,
            },
            rx,
        ))
    }

    pub fn request(&mut self, mut row: Value) -> u64 {
        let id = self.next_req;
        self.next_req += 1;
        row["id"] = json!(id);
        if let Some(link) = &self.link {
            link.send(row);
            return id;
        }
        if let Some(stdin) = &mut self.stdin {
            let _ = writeln!(stdin, "{row}").and_then(|_| stdin.flush());
        }
        id
    }

    pub fn again(&self) {
        if let Some(link) = &self.link {
            link.again();
        }
    }

    pub fn hurry(&self) {
        if let Some(link) = &self.link {
            link.hurry();
        }
    }

    pub fn end(mut self) {
        if let Some(link) = self.link.take() {
            if self.near {
                link.end();
            }
            return;
        }
        self.request(json!({"type": "shutdown"}));
        self.stdin = None;
        let Some(mut child) = self.child.take() else {
            return;
        };
        thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = thread::Builder::new()
                .name("engine-reap".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
    }
}

fn pump(stdout: impl Read, tx: Sender<EngineMsg>, tail: Arc<Mutex<String>>) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let sent = match parse(&line) {
            Some(Ok(row)) => tx.send_blocking(EngineMsg::Row(row)),
            Some(Err(e)) => {
                let _ = tx.send_blocking(EngineMsg::Died(e));
                return;
            }
            None => Ok(()),
        };
        if sent.is_err() {
            return;
        }
    }
    thread::sleep(Duration::from_millis(50));
    let reason = tail
        .lock()
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    let _ = tx.send_blocking(EngineMsg::Died(reason));
}
