use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use clap::Args;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::mpsc;

use super::attach;
use super::ws::{
    HttpRequest, WsMessage, WsReader, WsWriter, accept_key, read_http_request, write_http_response,
};

const DEFAULT_PORT: u16 = 4729;
const MAX_SERVED_FILE: u64 = 50 * 1024 * 1024;
const CLIENT_JS: &str = include_str!("../../assets/custom-frontend/client.js");
const CLIENT_DTS: &str = include_str!("../../assets/custom-frontend/client.d.ts");
const STARTER_HTML: &str = include_str!("../../assets/custom-frontend/index.html");

#[derive(Args, Debug, Clone)]
pub struct WebArgs {
    #[arg(
        help = "Local directory containing index.html or a dev server URL (e.g. http://localhost:5173)"
    )]
    pub target: Option<String>,

    #[arg(long, default_value = "127.0.0.1", help = "Address to listen on")]
    pub host: String,

    #[arg(
        long,
        help = "TCP port to listen on (defaults to 4729, or a free port if busy)"
    )]
    pub port: Option<u16>,

    #[arg(
        long,
        help = "Bearer token required for WebSocket and API requests (generated randomly if omitted)"
    )]
    pub token: Option<String>,

    #[arg(
        long = "allow-origin",
        help = "Extra browser Origin values allowed to connect"
    )]
    pub allow_origins: Vec<String>,

    #[arg(long, help = "Open the frontend in a standalone browser window")]
    pub open: bool,

    #[arg(long, help = "Print startup connection details as a single JSON line")]
    pub json: bool,
}

#[derive(Clone)]
enum Target {
    Builtin,
    Dir(PathBuf),
    Url { raw: String, origin: String },
}

struct State {
    token: String,
    host: String,
    loopback_only: bool,
    target: Target,
    allow_origins: Vec<String>,
}

pub(super) async fn run(args: WebArgs) -> anyhow::Result<()> {
    let target = resolve_target(args.target.as_deref())?;
    let listener = bind_listener(&args.host, args.port).await?;
    let local_addr = listener.local_addr()?;
    let port = local_addr.port();

    let token = args
        .token
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(generate_token);

    let display_host = match args.host.as_str() {
        "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        h => h.to_string(),
    };
    let http_url = format!("http://{display_host}:{port}");
    let ws_url = format!("ws://{display_host}:{port}/ws");
    let sdk_url = format!("{http_url}/gray/client.js");
    let launch_url = build_launch_url(&target, &http_url, &ws_url, &token);

    tokio::task::spawn_blocking(attach::connect)
        .await
        .context("gray serve task failed")??;

    let loopback_only = matches!(args.host.as_str(), "127.0.0.1" | "localhost" | "::1");
    let mode = match &target {
        Target::Builtin => "builtin",
        Target::Dir(_) => "dir",
        Target::Url { .. } => "url",
    };

    if args.json {
        let info = json!({
            "ok": true,
            "mode": mode,
            "host": display_host,
            "port": port,
            "http_url": http_url,
            "ws_url": ws_url,
            "sdk_url": sdk_url,
            "launch_url": launch_url,
            "token": token,
            "target": args.target,
        });
        let mut out = std::io::stdout().lock();
        writeln!(out, "{info}")?;
        out.flush()?;
    } else {
        println!("Gray custom frontend bridge listening on {http_url}");
        println!("  Open:  {launch_url}");
        println!("  WS:    {ws_url}");
        println!("  SDK:   {sdk_url}");
        println!("  Token: {token}");
        match &target {
            Target::Builtin => {
                println!("  UI:    built-in starter (pass a folder or Vite URL to host your own)")
            }
            Target::Dir(dir) => println!("  UI:    {}", dir.display()),
            Target::Url { raw, .. } => println!("  UI:    {raw}"),
        }
    }

    if args.open {
        open_frontend(&launch_url);
    }

    let state = Arc::new(State {
        token,
        host: display_host,
        loopback_only,
        target,
        allow_origins: args.allow_origins,
    });

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let state = state.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, state).await;
                });
            }
            _ = tokio::signal::ctrl_c() => {
                return Ok(());
            }
        }
    }
}

