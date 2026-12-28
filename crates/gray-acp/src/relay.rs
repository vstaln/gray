use std::collections::HashMap;
use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::http::{read_request, write_json};

const HEADER_GRACE: Duration = Duration::from_secs(20);
const KEEPALIVE: Duration = Duration::from_secs(15);
const PEER_POLL: Duration = Duration::from_millis(250);
const MAX_BODY: usize = 256 << 20;

pub const ADMISSION_CONSUMED: &str = "ACP_RELAY_ADMISSION_CONSUMED";

pub type TurnFn = Arc<dyn Fn(&[u8], &AtomicBool) -> Result<Vec<u8>, String> + Send + Sync>;

pub struct RelayIntent {
    pub model: String,
    pub turn: TurnFn,
}

pub type Intents = Arc<Mutex<HashMap<String, RelayIntent>>>;

pub(crate) fn client_gone(s: &std::net::TcpStream) -> bool {
    if s.set_nonblocking(true).is_err() {
        return false;
    }
    let gone = match s.peek(&mut [0u8; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = s.set_nonblocking(false);
    gone
}

enum Wait {
    Done(Result<Vec<u8>, String>),
    Timeout,
    Died,
    Gone,
}

fn wait_turn(
    rx: &mpsc::Receiver<Result<Vec<u8>, String>>,
    s: &std::net::TcpStream,
    cancel: &AtomicBool,
    span: Duration,
) -> Wait {
    let end = Instant::now() + span;
    loop {
        let step = end.saturating_duration_since(Instant::now()).min(PEER_POLL);
        match rx.recv_timeout(step) {
            Ok(r) => return Wait::Done(r),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Wait::Died,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if client_gone(s) {
                    cancel.store(true, Ordering::SeqCst);
                    return Wait::Gone;
                }
                if Instant::now() >= end {
                    return Wait::Timeout;
                }
            }
        }
    }
}

pub fn start_turn_server(
    intents: Intents,
    bearer: String,
) -> Result<(u16, std::thread::JoinHandle<()>), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("relay bind: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("relay addr: {e}"))?
        .port();
    let used = Arc::new(AtomicBool::new(false));
    let handle = std::thread::Builder::new()
        .name("acp-sub-relay".into())
        .spawn(move || serve(listener, intents, bearer, used))
        .map_err(|e| format!("relay thread: {e}"))?;
    Ok((port, handle))
}

fn serve(listener: TcpListener, intents: Intents, bearer: String, used: Arc<AtomicBool>) {
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        handle_conn(&mut s, &intents, &bearer, &used);
    }
}

fn refuse(s: &mut std::net::TcpStream, code: u16, message: &str) {
    let kind = if code < 500 {
        "invalid_request_error"
    } else {
        "server_error"
    };
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    write_json(s, code, body.to_string().as_bytes());
}

fn handle_conn(
    s: &mut std::net::TcpStream,
    intents: &Intents,
    bearer: &str,
    used: &Arc<AtomicBool>,
) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(330)));
    let Some(request) = read_request(s, MAX_BODY) else {
        return;
    };
    let (len, body) = (request.declared_len, request.body);
    let ok_path = request.line.starts_with("POST /relay/")
        && request.line.contains("/responses")
        && request.line.contains(bearer);
    let ok_bearer = request.authorization == format!("Bearer {bearer}");
    if !ok_path || !ok_bearer {
        write_json(s, 404, b"not found");
        return;
    }
    if len > MAX_BODY || body.len() < len {
        let message = format!(
            "relay body incomplete: read {} of {len} bytes (limit {MAX_BODY})",
            body.len()
        );
        refuse(s, if len > MAX_BODY { 413 } else { 400 }, &message);
        return;
    }
    if used.swap(true, Ordering::SeqCst) {
        refuse(s, 400, ADMISSION_CONSUMED);
        return;
    }
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let intents = intents.clone();
        let bearer = bearer.to_string();
        let cancel = cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("acp-sub-turn".into())
            .spawn(move || {
                let _ = tx.send(run_turn(&intents, &bearer, &body, &cancel));
            });
        if let Err(e) = spawned {
            refuse(s, 500, &format!("turn worker unavailable: {e}"));
            return;
        }
    }
    match wait_turn(&rx, s, &cancel, HEADER_GRACE) {
        Wait::Gone => {}
        Wait::Done(Ok(sse)) => {
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                sse.len()
            );
            let _ = s.write_all(header.as_bytes());
            let _ = s.write_all(&sse);
            let _ = s.flush();
        }
        Wait::Done(Err(detail)) => refuse(s, 500, &detail),
        Wait::Died => refuse(s, 500, "turn worker died"),
        Wait::Timeout => {
            if s
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                )
                .and_then(|_| s.flush())
                .is_err()
            {
                cancel.store(true, Ordering::SeqCst);
                return;
            }
            loop {
                match wait_turn(&rx, s, &cancel, KEEPALIVE) {
                    Wait::Done(Ok(sse)) => {
                        let _ = s.write_all(&sse);
                        let _ = s.flush();
                        return;
                    }
                    Wait::Done(Err(detail)) => {
                        let failed = json!({"type": "response.failed",
                            "response": {"status": "failed",
                                "error": {"code": "server_error", "message": detail}}});
                        let _ =
                            s.write_all(format!("data: {failed}\n\ndata: [DONE]\n\n").as_bytes());
                        let _ = s.flush();
                        return;
                    }
                    Wait::Timeout => {
                        if s.write_all(b": keepalive\n\n")
                            .and_then(|_| s.flush())
                            .is_err()
                        {
                            cancel.store(true, Ordering::SeqCst);
                            return;
                        }
                    }
                    Wait::Gone | Wait::Died => return,
                }
            }
        }
    }
}

fn run_turn(
    intents: &Intents,
    bearer: &str,
    raw: &[u8],
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<u8>, String> {
    let intent = intents
        .lock()
        .map(|mut m| m.remove(bearer))
        .map_err(|_| "intent lock".to_string())?
        .ok_or_else(|| "stale or replayed relay intent".to_string())?;
    (intent.turn)(raw, cancel)
}

pub fn mint_turn(
    intents: &Intents,
    model: &str,
    turn: TurnFn,
    token_prefix: &str,
) -> Result<(String, String), String> {
    let token = format!("{token_prefix}{}", crate::chat::rand_hex(16));
    intents
        .lock()
        .map_err(|_| "intent lock".to_string())?
        .insert(
            token.clone(),
            RelayIntent {
                model: model.to_string(),
                turn,
            },
        );
    let (port, handle) = start_turn_server(intents.clone(), token.clone())?;
    std::mem::forget(handle);
    Ok((
        format!("http://127.0.0.1:{port}/relay/{token}/responses"),
        token,
    ))
}
