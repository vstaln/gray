use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use url::Url;

use crate::languages::Language;

pub const PATIENCE: Duration = Duration::from_secs(24);
const IDLE: Duration = Duration::from_secs(600);
const MOST: usize = 4;
const BIGGEST: u64 = 2_000_000;
const STOPPED: &str = "the language server stopped. Ask again to start it anew";

pub struct Server {
    language: &'static str,
    root: PathBuf,
    used: Instant,
    process: Child,
    input: Arc<Mutex<ChildStdin>>,
    news: Arc<News>,
    open: BTreeMap<PathBuf, (String, i64)>,
    last_id: i64,
    can: Value,
}

#[derive(Default)]
struct News {
    heard: Mutex<Heard>,
    bell: Condvar,
}

#[derive(Default)]
struct Heard {
    answers: HashMap<i64, Value>,
    wrong: HashMap<PathBuf, Vec<Value>>,
    versions: HashMap<PathBuf, i64>,
    working: HashSet<String>,
    busy_until: Option<Instant>,
    waits: bool,
    quiescent: bool,
    gone: bool,
}

impl Heard {
    fn busy_for(&mut self, millis: u64) {
        self.busy_until = Some(Instant::now() + Duration::from_millis(millis));
    }
}

pub fn path_of(uri: &str) -> PathBuf {
    let path = Url::parse(uri).ok().and_then(|url| url.to_file_path().ok());
    let path = path.unwrap_or_else(|| uri.into());
    match path.to_str() {
        Some(text) if cfg!(windows) && text.as_bytes().get(1) == Some(&b':') => {
            (text[..1].to_uppercase() + &text[1..]).into()
        }
        _ => path,
    }
}

pub fn uri_of(path: &Path) -> String {
    Url::from_file_path(path).map_or_else(|_| path.display().to_string(), Into::into)
}

pub fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    Ok(
        match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(plain) if cfg!(windows) => plain.into(),
            _ => path,
        },
    )
}

fn which(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|folder| {
            endings
                .iter()
                .map(move |end| folder.join(format!("{name}{end}")))
        })
        .find(|file| file.is_file())
}

fn send(input: &Mutex<ChildStdin>, mut said: Value) -> Result<(), String> {
    said["jsonrpc"] = "2.0".into();
    let body = said.to_string();
    let mut input = input.lock().unwrap();
    write!(input, "Content-Length: {}\r\n\r\n{body}", body.len())
        .and_then(|_| input.flush())
        .map_err(|_| STOPPED.into())
}

fn read(out: &mut impl BufRead) -> Option<Value> {
    let mut size = None;
    loop {
        let mut row = String::new();
        if out.read_line(&mut row).ok()? == 0 {
            return None;
        }
        let row = row.trim().to_ascii_lowercase();
        if let Some(length) = row.strip_prefix("content-length:") {
            size = length.trim().parse().ok();
        } else if row.is_empty() {
            break;
        }
    }
    let mut body = vec![0; size?];
    out.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

impl News {
    fn hear(&self, said: &mut Value, input: &Mutex<ChildStdin>) {
        let method = said["method"].as_str().unwrap_or("").to_string();
        if !method.is_empty() && said.get("id").is_some() {
            let asked = said["params"]["items"].as_array().map_or(0, Vec::len);
            let result = match method.as_str() {
                "workspace/configuration" => json!(vec![Value::Null; asked]),
                _ => Value::Null,
            };
            let _ = send(input, json!({"id": said["id"], "result": result}));
        }
        let mut heard = self.heard.lock().unwrap();
        let params = &mut said["params"];
        match method.as_str() {
            "textDocument/publishDiagnostics" => {
                let file = path_of(params["uri"].as_str().unwrap_or(""));
                let (told, shown) = (params["version"].as_i64(), heard.versions.get(&file));
                if told.is_none() || shown.is_none() || told == shown.copied() {
                    let rows = params["diagnostics"].as_array_mut().map(std::mem::take);
                    heard.wrong.insert(file, rows.unwrap_or_default());
                }
            }
            "$/progress" => {
                let token = params["token"].to_string();
                if params["value"]["kind"] == "end" {
                    heard.working.remove(&token);
                } else {
                    heard.working.insert(token);
                }
                heard.busy_for(400);
            }
            "experimental/serverStatus" => heard.quiescent = params["quiescent"] == true,
            "" => {
                if let Some(id) = said["id"].as_i64() {
                    heard.answers.insert(id, said.take());
                }
            }
            _ => {}
        }
        self.bell.notify_all();
    }

    fn wait(
        &self,
        until: Instant,
        ready: impl Fn(&Heard) -> bool,
    ) -> (MutexGuard<'_, Heard>, bool) {
        let mut heard = self.heard.lock().unwrap();
        loop {
            if heard.gone || ready(&heard) {
                return (heard, true);
            }
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                return (heard, false);
            };
            let nap = left.min(Duration::from_millis(100));
            heard = self.bell.wait_timeout(heard, nap).unwrap().0;
        }
    }
}