async fn bind_listener(host: &str, port: Option<u16>) -> anyhow::Result<TcpListener> {
    match port {
        Some(p) => TcpListener::bind((host, p))
            .await
            .with_context(|| format!("cannot listen on {host}:{p}")),
        None => match TcpListener::bind((host, DEFAULT_PORT)).await {
            Ok(l) => Ok(l),
            Err(_) => TcpListener::bind((host, 0))
                .await
                .with_context(|| format!("cannot listen on {host}:0")),
        },
    }
}

fn generate_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn resolve_target(raw: Option<&str>) -> anyhow::Result<Target> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Target::Builtin);
    };
    if raw.starts_with("http://") || raw.starts_with("https://") {
        let parsed =
            url::Url::parse(raw).with_context(|| format!("invalid frontend URL: {raw}"))?;
        let origin = parsed.origin().ascii_serialization();
        anyhow::ensure!(origin != "null", "frontend URL must have a valid origin");
        return Ok(Target::Url {
            raw: parsed.to_string(),
            origin,
        });
    }
    let expanded = expand_tilde(raw);
    let path = expanded
        .canonicalize()
        .with_context(|| format!("frontend folder not found: {}", expanded.display()))?;
    let dir = if path.is_file() && path.file_name().is_some_and(|n| n == "index.html") {
        path.parent()
            .map(Path::to_path_buf)
            .context("invalid index.html path")?
    } else {
        path
    };
    anyhow::ensure!(
        dir.is_dir(),
        "frontend target is not a folder: {}",
        dir.display()
    );
    anyhow::ensure!(
        dir.join("index.html").is_file(),
        "frontend folder does not contain index.html: {}",
        dir.display()
    );
    Ok(Target::Dir(dir))
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = gray_core::paths::user_home()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

fn build_launch_url(target: &Target, http_url: &str, ws_url: &str, token: &str) -> String {
    match target {
        Target::Builtin | Target::Dir(_) => format!("{http_url}/?gray_token={token}"),
        Target::Url { raw, .. } => {
            if let Ok(mut parsed) = url::Url::parse(raw) {
                parsed
                    .query_pairs_mut()
                    .append_pair("gray_ws", ws_url)
                    .append_pair("gray_http", http_url)
                    .append_pair("gray_token", token);
                parsed.to_string()
            } else {
                format!("{raw}?gray_ws={ws_url}&gray_http={http_url}&gray_token={token}")
            }
        }
    }
}

