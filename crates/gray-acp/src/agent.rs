use std::collections::HashSet;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::http::{read_request, write_json};
use crate::relay::client_gone;

const HEADER_GRACE: Duration = Duration::from_secs(20);
const KEEPALIVE: Duration = Duration::from_secs(15);
const PEER_POLL: Duration = Duration::from_millis(100);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);
const MAX_BODY: usize = 256 << 20;
const MAX_OUTPUT: usize = 60_000;
const MAX_IMAGE: u64 = 3_750_000;

static STOPPING: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

pub struct Failure {
    pub status: Option<u16>,
    pub quota: bool,
    pub message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            status: None,
            quota: false,
            message,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct StepUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
}

impl StepUsage {
    fn wire(&self) -> Value {
        json!({
            "input_tokens": self.input,
            "output_tokens": self.output,
            "total_tokens": self.input + self.output,
            "input_tokens_details": {
                "cached_tokens": self.cache_read,
                "cache_creation_tokens": self.cache_write,
            },
            "output_tokens_details": {"reasoning_tokens": self.reasoning},
        })
    }
}

enum Frame {
    Event(Value),
    Done(Result<Option<StepUsage>, Failure>),
}

pub struct Turn {
    pub body: Value,
    pub session: Option<String>,
    isolated: bool,
    out: Sender<Frame>,
    cancel: Arc<AtomicBool>,
    started_tools: HashSet<String>,
    usage: Option<StepUsage>,
    images: Vec<Value>,
    produced: bool,
}

pub type RunTurn = Arc<dyn Fn(&mut Turn) -> Result<(), Failure> + Send + Sync>;

impl Turn {
    pub fn input(&self) -> &[Value] {
        self.body["input"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn instructions(&self) -> &str {
        self.body["instructions"].as_str().unwrap_or("")
    }

    pub fn effort(&self) -> Option<&str> {
        self.body["reasoning"]["effort"].as_str()
    }

    pub fn offers(&self, tool: &str) -> bool {
        self.body["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == tool))
    }

    pub fn toolless(&self) -> bool {
        self.isolated || self.body["tools"].as_array().is_none_or(Vec::is_empty)
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst) || STOPPING.load(Ordering::SeqCst)
    }

    pub fn produced(&self) -> bool {
        self.produced
    }

    fn emit(&mut self, event: Value) {
        self.produced = true;
        let _ = self.out.send(Frame::Event(event));
    }

    pub fn text(&mut self, delta: &str) {
        self.emit(json!({"type": "response.output_text.delta", "delta": delta}));
    }

    pub fn thinking(&mut self, delta: &str) {
        self.emit(json!({"type": "response.reasoning_text.delta", "delta": delta}));
    }

    pub fn tool_started(&mut self, id: &str, name: &str, args: &Value) {
        if self.started_tools.insert(id.to_string()) {
            self.emit(json!({
                "type": "gray.tool_draft", "call_id": id, "name": name, "delta": args.to_string(),
            }));
        }
    }

    pub fn tool_ran(&mut self, id: &str, name: &str, args: &Value, output: &str, is_error: bool) {
        self.started_tools.remove(id);
        let usage = self.usage.take().map(|usage| usage.wire());
        let images = std::mem::take(&mut self.images);
        let shown = match args["path"].as_str() {
            Some(path) if output.is_empty() && !images.is_empty() => format!("Shown: {path}"),
            _ => String::new(),
        };
        let output = if shown.is_empty() { output } else { &shown };
        self.emit(json!({
            "type": "gray.tool_run",
            "call_id": id,
            "name": name,
            "arguments": args,
            "output": clip(output, MAX_OUTPUT),
            "is_error": is_error,
            "images": images,
            "usage": usage,
        }));
    }

    pub fn tool_image(&mut self, media_type: &str, data: &str) {
        self.images
            .push(json!({"media_type": media_type, "data": data}));
    }

    pub fn tool_image_file(&mut self, path: &Path) {
        let kind = path.extension().and_then(|kind| kind.to_str());
        let media_type = match kind.map(str::to_ascii_lowercase).as_deref() {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            _ => return,
        };
        let fits = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_IMAGE);
        if let Some(bytes) = fits.then(|| std::fs::read(path).ok()).flatten() {
            self.tool_image(media_type, &BASE64.encode(bytes));
        }
    }

    pub fn step_usage(&mut self, usage: StepUsage) {
        self.usage = Some(usage);
    }
}

pub fn token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let head = text.floor_char_boundary(max / 3 * 2);
    let tail = text.ceil_char_boundary(text.len() - max / 3);
    format!(
        "{}\n[… {} bytes cut …]\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

pub fn serve_turn(bearer: String, run: RunTurn) -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("relay bind: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("relay addr: {e}"))?
        .port();
    std::thread::Builder::new()
        .name("agent-relay".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if serve_one(stream, &bearer, &run) {
                    return;
                }
            }
        })
        .map_err(|e| format!("relay thread: {e}"))?;
    Ok(port)
}