impl Server {
    fn start(language: &'static str, command: &[String], root: &Path) -> Result<Self, String> {
        let mut process = Command::new(&command[0])
            .args(&command[1..])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = Arc::new(Mutex::new(process.stdin.take().unwrap()));
        let mut out = BufReader::new(process.stdout.take().unwrap());
        let news = Arc::new(News::default());
        let (to, back) = (news.clone(), input.clone());
        std::thread::spawn(move || {
            while let Some(mut said) = read(&mut out) {
                to.hear(&mut said, &back);
            }
            to.heard.lock().unwrap().gone = true;
            to.bell.notify_all();
        });
        let mut server = Self {
            language,
            root: root.into(),
            used: Instant::now(),
            process,
            input,
            news,
            open: BTreeMap::new(),
            last_id: 0,
            can: Value::Null,
        };
        let uri = uri_of(root);
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let hello = json!({
            "processId": std::process::id(), "rootUri": uri,
            "workspaceFolders": [{"uri": uri, "name": name}],
            "capabilities": {
                "window": {"workDoneProgress": true},
                "workspace": {"configuration": true, "workspaceFolders": true, "symbol": {}},
                "textDocument": {
                    "synchronization": {"didSave": true}, "definition": {}, "references": {},
                    "publishDiagnostics": {"versionSupport": true},
                    "hover": {"contentFormat": ["plaintext", "markdown"]}},
                "experimental": {"serverStatusNotification": true}}
        });
        let mut said = server.ask("initialize", hello, Instant::now() + PATIENCE)?;
        server.can = said["capabilities"].take();
        server.tell("initialized", json!({}))?;
        let mut heard = server.news.heard.lock().unwrap();
        heard.waits = said["serverInfo"]["name"] == "rust-analyzer";
        heard.busy_for(1000);
        drop(heard);
        Ok(server)
    }

    pub fn tell(&self, method: &str, params: Value) -> Result<(), String> {
        send(&self.input, json!({"method": method, "params": params}))
    }

    pub fn ask(&mut self, method: &str, params: Value, until: Instant) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        send(
            &self.input,
            json!({"id": id, "method": method, "params": params}),
        )?;
        let (mut heard, _) = self
            .news
            .wait(until, |heard| heard.answers.contains_key(&id));
        let (said, gone) = (heard.answers.remove(&id), heard.gone);
        drop(heard);
        let Some(mut said) = said else {
            if gone {
                return Err(STOPPED.into());
            }
            self.tell("$/cancelRequest", json!({"id": id}))?;
            return Err(
                "the language server is still reading the project. Ask again in a moment".into(),
            );
        };
        if let Some(error) = said.get("error") {
            let error: String = error["message"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(300)
                .collect();
            return Err(format!("the language server said: {error}"));
        }
        Ok(said["result"].take())
    }

    pub fn hovers(&self) -> bool {
        !matches!(self.can["hoverProvider"], Value::Null | Value::Bool(false))
    }

    pub fn idle(&self) -> bool {
        self.open.is_empty()
    }

    pub fn settle(&self, until: Instant) -> bool {
        let ready = |heard: &Heard| {
            heard.working.is_empty()
                && heard.busy_until.is_none_or(|busy| Instant::now() >= busy)
                && (!heard.waits || heard.quiescent)
        };
        self.news.wait(until, ready).1
    }