fn open_frontend(url: &str) {
    if let Some(browser) = find_chromium_browser() {
        let _ = Command::new(browser)
            .arg(format!("--app={url}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn find_chromium_browser() -> Option<PathBuf> {
    let on_path = |name: &str| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
    };
    if let Some(chosen) = std::env::var_os("GRAY_GUI_BROWSER") {
        let chosen = PathBuf::from(chosen);
        return match chosen.components().count() {
            1 => on_path(&chosen.to_string_lossy()),
            _ => chosen.is_file().then_some(chosen),
        };
    }
    if cfg!(target_os = "macos") {
        let apps = [
            PathBuf::from("/Applications"),
            gray_core::paths::user_home()
                .unwrap_or_default()
                .join("Applications"),
        ];
        let named = [
            "Google Chrome",
            "Chromium",
            "Microsoft Edge",
            "Brave Browser",
        ];
        return apps
            .iter()
            .flat_map(|dir| named.map(|n| dir.join(format!("{n}.app/Contents/MacOS/{n}"))))
            .find(|p| p.is_file());
    }
    [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "brave-browser",
        "brave",
    ]
    .into_iter()
    .find_map(on_path)
}

async fn handle_connection(mut stream: TcpStream, state: Arc<State>) -> anyhow::Result<()> {
    let req = tokio::time::timeout(Duration::from_secs(15), read_http_request(&mut stream))
        .await
        .context("HTTP request timed out")??;
    let Some(req) = req else {
        return Ok(());
    };

    let origin = req.header("origin").map(str::to_string);
    let cors_origin = origin
        .as_deref()
        .filter(|o| origin_allowed(&state, o))
        .map(str::to_string);

    if req.method == "OPTIONS" {
        let mut headers = vec![
            ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
            (
                "Access-Control-Allow-Headers",
                "Authorization, Content-Type",
            ),
            ("Access-Control-Max-Age", "600"),
            ("Vary", "Origin"),
        ];
        if let Some(ref o) = cors_origin {
            headers.push(("Access-Control-Allow-Origin", o.as_str()));
        }
        write_http_response(&mut stream, 204, "No Content", "text/plain", &headers, &[]).await?;
        return Ok(());
    }

    if req.path == "/ws" {
        return handle_websocket(stream, req, &state).await;
    }

    let mut cors_headers: Vec<(&str, &str)> =
        vec![("Cache-Control", "no-cache"), ("Vary", "Origin")];
    if let Some(ref o) = cors_origin {
        cors_headers.push(("Access-Control-Allow-Origin", o.as_str()));
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/gray/health") => {
            let mode = match &state.target {
                Target::Builtin => "builtin",
                Target::Dir(_) => "dir",
                Target::Url { .. } => "url",
            };
            let body = json!({
                "ok": true,
                "version": env!("CARGO_PKG_VERSION"),
                "mode": mode,
                "host": state.host,
            })
            .to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                &cors_headers,
                body.as_bytes(),
            )
            .await?;
            Ok(())
        }
        ("GET", "/gray/client.js") => {
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/javascript; charset=utf-8",
                &cors_headers,
                CLIENT_JS.as_bytes(),
            )
            .await?;
            Ok(())
        }
        ("GET", "/gray/client.d.ts") => {
            write_http_response(
                &mut stream,
                200,
                "OK",
                "text/plain; charset=utf-8",
                &cors_headers,
                CLIENT_DTS.as_bytes(),
            )
            .await?;
            Ok(())
        }
        ("POST", "/gray/rpc") => {
            if let Some(ref o) = origin
                && !origin_allowed(&state, o)
            {
                return write_json_error(
                    &mut stream,
                    403,
                    "Forbidden",
                    "origin not allowed",
                    &cors_headers,
                )
                .await;
            }
            if !authorized_http(&req, &state.token) {
                return write_json_error(
                    &mut stream,
                    401,
                    "Unauthorized",
                    "missing or invalid token",
                    &cors_headers,
                )
                .await;
            }
            handle_rpc(&mut stream, &req.body, &cors_headers).await
        }
        ("GET", "/gray/file") => {
            if let Some(ref o) = origin
                && !origin_allowed(&state, o)
            {
                return write_json_error(
                    &mut stream,
                    403,
                    "Forbidden",
                    "origin not allowed",
                    &cors_headers,
                )
                .await;
            }
            if !authorized_http(&req, &state.token) {
                return write_json_error(
                    &mut stream,
                    401,
                    "Unauthorized",
                    "missing or invalid token",
                    &cors_headers,
                )
                .await;
            }
            handle_file(&mut stream, &req.query, &cors_headers).await
        }
        ("GET", _) => handle_frontend(&mut stream, &req.path, &state, &cors_headers).await,
        _ => {
            write_json_error(
                &mut stream,
                405,
                "Method Not Allowed",
                "method not allowed",
                &cors_headers,
            )
            .await
        }
    }
}

async fn write_json_error(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    msg: &str,
    extra: &[(&str, &str)],
) -> anyhow::Result<()> {
    let body = json!({"ok": false, "error": msg}).to_string();
    write_http_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        extra,
        body.as_bytes(),
    )
    .await?;
    Ok(())
}

async fn handle_rpc(
    stream: &mut TcpStream,
    body: &[u8],
    cors_headers: &[(&str, &str)],
) -> anyhow::Result<()> {
    let asked: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return write_json_error(
                stream,
                400,
                "Bad Request",
                "request body must be JSON",
                cors_headers,
            )
            .await;
        }
    };
    if asked["op"].as_str() == Some("attach") {
        return write_json_error(
            stream,
            400,
            "Bad Request",
            "op 'attach' requires the /ws WebSocket endpoint",
            cors_headers,
        )
        .await;
    }
    let connected = tokio::task::spawn_blocking(attach::connect).await??;
    connected.stream.set_nonblocking(true)?;
    let unix = UnixStream::from_std(connected.stream)?;
    let (unix_read, mut unix_write) = unix.into_split();
    let mut line = asked.to_string().into_bytes();
    line.push(b'\n');
    unix_write.write_all(&line).await?;
    unix_write.flush().await?;
    let reply = read_first_unix_line(unix_read, connected.buffered).await?;
    write_http_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        cors_headers,
        reply.as_bytes(),
    )
    .await?;
    Ok(())
}