pub fn shutdown() {
    STOPPING.store(true, Ordering::SeqCst);
    let end = Instant::now() + SHUTDOWN_WAIT;
    while ACTIVE.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn serve_one(mut stream: TcpStream, bearer: &str, run: &RunTurn) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(330)));
    let _ = stream.set_nodelay(true);
    let Some(request) = read_request(&mut stream, MAX_BODY) else {
        return false;
    };
    if !request.line.starts_with("POST /relay/")
        || !request.line.contains(bearer)
        || request.authorization != format!("Bearer {bearer}")
    {
        write_json(&mut stream, 404, b"not found");
        return false;
    }
    if request.declared_len > MAX_BODY || request.body.len() < request.declared_len {
        refuse(&mut stream, 413, "the relayed request is incomplete");
        return true;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
        refuse(&mut stream, 400, "the relayed request is not JSON");
        return true;
    };

    let (out, frames) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut turn = Turn {
        body,
        session: request.session,
        isolated: request.isolated,
        out: out.clone(),
        cancel: cancel.clone(),
        started_tools: HashSet::new(),
        usage: None,
        images: Vec::new(),
        produced: false,
    };
    let run = run.clone();
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut turn)))
            .unwrap_or_else(|_| Err("the turn worker crashed".to_string().into()));
        let _ = out.send(Frame::Done(outcome.map(|()| turn.usage)));
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    });

    let opened = Instant::now();
    let mut streaming = false;
    let mut last_write = Instant::now();
    loop {
        let bytes = match frames.recv_timeout(PEER_POLL) {
            Ok(Frame::Event(event)) => sse(&event),
            Ok(Frame::Done(Ok(usage))) => {
                let done = json!({"type": "response.completed", "response": {
                    "status": "completed",
                    "usage": usage.map(|usage| usage.wire()),
                }});
                let _ = send(&mut stream, &mut streaming, &sse(&done));
                return true;
            }
            Ok(Frame::Done(Err(failure))) => {
                let terminal = failure
                    .status
                    .filter(|code| matches!(code, 400 | 401 | 403 | 404));
                if let Some(code) = terminal.filter(|_| !streaming) {
                    refuse(&mut stream, code, &failure.message);
                    return true;
                }
                let code = match (failure.quota, failure.status) {
                    (true, _) => "insufficient_quota".to_string(),
                    (false, Some(status)) => status.to_string(),
                    (false, None) => "server_error".to_string(),
                };
                let failed = json!({"type": "response.failed", "response": {
                    "status": "failed",
                    "error": {"code": code, "message": failure.message},
                }});
                let _ = send(&mut stream, &mut streaming, &sse(&failed));
                return true;
            }
            Err(RecvTimeoutError::Timeout) => {
                if client_gone(&stream) {
                    cancel.store(true, Ordering::SeqCst);
                    return true;
                }
                let due = if streaming { KEEPALIVE } else { HEADER_GRACE };
                let since = if streaming { last_write } else { opened };
                if since.elapsed() < due {
                    continue;
                }
                b": keepalive\n\n".to_vec()
            }
            Err(RecvTimeoutError::Disconnected) => return true,
        };
        if send(&mut stream, &mut streaming, &bytes).is_err() {
            cancel.store(true, Ordering::SeqCst);
            return true;
        }
        last_write = Instant::now();
    }
}