    pub fn saved(&self, files: &[PathBuf]) -> Result<(), String> {
        for file in files {
            self.tell(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri_of(file)}}),
            )?;
        }
        self.news.heard.lock().unwrap().busy_for(600);
        Ok(())
    }

    pub fn wrong(&self, files: &[PathBuf], until: Instant) -> Vec<Option<Vec<Value>>> {
        let known = |heard: &Heard| files.iter().all(|file| heard.wrong.contains_key(file));
        let (heard, _) = self.news.wait(until, known);
        files
            .iter()
            .map(|file| heard.wrong.get(file).cloned())
            .collect()
    }

    pub fn show(&mut self, file: &Path, id: &str, again: bool) -> Result<String, String> {
        let name = file.display();
        let cant = |e: std::io::Error| format!("{name} can't be read: {e}");
        if fs::metadata(file).map_err(cant)?.len() > BIGGEST {
            return Err(format!("{name} is too large"));
        }
        let text = String::from_utf8_lossy(&fs::read(file).map_err(cant)?).into_owned();
        let old = self.open.get(file);
        if old.is_some_and(|(old, _)| *old == text && !again) {
            return Ok(text);
        }
        let version = old.map_or(1, |(_, version)| version + 1);
        self.open.insert(file.into(), (text.clone(), version));
        let mut heard = self.news.heard.lock().unwrap();
        heard.versions.insert(file.into(), version);
        heard.busy_for(400);
        if version > 1 {
            heard.wrong.remove(file);
        }
        drop(heard);
        let uri = uri_of(file);
        if version == 1 {
            let document = json!({"uri": uri, "languageId": id, "version": 1, "text": text});
            self.tell("textDocument/didOpen", json!({"textDocument": document}))?;
        } else {
            let change = json!({"textDocument": {"uri": uri, "version": version},
                                "contentChanges": [{"text": text}]});
            self.tell("textDocument/didChange", change)?;
        }
        Ok(text)
    }

    fn refresh(&mut self) -> Result<(), String> {
        for file in self.open.keys().cloned().collect::<Vec<_>>() {
            if file.is_file() {
                self.show(&file, "", false)?;
                continue;
            }
            self.open.remove(&file);
            let mut heard = self.news.heard.lock().unwrap();
            heard.wrong.remove(&file);
            heard.versions.remove(&file);
            drop(heard);
            self.tell(
                "textDocument/didClose",
                json!({"textDocument": {"uri": uri_of(&file)}}),
            )?;
        }
        Ok(())
    }

    fn gone(&mut self) -> bool {
        self.news.heard.lock().unwrap().gone || !matches!(self.process.try_wait(), Ok(None))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let until = Instant::now() + Duration::from_secs(1);
        if !self.gone() && self.ask("shutdown", Value::Null, until).is_ok() {
            let _ = self.tell("exit", Value::Null);
            while Instant::now() < until + Duration::from_secs(1) && !self.gone() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[derive(Default)]
pub struct Servers(Vec<Server>);

impl Servers {
    pub fn rest(&mut self) {
        self.0
            .retain_mut(|one| !one.gone() && one.used.elapsed() < IDLE);
    }

    pub fn stop(&mut self) {
        self.0.clear();
    }

    pub fn of(&mut self, language: &'static Language, root: &Path) -> Result<&mut Server, String> {
        let same = |one: &Server| one.language == language.name && one.root == root;
        if let Some(at) = self.0.iter().position(same) {
            if !self.0[at].gone() && self.0[at].refresh().is_ok() {
                self.0[at].used = Instant::now();
                return Ok(&mut self.0[at]);
            }
            self.0.remove(at);
        }
        let hint = format!(
            "The user can get one with: {}. Ask them before installing it",
            language.hint
        );
        let found = language
            .servers
            .iter()
            .find_map(|one| Some((which(one[0])?, one)));
        let Some((file, one)) = found else {
            let names: Vec<_> = language.servers.iter().map(|one| one[0]).collect();
            let (name, names) = (language.name, names.join(" or "));
            return Err(format!(
                "{name} needs {names}, which is not installed. {hint}"
            ));
        };
        if self.0.len() >= MOST {
            self.0.sort_by_key(|one| one.used);
            self.0.remove(0);
        }
        let words = one[1..].iter().map(|word| word.to_string());
        let command: Vec<_> = [file.display().to_string()]
            .into_iter()
            .chain(words)
            .collect();
        let started =
            Server::start(language.name, &command, root).map_err(|e| match e.as_str() {
                STOPPED => format!("{} is there but does not start. {hint}", one[0]),
                _ => e,
            })?;
        self.0.push(started);
        Ok(self.0.last_mut().unwrap())
    }
}

pub fn why(e: std::io::Error, name: &str) -> String {
    match e.kind() {
        ErrorKind::NotFound => format!("there is no file {name}"),
        _ => format!("{name} can't be read: {e}"),
    }
}