async fn read_first_unix_line(
    unix_read: tokio::net::unix::OwnedReadHalf,
    buffered: Vec<u8>,
) -> anyhow::Result<String> {
    if let Some(pos) = buffered.iter().position(|&b| b == b'\n') {
        return Ok(String::from_utf8_lossy(&buffered[..pos]).into_owned());
    }
    let mut lines = BufReader::new(unix_read).lines();
    let mut out = String::from_utf8_lossy(&buffered).into_owned();
    if let Some(next) = lines.next_line().await? {
        out.push_str(&next);
    }
    Ok(out)
}

async fn handle_file(
    stream: &mut TcpStream,
    query: &str,
    cors_headers: &[(&str, &str)],
) -> anyhow::Result<()> {
    let cwd_raw = query_param(query, "cwd").unwrap_or_default();
    let path_raw = query_param(query, "path").unwrap_or_default();
    if cwd_raw.is_empty() || path_raw.is_empty() {
        return write_json_error(
            stream,
            400,
            "Bad Request",
            "cwd and path query parameters are required",
            cors_headers,
        )
        .await;
    }
    let resolved = tokio::task::spawn_blocking(move || -> anyhow::Result<(PathBuf, Vec<u8>)> {
        let cwd = Path::new(&cwd_raw)
            .canonicalize()
            .with_context(|| format!("folder does not exist: {cwd_raw}"))?;
        let candidate = cwd
            .join(&path_raw)
            .canonicalize()
            .context("file not found")?;
        let kept = gray_core::paths::attachments_dir().and_then(|d| d.canonicalize().ok());
        let allowed = candidate.starts_with(&cwd) || kept.is_some_and(|d| candidate.starts_with(d));
        anyhow::ensure!(
            allowed && candidate.is_file(),
            "file is outside allowed workspace"
        );
        let meta = std::fs::metadata(&candidate)?;
        anyhow::ensure!(meta.len() <= MAX_SERVED_FILE, "file is too large");
        let bytes = std::fs::read(&candidate)?;
        Ok((candidate, bytes))
    })
    .await?;

    match resolved {
        Ok((path, bytes)) => {
            write_http_response(
                stream,
                200,
                "OK",
                mime_for_path(&path),
                cors_headers,
                &bytes,
            )
            .await?;
            Ok(())
        }
        Err(e) => write_json_error(stream, 404, "Not Found", &format!("{e:#}"), cors_headers).await,
    }
}