fn sse(event: &Value) -> Vec<u8> {
    format!("data: {event}\n\n").into_bytes()
}

fn send(stream: &mut TcpStream, streaming: &mut bool, bytes: &[u8]) -> std::io::Result<()> {
    if !std::mem::replace(streaming, true) {
        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        )?;
    }
    stream.write_all(bytes)
}

fn refuse(stream: &mut TcpStream, code: u16, message: &str) {
    let kind = match code {
        401 | 403 => "authentication_error",
        _ => "invalid_request_error",
    };
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    write_json(stream, code, body.to_string().as_bytes());
}

#[derive(Clone, Default)]
pub struct Shell {
    vars: Vec<(String, String)>,
    path: Vec<std::path::PathBuf>,
}

impl Shell {
    pub fn from_params(params: &Value) -> Option<Self> {
        let shell = params.get("shell").filter(|shell| shell.is_object())?;
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        };
        let vars = shell["vars"]
            .as_array()?
            .iter()
            .filter_map(|pair| <[String; 2]>::try_from(strings(pair)).ok())
            .map(|[key, value]| (key, value))
            .collect();
        Some(Self {
            vars,
            path: strings(&shell["path"])
                .into_iter()
                .map(Into::into)
                .collect(),
        })
    }

    pub fn from_env() -> Self {
        let vars = ["GRAY_KIT_SOCK", "GRAY_KIT_TOKEN"]
            .iter()
            .filter_map(|key| Some((key.to_string(), std::env::var(key).ok()?)))
            .collect();
        Self {
            vars,
            path: Vec::new(),
        }
    }

    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = self.vars.clone();
        if !self.path.is_empty() {
            let inherited = std::env::var_os("PATH").unwrap_or_default();
            let dirs = self
                .path
                .iter()
                .cloned()
                .chain(std::env::split_paths(&inherited));
            if let Ok(path) = std::env::join_paths(dirs) {
                env.push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
        env
    }

    pub fn guarded(&self) -> bool {
        self.var("GRAY_KIT_SOCK").is_some()
    }

    fn var(&self, key: &str) -> Option<&str> {
        let (_, value) = self.vars.iter().find(|(k, _)| k == key)?;
        Some(value)
    }

    pub fn check(&self, name: &str, args: &Value) -> Result<Value, String> {
        let unreachable = |e: std::io::Error| format!("Gray could not check this tool call: {e}");
        let socket = self
            .var("GRAY_KIT_SOCK")
            .ok_or_else(|| "Gray could not check this tool call: no session socket".to_string())?;
        let request = json!({
            "action": "check",
            "target": name,
            "args": args,
            "token": self.var("GRAY_KIT_TOKEN"),
        });
        let line = ask(socket, &format!("{request}\n")).map_err(unreachable)?;
        let reply: Value = serde_json::from_str(&line)
            .map_err(|_| "Gray could not check this tool call: no reply".to_string())?;
        if reply["ok"] == true {
            return Ok(reply["args"].clone());
        }
        Err(reply["error"]
            .as_str()
            .unwrap_or("Gray refused this tool call")
            .to_string())
    }
}

fn ask(socket: &str, request: &str) -> std::io::Result<String> {
    use std::io::BufRead;
    #[cfg(unix)]
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    #[cfg(not(unix))]
    let mut stream = TcpStream::connect(socket)?;
    stream.write_all(request.as_bytes())?;
    let mut line = String::new();
    std::io::BufReader::new(stream).read_line(&mut line)?;
    Ok(line)
}