async fn handle_frontend(
    stream: &mut TcpStream,
    req_path: &str,
    state: &State,
    cors_headers: &[(&str, &str)],
) -> anyhow::Result<()> {
    match &state.target {
        Target::Builtin => {
            if req_path == "/" || req_path == "/index.html" {
                write_http_response(
                    stream,
                    200,
                    "OK",
                    "text/html; charset=utf-8",
                    cors_headers,
                    STARTER_HTML.as_bytes(),
                )
                .await?;
            } else {
                write_http_response(
                    stream,
                    404,
                    "Not Found",
                    "text/plain; charset=utf-8",
                    cors_headers,
                    b"Not Found",
                )
                .await?;
            }
            Ok(())
        }
        Target::Url { raw, .. } => {
            let raw_escaped = html_escape(raw);
            let html = format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>Gray Custom Frontend</title></head><body style=\"background:#0d0f12;color:#e5e7eb;font-family:system-ui,sans-serif;padding:32px\"><h2>Gray Custom Frontend Bridge</h2><p>Configured dev server: <a style=\"color:#60a5fa\" href=\"{raw_escaped}\">{raw_escaped}</a>.</p><p>Open the tokenized launch URL printed by <code>gray serve web</code> to connect.</p></body></html>"
            );
            write_http_response(
                stream,
                200,
                "OK",
                "text/html; charset=utf-8",
                cors_headers,
                html.as_bytes(),
            )
            .await?;
            Ok(())
        }
        Target::Dir(root) => {
            let decoded = percent_decode(req_path.trim_start_matches('/'));
            if decoded.contains('\0') {
                write_http_response(
                    stream,
                    400,
                    "Bad Request",
                    "text/plain",
                    cors_headers,
                    b"Bad Request",
                )
                .await?;
                return Ok(());
            }
            let root_clone = root.clone();
            let served =
                tokio::task::spawn_blocking(move || serve_dir_file(&root_clone, &decoded)).await?;
            match served {
                Some((path, bytes)) => {
                    write_http_response(
                        stream,
                        200,
                        "OK",
                        mime_for_path(&path),
                        cors_headers,
                        &bytes,
                    )
                    .await?;
                }
                None => {
                    write_http_response(
                        stream,
                        404,
                        "Not Found",
                        "text/plain; charset=utf-8",
                        cors_headers,
                        b"Not Found",
                    )
                    .await?;
                }
            }
            Ok(())
        }
    }
}

fn serve_dir_file(root: &Path, rel: &str) -> Option<(PathBuf, Vec<u8>)> {
    let clean = rel.trim_start_matches('/');
    let mut candidate = if clean.is_empty() {
        root.join("index.html")
    } else {
        root.join(clean)
    };
    if candidate.is_dir() {
        candidate = candidate.join("index.html");
    }
    let resolved = match candidate.canonicalize() {
        Ok(p) if p.starts_with(root) && p.is_file() => p,
        _ => {
            let has_ext = Path::new(clean).extension().is_some();
            if has_ext {
                return None;
            }
            let fallback = root.join("index.html").canonicalize().ok()?;
            if !fallback.starts_with(root) || !fallback.is_file() {
                return None;
            }
            fallback
        }
    };
    let meta = std::fs::metadata(&resolved).ok()?;
    if meta.len() > MAX_SERVED_FILE {
        return None;
    }
    let bytes = std::fs::read(&resolved).ok()?;
    Some((resolved, bytes))
}

async fn handle_websocket(
    mut stream: TcpStream,
    req: HttpRequest,
    state: &State,
) -> anyhow::Result<()> {
    if let Some(origin) = req.header("origin")
        && !origin_allowed(state, origin)
    {
        return write_json_error(&mut stream, 403, "Forbidden", "origin not allowed", &[]).await;
    }

    let ws_key = match req.header("sec-websocket-key") {
        Some(k) if !k.is_empty() => k.to_string(),
        _ => {
            return write_json_error(
                &mut stream,
                400,
                "Bad Request",
                "missing Sec-WebSocket-Key",
                &[],
            )
            .await;
        }
    };

    let matched_subprotocol = authorized_ws(&req, &state.token);
    let Some(subprotocol) = matched_subprotocol else {
        return write_json_error(
            &mut stream,
            401,
            "Unauthorized",
            "missing or invalid token",
            &[],
        )
        .await;
    };

    let connected = match tokio::task::spawn_blocking(attach::connect).await? {
        Ok(c) => c,
        Err(e) => {
            return write_json_error(
                &mut stream,
                503,
                "Service Unavailable",
                &format!("gray serve unavailable: {e:#}"),
                &[],
            )
            .await;
        }
    };
    connected.stream.set_nonblocking(true)?;
    let unix = UnixStream::from_std(connected.stream)?;

    let accept = accept_key(&ws_key);
    let mut handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n"
    );
    if let Some(proto) = subprotocol {
        handshake.push_str("Sec-WebSocket-Protocol: ");
        handshake.push_str(&proto);
        handshake.push_str("\r\n");
    }
    handshake.push_str("\r\n");
    stream.write_all(handshake.as_bytes()).await?;
    stream.flush().await?;

    let (tcp_read, tcp_write) = stream.into_split();
    let mut ws_reader = WsReader::new(tcp_read, req.leftover);
    let mut ws_writer = WsWriter::new(tcp_write);

    let (unix_read, mut unix_write) = unix.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Outgoing>();

    let greeting = connected
        .greeting
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if !greeting.is_empty() {
        let _ = out_tx.send(Outgoing::Text(greeting));
    }

    let mut pending_prefix = String::new();
    if !connected.buffered.is_empty() {
        let buffered_text = String::from_utf8_lossy(&connected.buffered);
        let mut parts = buffered_text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_some() {
                let clean = part.trim_end_matches('\r');
                if !clean.is_empty() {
                    let _ = out_tx.send(Outgoing::Text(clean.to_string()));
                }
            } else {
                pending_prefix.push_str(part);
            }
        }
    }

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            let res = match msg {
                Outgoing::Text(t) => ws_writer.send_text(&t).await,
                Outgoing::Pong(p) => ws_writer.send_pong(&p).await,
                Outgoing::Close => {
                    let _ = ws_writer.send_close().await;
                    break;
                }
            };
            if res.is_err() {
                break;
            }
        }
    });

    let unix_out = out_tx.clone();
    let mut unix_to_ws = tokio::spawn(async move {
        let mut lines = BufReader::new(unix_read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let full = if pending_prefix.is_empty() {
                line
            } else {
                let mut combined = std::mem::take(&mut pending_prefix);
                combined.push_str(&line);
                combined
            };
            let clean = full.trim_end_matches('\r');
            if !clean.is_empty() && unix_out.send(Outgoing::Text(clean.to_string())).is_err() {
                break;
            }
        }
    });

    let ws_to_unix = async {
        while let Ok(Some(msg)) = ws_reader.next_message().await {
            match msg {
                WsMessage::Text(text) => {
                    for piece in text.lines() {
                        let trimmed = piece.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let mut bytes = trimmed.as_bytes().to_vec();
                        bytes.push(b'\n');
                        if unix_write.write_all(&bytes).await.is_err()
                            || unix_write.flush().await.is_err()
                        {
                            return;
                        }
                    }
                }
                WsMessage::Ping(payload) => {
                    if out_tx.send(Outgoing::Pong(payload)).is_err() {
                        return;
                    }
                }
                WsMessage::Close => {
                    let _ = out_tx.send(Outgoing::Close);
                    return;
                }
            }
        }
    };

    tokio::select! {
        _ = ws_to_unix => {
            unix_to_ws.abort();
        }
        _ = &mut unix_to_ws => {}
    }
    let _ = out_tx.send(Outgoing::Close);
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer_task).await;
    Ok(())
}

enum Outgoing {
    Text(String),
    Pong(Vec<u8>),
    Close,
}

fn origin_allowed(state: &State, origin: &str) -> bool {
    if !state.loopback_only {
        return true;
    }
    if state.allow_origins.iter().any(|allowed| allowed == origin) {
        return true;
    }
    if let Target::Url {
        origin: target_origin,
        ..
    } = &state.target
        && target_origin == origin
    {
        return true;
    }
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    matches!(
        parsed.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    )
}

fn authorized_http(req: &HttpRequest, expected: &str) -> bool {
    if let Some(auth) = req.header("authorization")
        && let Some(token) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        && ct_eq(token.trim(), expected)
    {
        return true;
    }
    if let Some(token) =
        query_param(&req.query, "token").or_else(|| query_param(&req.query, "gray_token"))
        && ct_eq(&token, expected)
    {
        return true;
    }
    false
}

fn authorized_ws(req: &HttpRequest, expected: &str) -> Option<Option<String>> {
    if authorized_http(req, expected) {
        return Some(None);
    }
    for header in req.header_values("sec-websocket-protocol") {
        for raw_proto in header.split(',') {
            let proto = raw_proto.trim();
            if let Some(token) = proto.strip_prefix("gray-token.")
                && ct_eq(token, expected)
            {
                return Some(Some(proto.to_string()));
            }
        }
    }
    None
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" | "md" | "ts" | "tsx" | "jsx" | "rs" | "toml" | "yaml" | "yml" => {
            "text/plain; charset=utf-8"
        }
        _ => "application/octet-stream",
    }
}
