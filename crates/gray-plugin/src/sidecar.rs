use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, oneshot};
use tokio::time::{Duration, timeout};

use gray_core::agent::{
    CommandOutcome, InputSubmit, KeyPress, KeyReply, Mention, PanelSpec, PickerSpec, Tool,
    ToolContext, ToolOutput,
};
use gray_core::credential::CredentialMaterial;
use gray_core::message::{Message, ToolDef};

use crate::{
    CoreEvent, DYNAMIC_PROTOCOL, Manifest, PROVIDER_CREDENTIALS, Plugin, ProviderAuthPoll,
    ProviderAuthStart, ProviderChatRequest, ProviderChatResult, ProviderModelCatalog,
    ProviderModelsRequest, ProviderRefreshRequest, ProviderRevokeRequest, ProviderRevokeResult,
    ProviderRpcError, ToolBefore,
};

pub type HostHandler = Arc<
    dyn Fn(
            String,
            serde_json::Value,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = serde_json::Value> + Send + 'static>,
        > + Send
        + Sync,
>;

pub type NotifyHandler = Arc<dyn Fn(String, serde_json::Value) + Send + Sync>;

pub const HOST_RUN: &str = "host/run";
pub const HOST_SAY: &str = "host/say";

pub const HOST_ASK: &str = "host/ask";

pub const HOST_TTL: Duration = Duration::from_secs(30);

pub const HOST_TOOLS_CHANGED: &str = "host/tools_changed";

pub const HOST_COMMANDS_CHANGED: &str = "host/commands_changed";

pub const HOST_COMPLETE: &str = "host/complete";

pub const HOST_PLUGIN_INSTALL: &str = "host/plugin_install";

pub const HOST_COMPLETE_TTL: Duration = Duration::from_secs(45);

pub const PROVIDER_CHAT_TTL: Duration = Duration::from_secs(180);

pub const TOOLS_CHANGED_DEBOUNCE: Duration = Duration::from_millis(200);

static TOOLS_CHANGE_EPOCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn tools_change_epoch() -> u64 {
    TOOLS_CHANGE_EPOCH.load(Ordering::SeqCst)
}

pub const ASK_TTL: Duration = Duration::from_secs(330);

pub const KEY_TTL: Duration = Duration::from_millis(150);

pub const ASK_HANDLER_TTL: Duration = Duration::from_secs(23 * 3600);

pub const ASK_TOOL_TTL: Duration = Duration::from_secs(24 * 3600);

fn session_json(id: &str, cwd: &str) -> Value {
    let mut v = json!({"id": id, "cwd": cwd});
    if let Some(m) = active_model() {
        v["model"] = m;
    }
    v
}

static ACTIVE_MODEL: std::sync::OnceLock<std::sync::RwLock<Value>> = std::sync::OnceLock::new();

pub fn set_active_model(model: Value) {
    let cell = ACTIVE_MODEL.get_or_init(|| std::sync::RwLock::new(Value::Null));
    *cell.write().unwrap_or_else(|e| e.into_inner()) = model;
}

fn active_model() -> Option<Value> {
    ACTIVE_MODEL
        .get()
        .and_then(|c| c.read().ok().map(|g| g.clone()))
        .filter(|v| !v.is_null())
}

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

const UPGRADE_GRACE: Duration = Duration::from_secs(2);

enum FrameWrite {
    Ok,
    Failed(String),
    TimedOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestSensitivity {
    Normal,
    Sensitive,
}

#[cfg(windows)]
async fn try_write_frame(stdin: &std::sync::Arc<Mutex<ChildStdin>>, frame: &str) -> FrameWrite {
    let stdin = Arc::clone(stdin);
    let frame = frame.to_owned();
    let mut guard = stdin.lock_owned().await;
    let write = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("sidecar write runtime builds");
        runtime.block_on(async move { guard.write_all(frame.as_bytes()).await })
    });
    match timeout(WRITE_TIMEOUT, write).await {
        Ok(Ok(Ok(()))) => FrameWrite::Ok,
        Ok(Ok(Err(e))) => FrameWrite::Failed(format!("{e}")),
        Ok(Err(e)) => FrameWrite::Failed(format!("sidecar stdin writer failed: {e}")),
        Err(_) => FrameWrite::TimedOut,
    }
}

#[cfg(not(windows))]
async fn try_write_frame(stdin: &std::sync::Arc<Mutex<ChildStdin>>, frame: &str) -> FrameWrite {
    let mut guard = stdin.lock().await;
    match timeout(WRITE_TIMEOUT, guard.write_all(frame.as_bytes())).await {
        Ok(Ok(())) => FrameWrite::Ok,
        Ok(Err(e)) => FrameWrite::Failed(format!("{e}")),
        Err(_) => FrameWrite::TimedOut,
    }
}

struct Pending {
    epoch: u64,
    map: HashMap<u64, oneshot::Sender<Value>>,
}

struct Transport {
    child: Mutex<Child>,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<Pending>>,
    next_id: AtomicU64,
    argv: Vec<String>,

    host_handler: Arc<Mutex<Option<HostHandler>>>,

    notify: Arc<std::sync::Mutex<Option<NotifyHandler>>>,

    host_slots: Arc<tokio::sync::Semaphore>,

    grants: Arc<std::sync::Mutex<BTreeSet<String>>>,

    respawn: std::sync::Mutex<RespawnState>,

    spawned_mtime: std::sync::Mutex<Option<std::time::SystemTime>>,

    on_respawn: Arc<std::sync::Mutex<Option<RespawnHandler>>>,
}

fn program_mtime(argv: &[String]) -> Option<std::time::SystemTime> {
    std::fs::metadata(argv.first()?).ok()?.modified().ok()
}

fn binary_replaced(child: &Child, argv: &[String], spawned: Option<std::time::SystemTime>) -> bool {
    #[cfg(target_os = "linux")]
    if let Some(pid) = child.id()
        && let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe"))
        && exe.to_string_lossy().ends_with(" (deleted)")
    {
        return true;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = child;
    match (spawned, program_mtime(argv)) {
        (Some(then), Some(now)) => now != then,
        _ => false,
    }
}

#[derive(Default)]
struct RespawnState {
    failures: u32,
    retry_at: Option<tokio::time::Instant>,
}

const RESPAWN_MAX_FAILURES: u32 = 5;

fn respawn_backoff(failures: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1u64 << failures.saturating_sub(1).min(6)).min(60))
}

pub struct SidecarPlugin {
    manifest: Manifest,
    argv: Vec<String>,
    live: tokio::sync::OnceCell<Live>,
    deferred: bool,
    links: Links,

    tools: Arc<std::sync::RwLock<Vec<Arc<dyn Tool>>>>,

    session_id: std::sync::Mutex<String>,

    global: std::sync::atomic::AtomicBool,

    context_oversize_logged: std::sync::atomic::AtomicBool,

    self_ref: std::sync::Weak<SidecarPlugin>,
}

struct Live {
    raw_manifest: Value,
    transport: Arc<Transport>,
    cwd: String,
    asks: bool,
    dynamic: bool,
}

type RespawnHandler = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
struct Links {
    host_handler: Arc<Mutex<Option<HostHandler>>>,
    notify: Arc<std::sync::Mutex<Option<NotifyHandler>>>,
    grants: Arc<std::sync::Mutex<BTreeSet<String>>>,
    on_respawn: Arc<std::sync::Mutex<Option<RespawnHandler>>>,
}

fn spawn_retrying_etxtbsy(
    mut spawn: impl FnMut() -> std::io::Result<Child>,
) -> std::io::Result<Child> {
    match spawn() {
        Err(e) if e.raw_os_error() == Some(26) => {
            std::thread::sleep(std::time::Duration::from_millis(25));
            spawn()
        }
        other => other,
    }
}

fn knows_asks(protocol: Option<&str>) -> bool {
    let Some(version) = protocol else {
        return false;
    };
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor) >= (1, 1)
}

fn spawn_child(argv: &[String]) -> anyhow::Result<(Child, ChildStdin, ChildStdout)> {
    let (prog, args) = argv
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("empty argv"))?;

    #[cfg(windows)]
    if prog.to_ascii_lowercase().ends_with(".sh") {
        let script = prog.replace('\\', "/");
        let sh = gray_tools::shell::shell_path()?;
        let mut cmd = Command::new(&sh);
        if let Some(bin) = sh.parent() {
            let mut paths = vec![bin.to_path_buf()];
            if let Some(cur) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&cur));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        cmd.arg("-c")
            .arg("exec \"$@\"")
            .arg("sh")
            .arg(script)
            .args(args)
            .env("GRAY_HOME", gray_core::paths::gray_home_or_temp())
            .env(
                "GRAY_BIN",
                gray_core::paths::gray_exe().unwrap_or_else(|| "gray".into()),
            )
            .creation_flags(0x0000_0200);
        let child = spawn_retrying_etxtbsy(|| {
            cmd.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(sidecar_stderr(prog))
                .kill_on_drop(true)
                .spawn()
        })
        .map_err(|e| anyhow::anyhow!("{prog}: {}", crate::friendly_spawn_error(&e)))?;
        return finish_spawn(child);
    }
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .env("GRAY_HOME", gray_core::paths::gray_home_or_temp())
        .env(
            "GRAY_BIN",
            gray_core::paths::gray_exe().unwrap_or_else(|| "gray".into()),
        );
    #[cfg(windows)]
    cmd.creation_flags(0x0000_0200);
    let child = spawn_retrying_etxtbsy(|| {
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(sidecar_stderr(prog))
            .kill_on_drop(true)
            .spawn()
    })
    .map_err(|e| anyhow::anyhow!("{prog}: {}", crate::friendly_spawn_error(&e)))?;
    finish_spawn(child)
}

const SIDECAR_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

pub fn sidecar_stderr_path() -> Option<std::path::PathBuf> {
    Some(
        gray_core::paths::gray_home()?
            .join("logs")
            .join("sidecar-stderr.log"),
    )
}

fn sidecar_stderr(prog: &str) -> std::process::Stdio {
    use std::io::Write;
    let Some(path) = sidecar_stderr_path() else {
        return std::process::Stdio::inherit();
    };
    let Some(dir) = path.parent() else {
        return std::process::Stdio::inherit();
    };
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > SIDECAR_LOG_MAX_BYTES) {
        let _ = std::fs::rename(&path, dir.join("sidecar-stderr.log.1"));
    }
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(mut f) => {
            let _ = writeln!(f, "--- spawn {prog} (Gray pid {})", std::process::id());
            std::process::Stdio::from(f)
        }
        Err(_) => std::process::Stdio::inherit(),
    }
}

fn finish_spawn(mut child: Child) -> anyhow::Result<(Child, ChildStdin, ChildStdout)> {
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("no stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("no stdout"))?;
    Ok((child, stdin, stdout))
}

const MAX_FRAME: usize = 256 * 1024;

const MAX_READ_FRAME: usize = 8 * 1024 * 1024;

const MAX_HOST_TASKS: usize = 4;

const MAX_PENDING: usize = 64;

#[allow(clippy::too_many_arguments)]
fn spawn_reader(
    stdout: ChildStdout,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<Pending>>,
    host_handler: Arc<Mutex<Option<HostHandler>>>,
    notify: Arc<std::sync::Mutex<Option<NotifyHandler>>>,
    host_slots: Arc<tokio::sync::Semaphore>,
    grants: Arc<std::sync::Mutex<BTreeSet<String>>>,

    plugin_name: String,
    epoch: u64,
) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stdout);

        let mut oversize_streak = 0u32;
        loop {
            let mut buf = Vec::new();
            let n = match (&mut reader)
                .take((MAX_READ_FRAME + 1) as u64)
                .read_until(b'\n', &mut buf)
                .await
            {
                Ok(n) => n,
                Err(_) => break,
            };
            if n == 0 {
                break;
            }
            if n > MAX_READ_FRAME {
                if oversize_streak == 0 {
                    log::warn!(target: "gray_plugin", "{plugin_name}: dropped a frame over the {MAX_READ_FRAME}-byte read cap (a reply it carried will time out)");
                }
                oversize_streak += 1;
                if oversize_streak > 64 {
                    break;
                }
                continue;
            }
            oversize_streak = 0;
            let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
                continue;
            };

            if let (Some(id), Some(method)) = (
                v.get("id").cloned(),
                v.get("method").and_then(|m| m.as_str()),
            ) && id.is_string()
                && method.starts_with("host/")
            {
                let mut params = v.get("params").cloned().unwrap_or(Value::Null);
                if matches!(
                    method,
                    "host/notice" | "host/link_rules" | "host/inject" | "host/new_session"
                ) {
                    if params.is_null() {
                        params = json!({});
                    }
                    if let Some(obj) = params.as_object_mut() {
                        obj.insert("_plugin".to_string(), json!(plugin_name.as_str()));
                    }
                }
                let method_owned = method.to_string();
                let stdin = stdin.clone();
                let host_handler = host_handler.clone();
                let host_slots = host_slots.clone();

                let grants = grants.clone();
                let plugin_name = plugin_name.clone();

                let ungranted = {
                    let set = grants.lock().unwrap_or_else(|e| e.into_inner());
                    crate::capabilities::capability_for_host_method(&method_owned)
                        .filter(|cap| !set.contains(*cap))
                        .map(|cap| cap.to_string())
                };
                if let Some(cap) = ungranted {
                    let reply = json!({"id": id, "result": {
                        "error": format!("capability_not_granted: {cap}"),
                        "hint": format!("gray plugin capabilities {plugin_name}"),
                    }});
                    if !matches!(
                        try_write_frame(&stdin, &format!("{reply}\n")).await,
                        FrameWrite::Ok
                    ) {
                        log::warn!("sidecar capability reply could not be written");
                    }
                    continue;
                }

                let Ok(_permit) = host_slots.try_acquire_owned() else {
                    let reply = json!({"id": id, "result": {"error": "host overloaded"}});

                    if !matches!(
                        try_write_frame(&stdin, &format!("{reply}\n")).await,
                        FrameWrite::Ok
                    ) {
                        log::warn!("sidecar overload reply could not be written");
                    }
                    continue;
                };

                let handler_ttl = match method_owned.as_str() {
                    HOST_ASK | HOST_PLUGIN_INSTALL => ASK_HANDLER_TTL,
                    HOST_COMPLETE => HOST_COMPLETE_TTL,
                    _ => HOST_TTL,
                };
                tokio::spawn(async move {
                    let _permit = _permit;
                    let handler = host_handler.lock().await.clone();
                    let result = match handler {
                        Some(h) => timeout(handler_ttl, h(method_owned.clone(), params))
                            .await
                            .unwrap_or_else(
                                |_| json!({"error": format!("{method_owned} timed out")}),
                            ),
                        None => json!({"error": format!("no host handler for {method_owned}")}),
                    };
                    let reply = json!({"id": id, "result": result});
                    match try_write_frame(&stdin, &format!("{reply}\n")).await {
                        FrameWrite::Ok => {}
                        FrameWrite::Failed(e) => {
                            log::warn!("sidecar reply write failed ({e}); dropping the permit");
                        }
                        FrameWrite::TimedOut => {
                            log::warn!("sidecar stopped reading stdin; dropping a host permit");
                        }
                    }
                });
                continue;
            }

            if v.get("id").is_none()
                && let Some(method) = v.get("method").and_then(|m| m.as_str())
                && method.starts_with("host/")
            {
                let handler = notify.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(h) = handler {
                    let params = v.get("params").cloned().unwrap_or(Value::Null);
                    h(method.to_string(), params);
                }
                continue;
            }
            let Some(id) = v.get("id").and_then(|i| i.as_u64()) else {
                continue;
            };
            let tx = pending.lock().await.map.remove(&id);
            if let Some(tx) = tx {
                let payload = match (v.get("result"), v.get("error")) {
                    (Some(result), _) => result.clone(),
                    (None, Some(error)) if !error.is_null() => json!({"error": error}),
                    _ => Value::Null,
                };
                let _ = tx.send(payload);
            }
        }
        let mut p = pending.lock().await;
        if p.epoch == epoch {
            p.map.clear();
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidecarExit {
    Clean,
    Interrupted,
    Crashed,
}

impl SidecarExit {
    fn of(status: &std::process::ExitStatus) -> Self {
        if status.success() {
            return Self::Clean;
        }
        if interrupted_by_signal_or_console(status) {
            Self::Interrupted
        } else {
            Self::Crashed
        }
    }
}

const STATUS_CONTROL_C_EXIT: i32 = -1073741510;

fn interrupted_by_signal_or_console(status: &std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if matches!(status.signal(), Some(2 | 15)) {
            return true;
        }
    }
    matches!(status.code(), Some(130 | 143 | STATUS_CONTROL_C_EXIT))
}

fn short_exit_status(status: &std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal {sig}");
        }
    }
    "terminated".to_string()
}

impl Transport {
    fn name_of(argv: &[String]) -> String {
        let Some(path) = argv.first().map(Path::new) else {
            return "this plugin".to_string();
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        if stem.as_deref() == Some("plugin")
            && let Some(dir) = path.parent().and_then(Path::file_name)
        {
            return dir.to_string_lossy().into_owned();
        }
        stem.unwrap_or_else(|| "this plugin".to_string())
    }

    fn new(
        child: Child,
        stdin: ChildStdin,
        stdout: ChildStdout,
        argv: Vec<String>,
        links: &Links,
    ) -> Arc<Self> {
        let pending = Arc::new(Mutex::new(Pending {
            epoch: 0,
            map: HashMap::new(),
        }));
        let stdin = Arc::new(Mutex::new(stdin));
        let Links {
            host_handler,
            notify,
            grants,
            on_respawn,
        } = links.clone();
        let host_slots = Arc::new(tokio::sync::Semaphore::new(MAX_HOST_TASKS));
        spawn_reader(
            stdout,
            stdin.clone(),
            pending.clone(),
            host_handler.clone(),
            notify.clone(),
            host_slots.clone(),
            grants.clone(),
            Self::name_of(&argv),
            0,
        );
        Arc::new(Self {
            child: Mutex::new(child),
            stdin,
            pending,
            next_id: AtomicU64::new(1),
            host_handler,
            notify,
            host_slots,
            grants,
            respawn: std::sync::Mutex::new(RespawnState::default()),
            spawned_mtime: std::sync::Mutex::new(program_mtime(&argv)),
            on_respawn,
            argv,
        })
    }

    async fn ensure_alive(&self, allow_upgrade: bool) -> bool {
        let mut child = self.child.lock().await;
        let mut pending = self.pending.lock().await;
        let mut upgraded = false;
        if matches!(child.try_wait(), Ok(None)) {
            let spawned = *self.spawned_mtime.lock().unwrap_or_else(|e| e.into_inner());
            if !allow_upgrade
                || !pending.map.is_empty()
                || !binary_replaced(&child, &self.argv, spawned)
            {
                return true;
            }
            log::info!(target: "gray_plugin", "sidecar {} updated on disk, restarting it", Self::name_of(&self.argv));
            let bye = json!({"method": "plugin/shutdown", "params": {"reason": "upgrade"}});
            let _ = try_write_frame(&self.stdin, &format!("{bye}\n")).await;
            if timeout(UPGRADE_GRACE, child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
            upgraded = true;
        }
        let (status, exit, wait_err) = match child.try_wait() {
            Ok(None) => return true,
            Ok(Some(_)) if upgraded => ("upgraded".to_string(), SidecarExit::Interrupted, None),
            Ok(Some(s)) => (short_exit_status(&s), SidecarExit::of(&s), None),
            Err(e) => (
                "unknown".to_string(),
                SidecarExit::Crashed,
                Some(e.to_string()),
            ),
        };
        let name = Self::name_of(&self.argv);
        {
            let state = self.respawn.lock().unwrap_or_else(|e| e.into_inner());
            if state.failures >= RESPAWN_MAX_FAILURES
                || state
                    .retry_at
                    .is_some_and(|at| tokio::time::Instant::now() < at)
            {
                return false;
            }
        }
        match exit {
            SidecarExit::Clean => {
                log::info!(target: "gray_plugin", "sidecar {name} exited cleanly, respawning");
            }
            SidecarExit::Interrupted => {
                log::debug!(target: "gray_plugin", "sidecar {name} interrupted ({status}), respawning");
            }
            SidecarExit::Crashed => {
                log::warn!(target: "gray_plugin", "sidecar {name} exited ({status}), respawning");
            }
        }
        match spawn_child(&self.argv) {
            Ok((new_child, stdin, stdout)) => {
                *child = new_child;
                *self.stdin.lock().await = stdin;
                pending.epoch += 1;
                pending.map.clear();
                spawn_reader(
                    stdout,
                    self.stdin.clone(),
                    self.pending.clone(),
                    self.host_handler.clone(),
                    self.notify.clone(),
                    self.host_slots.clone(),
                    self.grants.clone(),
                    Self::name_of(&self.argv),
                    pending.epoch,
                );
                *self.respawn.lock().unwrap_or_else(|e| e.into_inner()) = RespawnState::default();
                *self.spawned_mtime.lock().unwrap_or_else(|e| e.into_inner()) =
                    program_mtime(&self.argv);
                if upgraded {
                    let handler = self
                        .on_respawn
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(handler) = handler {
                        handler();
                    }
                }
                if exit == SidecarExit::Crashed {
                    self.say(&name, &status, true, wait_err).await;
                }
                true
            }
            Err(e) => {
                let failures = {
                    let mut state = self.respawn.lock().unwrap_or_else(|e| e.into_inner());
                    state.failures += 1;
                    state.retry_at =
                        Some(tokio::time::Instant::now() + respawn_backoff(state.failures));
                    state.failures
                };
                log::warn!(target: "gray_plugin", "sidecar {name} respawn failed ({failures}/{RESPAWN_MAX_FAILURES}): {e}");
                if failures == 1 || failures == RESPAWN_MAX_FAILURES {
                    let error = if failures == RESPAWN_MAX_FAILURES {
                        format!("{e}; giving up after {failures} attempts until Gray restarts")
                    } else {
                        format!("{e}")
                    };
                    self.say(&name, &status, false, Some(error)).await;
                }
                false
            }
        }
    }

    async fn say(&self, plugin: &str, status: &str, restarted: bool, error: Option<String>) {
        let text = if restarted {
            format!(
                "plugin {plugin} exited ({status}) — restarted; see ~/.gray/logs/sidecar-stderr.log"
            )
        } else {
            let why = error
                .as_deref()
                .map(|e| format!(": {e}"))
                .unwrap_or_default();
            format!(
                "plugin {plugin} exited ({status}) and could not be restarted{why}; see ~/.gray/logs/sidecar-stderr.log"
            )
        };
        let mut params = json!({
            "text": text,
            "kind": "plugin_crash",
            "plugin": plugin,
            "status": status,
            "restarted": restarted,
        });
        if let Some(e) = error {
            params["error"] = json!(e);
        }
        if let Some(h) = self.host_handler.lock().await.clone() {
            let _ = h(HOST_SAY.to_string(), params).await;
        }
    }

    async fn terminate_child_generation(&self) {
        let mut child = self.child.lock().await;
        #[cfg(windows)]
        if let Some(pid) = child.id() {
            let pid = pid.to_string();
            let mut taskkill = Command::new("taskkill");
            taskkill.kill_on_drop(true).args(["/PID", &pid, "/T", "/F"]);
            let _ = timeout(Duration::from_secs(2), taskkill.status()).await;
        }
        let _ = child.start_kill();
    }

    async fn send_notification(&self, method: &str, params: Value) -> bool {
        let req = json!({"method": method, "params": params});
        if !self.ensure_alive(method != "plugin/shutdown").await {
            return false;
        }

        matches!(
            try_write_frame(&self.stdin, &format!("{req}\n")).await,
            FrameWrite::Ok
        )
    }

    async fn request(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
    ) -> anyhow::Result<Value> {
        self.request_with_sensitivity(method, params, ttl, RequestSensitivity::Normal)
            .await
    }

    async fn request_sensitive(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
    ) -> anyhow::Result<Value> {
        self.request_with_sensitivity(method, params, ttl, RequestSensitivity::Sensitive)
            .await
    }

    async fn request_with_sensitivity(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
        sensitivity: RequestSensitivity,
    ) -> anyhow::Result<Value> {
        let started = std::time::Instant::now();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut req = json!({"id": id, "method": method});
        if let Some(p) = params {
            req["params"] = p;
        }
        let frame = format!("{req}\n");
        if frame.len() > MAX_FRAME {
            let error = anyhow::anyhow!("sidecar request frame too large ({method})");
            if sensitivity == RequestSensitivity::Sensitive {
                log::debug!(target: "gray_plugin", "provider rpc method={} frame_bytes={} elapsed_ms={} outcome=error", method, frame.len(), started.elapsed().as_millis());
            }
            return Err(error);
        }

        if !self.ensure_alive(true).await {
            anyhow::bail!("sidecar child dead and respawn failed");
        }
        let outcome = timeout(ttl, async {
            if self.pending.lock().await.map.len() >= MAX_PENDING {
                anyhow::bail!("sidecar overloaded: too many in-flight requests");
            }
            let (tx, rx) = oneshot::channel();
            self.pending.lock().await.map.insert(id, tx);
            match try_write_frame(&self.stdin, &frame).await {
                FrameWrite::Ok => {}
                FrameWrite::Failed(e) => {
                    self.pending.lock().await.map.remove(&id);

                    self.terminate_child_generation().await;
                    anyhow::bail!("sidecar write failed ({e}); killed this child generation");
                }
                FrameWrite::TimedOut => {
                    self.pending.lock().await.map.remove(&id);

                    self.terminate_child_generation().await;
                    anyhow::bail!(
                        "sidecar stopped reading stdin; killed this child generation ({method})"
                    );
                }
            }
            rx.await
                .map_err(|_| anyhow::anyhow!("sidecar child closed stdout"))
        })
        .await;
        self.pending.lock().await.map.remove(&id);
        let result = match outcome {
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("sidecar request timed out ({method})")),
        };
        if sensitivity == RequestSensitivity::Sensitive {
            log::debug!(target: "gray_plugin", "provider rpc method={} frame_bytes={} elapsed_ms={} outcome={}", method, frame.len(), started.elapsed().as_millis(), if result.is_ok() { "ok" } else { "error" });
        }
        result
    }
}

fn build_tools(transport: &Arc<Transport>, tools: &Value, asks: bool) -> Vec<Arc<dyn Tool>> {
    crate::parse_tools(tools)
        .into_iter()
        .map(|(def, raw)| {
            let timeout_secs = raw
                .get("timeout_secs")
                .and_then(|v| v.as_u64())
                .map(|n| n.min(21600));
            Arc::new(SidecarTool::new(def, transport.clone(), asks, timeout_secs)) as Arc<dyn Tool>
        })
        .collect()
}

fn manifest_commands(manifest: &Value) -> Value {
    let known = manifest.get("command_descriptions");
    let commands: Vec<Value> = manifest
        .get("commands")
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str())
        .map(|name| {
            let stripped = name.trim().trim_start_matches('/');
            let description = known
                .and_then(|d| d.get(name).or_else(|| d.get(stripped)))
                .and_then(|d| d.as_str())
                .unwrap_or("");
            json!({"name": stripped, "description": description})
        })
        .collect();
    json!({"commands": commands})
}

async fn refresh_tools_into(
    transport: &Arc<Transport>,
    tools: &std::sync::RwLock<Vec<Arc<dyn Tool>>>,
    asks: bool,
) -> anyhow::Result<usize> {
    let r = transport
        .request(
            "plugin/tools",
            Some(json!({"session": session_json("", "")})),
            HOST_TTL,
        )
        .await?;
    let new = build_tools(transport, r.get("tools").unwrap_or(&Value::Null), asks);
    let n = new.len();
    *tools.write().unwrap_or_else(|e| e.into_inner()) = new;
    Ok(n)
}

async fn start(
    argv: &[String],
    links: &Links,
    tools: &Arc<std::sync::RwLock<Vec<Arc<dyn Tool>>>>,
) -> anyhow::Result<(Manifest, Live)> {
    let started = std::time::Instant::now();
    let (child, stdin, stdout) = spawn_child(argv)?;
    let transport = Transport::new(child, stdin, stdout, argv.to_vec(), links);
    let result = transport
        .request("plugin/manifest", None, HOST_TTL)
        .await
        .map_err(|e| {
            let prog = argv[0].clone();
            let log = sidecar_stderr_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.gray/logs/sidecar-stderr.log".to_string());
            e.context(format!("{prog} gave no manifest (stderr: {log})"))
        })?;
    let mut manifest = Manifest::from_result(&result);
    let name = manifest.name.trim().to_string();
    if name.is_empty() {
        anyhow::bail!(
            "sidecar manifest has missing/empty name (argv: {})",
            argv.join(" ")
        );
    }
    manifest.name = name;
    let dynamic = manifest.protocol.as_deref() == Some(DYNAMIC_PROTOCOL);
    let asks = knows_asks(manifest.protocol.as_deref());
    *tools.write().unwrap_or_else(|e| e.into_inner()) = build_tools(
        &transport,
        result.get("tools").unwrap_or(&Value::Null),
        asks,
    );
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| ".".to_string());
    log::debug!(target: "gray_timing", "sidecar spawn name={} elapsed_ms={}", manifest.name, started.elapsed().as_millis());
    Ok((
        manifest,
        Live {
            raw_manifest: result,
            transport,
            cwd,
            asks,
            dynamic,
        },
    ))
}

impl SidecarPlugin {
    fn note_context_oversize(&self) {
        if !self
            .context_oversize_logged
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            log::warn!(target: "gray_plugin", "sidecar context/build skipped: session exceeds the {MAX_FRAME}-byte frame cap; plugin context is unavailable for this session");
        }
    }

    pub fn raw_manifest(&self) -> &Value {
        static NULL: Value = Value::Null;
        self.live.get().map_or(&NULL, |l| &l.raw_manifest)
    }

    pub async fn spawn(argv: Vec<String>) -> anyhow::Result<Self> {
        let links = Links::default();
        let tools = Arc::default();
        let (manifest, live) = start(&argv, &links, &tools).await?;
        let plugin = Self {
            manifest,
            argv,
            live: tokio::sync::OnceCell::new(),
            deferred: false,
            links,
            tools,
            session_id: std::sync::Mutex::new(String::new()),
            global: std::sync::atomic::AtomicBool::new(false),
            context_oversize_logged: std::sync::atomic::AtomicBool::new(false),
            self_ref: std::sync::Weak::new(),
        };
        plugin.wire(&live);
        let _ = plugin.live.set(live);
        Ok(plugin)
    }

    pub fn lazy(argv: Vec<String>, manifest: Manifest) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            manifest,
            argv,
            live: tokio::sync::OnceCell::new(),
            deferred: true,
            links: Links::default(),
            tools: Arc::default(),
            session_id: std::sync::Mutex::new(String::new()),
            global: std::sync::atomic::AtomicBool::new(false),
            context_oversize_logged: std::sync::atomic::AtomicBool::new(false),
            self_ref: me.clone(),
        })
    }

    async fn live(&self) -> Result<&Live, String> {
        self.live
            .get_or_try_init(|| async {
                let (_, live) = start(&self.argv, &self.links, &self.tools)
                    .await
                    .map_err(|e| e.to_string())?;
                self.wire(&live);
                Ok(live)
            })
            .await
    }

    fn wire(&self, live: &Live) {
        let dynamic = live.dynamic;
        self.install_notify_handler(live);
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let transport = Arc::downgrade(&live.transport);
            let tools = Arc::downgrade(&self.tools);
            let asks = live.asks;
            let name = self.manifest.name.clone();
            self.set_on_respawn(Arc::new(move || {
                let (Some(transport), Some(tools)) = (transport.upgrade(), tools.upgrade()) else {
                    return;
                };
                let name = name.clone();
                rt.spawn(async move {
                    match transport.request("plugin/manifest", None, HOST_TTL).await {
                        Ok(manifest) => {
                            crate::set_dynamic_commands(&name, &manifest_commands(&manifest))
                        }
                        Err(e) => {
                            log::warn!(target: "gray_plugin", "{name}: manifest refresh after restart failed: {e}");
                        }
                    }
                    if dynamic
                        && let Err(e) = refresh_tools_into(&transport, &tools, asks).await
                    {
                        log::warn!(target: "gray_plugin", "{name}: plugin/tools refresh after restart failed: {e}");
                    }
                });
            }));
        }
        if dynamic {
            {
                let transport = Arc::downgrade(&live.transport);
                let tools = Arc::downgrade(&self.tools);
                let asks = live.asks;
                let name = self.manifest.name.clone();
                dynamic_refreshers().push(Arc::new(move || {
                    let (Some(t), Some(tl)) = (transport.upgrade(), tools.upgrade()) else {
                        return Box::pin(async { false });
                    };
                    let name = name.clone();
                    Box::pin(async move {
                        if let Err(e) = refresh_tools_into(&t, &tl, asks).await {
                            log::warn!(target: "gray_plugin", "{name}: plugin/tools refresh failed: {e}");
                        }
                        true
                    })
                }));
            }

            let transport = Arc::downgrade(&live.transport);
            let tools = Arc::downgrade(&self.tools);
            let asks = live.asks;
            let name = self.manifest.name.clone();
            tokio::spawn(async move {
                let (Some(transport), Some(tools)) = (transport.upgrade(), tools.upgrade()) else {
                    return;
                };
                if let Err(e) = refresh_tools_into(&transport, &tools, asks).await {
                    log::warn!(target: "gray_plugin", "{name}: plugin/tools refresh after spawn failed: {e}");
                }
            });
        }
    }

    pub fn is_dynamic(&self) -> bool {
        self.manifest.protocol.as_deref() == Some(DYNAMIC_PROTOCOL)
    }

    pub async fn refresh_tools(&self) -> anyhow::Result<usize> {
        if !self.is_dynamic() {
            return Ok(self.tools.read().unwrap_or_else(|e| e.into_inner()).len());
        }
        let live = self.live().await.map_err(anyhow::Error::msg)?;
        refresh_tools_into(&live.transport, &self.tools, live.asks).await
    }

    fn install_notify_handler(&self, live: &Live) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };

        let dynamic = live.dynamic;
        let transport = Arc::downgrade(&live.transport);
        let tools = Arc::downgrade(&self.tools);
        let asks = live.asks;
        let name = self.manifest.name.clone();
        let pending = Arc::new(AtomicBool::new(false));
        let commands_pending = Arc::new(AtomicBool::new(false));
        self.set_notify_handler(Arc::new(move |method, _params| {
            if method == HOST_COMMANDS_CHANGED {
                if commands_pending.swap(true, Ordering::SeqCst) {
                    return;
                }
                let Some(transport) = transport.upgrade() else {
                    return;
                };
                let (commands_pending, name) = (commands_pending.clone(), name.clone());
                rt.spawn(async move {
                    tokio::time::sleep(TOOLS_CHANGED_DEBOUNCE).await;
                    commands_pending.store(false, Ordering::SeqCst);
                    match transport.request("plugin/manifest", None, HOST_TTL).await {
                        Ok(manifest) => {
                            crate::set_dynamic_commands(&name, &manifest_commands(&manifest))
                        }
                        Err(e) => {
                            log::warn!(target: "gray_plugin", "{name}: command refresh failed: {e}");
                        }
                    }
                });
                return;
            }
            if method != HOST_TOOLS_CHANGED || !dynamic {
                return;
            }
            TOOLS_CHANGE_EPOCH.fetch_add(1, Ordering::SeqCst);
            if transport.upgrade().is_none() || tools.upgrade().is_none() {
                return;
            }
            if pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let (transport, tools, pending, name) = (
                transport.clone(),
                tools.clone(),
                pending.clone(),
                name.clone(),
            );
            rt.spawn(async move {
                tokio::time::sleep(TOOLS_CHANGED_DEBOUNCE).await;
                pending.store(false, Ordering::SeqCst);
                let (Some(transport), Some(tools)) = (transport.upgrade(), tools.upgrade()) else {
                    return;
                };
                if let Err(e) = refresh_tools_into(&transport, &tools, asks).await {
                    log::warn!(target: "gray_plugin", "{name}: plugin/tools refresh failed: {e}");
                }
            });
        }));
    }

    fn pinned_sid(&self) -> String {
        self.session_id.lock().expect("session_id").clone()
    }

    pub async fn shutdown(&self, grace: Duration) {
        let Some(live) = self.live.get() else {
            return;
        };
        let _ = live
            .transport
            .send_notification("plugin/shutdown", json!({"reason": "session_end"}))
            .await;
        let mut child = live.transport.child.lock().await;
        let _ = timeout(grace, child.wait()).await;
        let _ = child.kill().await;
    }

    pub fn set_capabilities(&self, granted: Vec<String>) {
        let mut set = self.links.grants.lock().unwrap_or_else(|e| e.into_inner());
        *set = granted
            .into_iter()
            .filter(|c| !c.trim().is_empty())
            .collect();
    }

    pub fn capabilities(&self) -> Vec<String> {
        self.links
            .grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn require_provider_credentials(&self) -> Result<(), ProviderRpcError> {
        if self
            .capabilities()
            .iter()
            .any(|capability| capability == PROVIDER_CREDENTIALS)
        {
            Ok(())
        } else {
            Err(ProviderRpcError::CapabilityMissing(
                PROVIDER_CREDENTIALS.to_owned(),
            ))
        }
    }

    async fn provider_rpc(
        &self,
        method: &str,
        params: Value,
        ttl: Duration,
    ) -> Result<Value, ProviderRpcError> {
        self.require_provider_credentials()?;
        let live = self.live().await.map_err(ProviderRpcError::Unavailable)?;
        let value = live
            .transport
            .request_sensitive(method, Some(params), ttl)
            .await
            .map_err(|error| ProviderRpcError::Unavailable(error.to_string()))?;
        if let Some(error) = value.get("error") {
            let failure = serde_json::from_value(error.clone()).map_err(|_| {
                ProviderRpcError::Protocol("provider RPC returned an invalid error".into())
            })?;
            return Err(ProviderRpcError::Rpc(failure));
        }
        Ok(value)
    }

    pub async fn provider_auth_start(
        &self,
        provider: &str,
        auth_method: &str,
    ) -> Result<ProviderAuthStart, ProviderRpcError> {
        let value = self
            .provider_rpc(
                "provider/auth/start",
                json!({"provider": provider, "auth_method": auth_method}),
                Duration::from_secs(10),
            )
            .await?;
        serde_json::from_value(value)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider auth start".into()))
    }

    pub async fn provider_auth_poll(
        &self,
        operation_id: &str,
    ) -> Result<ProviderAuthPoll, ProviderRpcError> {
        let value = self
            .provider_rpc(
                "provider/auth/poll",
                json!({"operation_id": operation_id}),
                Duration::from_secs(10),
            )
            .await?;
        parse_auth_poll(value)
    }

    pub async fn provider_auth_cancel(&self, operation_id: &str) -> Result<(), ProviderRpcError> {
        self.provider_rpc(
            "provider/auth/cancel",
            json!({"operation_id": operation_id}),
            Duration::from_secs(10),
        )
        .await?;
        Ok(())
    }

    pub async fn provider_auth_refresh(
        &self,
        request: &ProviderRefreshRequest,
    ) -> Result<CredentialMaterial, ProviderRpcError> {
        let params = serde_json::to_value(request)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider refresh request".into()))?;
        let value = self
            .provider_rpc("provider/auth/refresh", params, Duration::from_secs(30))
            .await?;
        parse_credential_material(value)
    }

    pub async fn provider_auth_revoke(
        &self,
        request: &ProviderRevokeRequest,
    ) -> Result<ProviderRevokeResult, ProviderRpcError> {
        let params = serde_json::to_value(request)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider revoke request".into()))?;
        let value = self
            .provider_rpc("provider/auth/revoke", params, Duration::from_secs(10))
            .await?;
        match value.get("status").and_then(Value::as_str) {
            Some("revoked") => Ok(ProviderRevokeResult::Revoked),
            Some("unsupported") => Ok(ProviderRevokeResult::Unsupported),
            _ => match serde_json::from_value(value) {
                Ok(result) => Ok(result),
                Err(_) => Err(ProviderRpcError::Protocol(
                    "invalid provider revoke result".into(),
                )),
            },
        }
    }

    pub async fn provider_models(
        &self,
        request: &ProviderModelsRequest,
    ) -> Result<ProviderModelCatalog, ProviderRpcError> {
        let params = serde_json::to_value(request)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider models request".into()))?;
        let value = self
            .provider_rpc("provider/models", params, Duration::from_secs(30))
            .await?;
        serde_json::from_value(value)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider model catalog".into()))
    }

    pub async fn provider_chat(
        &self,
        request: &ProviderChatRequest,
    ) -> Result<ProviderChatResult, ProviderRpcError> {
        let params = serde_json::to_value(request)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider chat request".into()))?;
        let value = self
            .provider_rpc("provider/chat", params, PROVIDER_CHAT_TTL)
            .await?;
        serde_json::from_value(value)
            .map_err(|_| ProviderRpcError::Protocol("invalid provider chat result".into()))
    }

    pub async fn set_host_handler(&self, handler: HostHandler) {
        *self.links.host_handler.lock().await = Some(handler);
    }

    pub fn set_notify_handler(&self, handler: NotifyHandler) {
        *self.links.notify.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }

    pub fn set_on_respawn(&self, handler: RespawnHandler) {
        *self
            .links
            .on_respawn
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }
}

fn parse_auth_poll(value: Value) -> Result<ProviderAuthPoll, ProviderRpcError> {
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .ok_or_else(|| ProviderRpcError::Protocol("invalid provider auth state".into()))?;
    match state {
        "pending" => Ok(ProviderAuthPoll::Pending {
            retry_after_ms: value.get("retry_after_ms").and_then(Value::as_u64),
            verification_uri: value
                .get("verification_uri")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|uri| !uri.is_empty())
                .map(str::to_string),
        }),
        "completed" => {
            let credential = value
                .get("credential")
                .cloned()
                .ok_or_else(|| ProviderRpcError::Protocol("invalid provider auth state".into()))?;
            Ok(ProviderAuthPoll::Completed(parse_credential_material(
                credential,
            )?))
        }
        "failed" => {
            let failure = value
                .get("error")
                .cloned()
                .ok_or_else(|| ProviderRpcError::Protocol("invalid provider auth state".into()))?;
            serde_json::from_value(failure)
                .map(ProviderAuthPoll::Failed)
                .map_err(|_| ProviderRpcError::Protocol("invalid provider auth state".into()))
        }
        "cancelled" => Ok(ProviderAuthPoll::Cancelled),
        "operation_lost" => Ok(ProviderAuthPoll::OperationLost),
        _ => Err(ProviderRpcError::Protocol(
            "invalid provider auth state".into(),
        )),
    }
}

fn parse_credential_material(value: Value) -> Result<CredentialMaterial, ProviderRpcError> {
    let value = value.get("credential").cloned().unwrap_or(value);
    serde_json::from_value(value)
        .map_err(|_| ProviderRpcError::Protocol("invalid provider credential".into()))
}

#[async_trait]
impl Plugin for SidecarPlugin {
    fn capabilities(&self) -> Vec<String> {
        SidecarPlugin::capabilities(self)
    }

    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        if !self.deferred {
            return self.tools.read().unwrap_or_else(|e| e.into_inner()).clone();
        }
        self.manifest
            .tools
            .iter()
            .map(|def| {
                Arc::new(LazyTool {
                    def: def.clone(),
                    owner: self.self_ref.clone(),
                }) as Arc<dyn Tool>
            })
            .collect()
    }
    fn set_session_id(&self, id: &str) {
        *self.session_id.lock().expect("session_id") = id.to_string();
    }
    fn is_global(&self) -> bool {
        self.global.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn set_global(&self, global: bool) {
        self.global
            .store(global, std::sync::atomic::Ordering::Relaxed);
    }
    async fn prompt_context(&self, cwd: &str) -> Option<String> {
        if !self.manifest.claims("prompt/context") {
            return None;
        }
        let live = self.live().await.ok()?;
        let params = json!({"cwd": cwd, "session": session_json(&self.pinned_sid(), cwd)});
        let v = live
            .transport
            .request("prompt/context", Some(params), HOST_TTL)
            .await
            .ok()?;
        v.get("text")
            .and_then(|t| t.as_str())
            .filter(|t| !t.is_empty())
            .map(|t| t.to_string())
    }
    async fn tool_before(&self, name: &str, args: &Value) -> ToolBefore {
        if !self.manifest.claims("tool/before") {
            return ToolBefore::Allow;
        }
        let live = match self.live().await {
            Ok(live) => live,
            Err(e) => {
                log::warn!(target: "gray_plugin", "lazy sidecar {} spawn for tool/before failed: {e}", self.manifest.name);
                return ToolBefore::Deny(format!(
                    "plugin '{}' policy check failed to start ({:.160}); tool not executed — retry may succeed",
                    self.manifest.name,
                    e.to_string()
                ));
            }
        };
        let params = json!({"name": name, "args": args, "session": session_json(&self.pinned_sid(), &live.cwd)});
        let ttl = if live.asks { ASK_TTL } else { HOST_TTL };
        let mut res = live
            .transport
            .request("tool/before", Some(params.clone()), ttl)
            .await;

        if matches!(&res, Err(e) if e.to_string().contains("closed stdout")) {
            res = live
                .transport
                .request("tool/before", Some(params), ttl)
                .await;
        }
        match res {
            Ok(v) => ToolBefore::from_result(&v),
            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar {} tool/before failed: {e}", self.manifest.name);
                ToolBefore::Deny(format!(
                    "plugin '{}' policy check failed ({:.160}); tool not executed — retry may succeed",
                    self.manifest.name,
                    e.to_string()
                ))
            }
        }
    }
    async fn input_submit(&self, text: &str) -> InputSubmit {
        if !self.manifest.claims("input/submit") {
            return InputSubmit::Pass;
        }
        let Ok(live) = self.live().await else {
            return InputSubmit::Pass;
        };
        let params = json!({"text": text, "session": session_json(&self.pinned_sid(), &live.cwd)});
        let ttl = if live.asks { ASK_TTL } else { HOST_TTL };
        match live
            .transport
            .request("input/submit", Some(params), ttl)
            .await
        {
            Ok(v) => InputSubmit::from_result(&v),

            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar input/submit failed: {e}");
                InputSubmit::Pass
            }
        }
    }
    async fn input_key(&self, press: &KeyPress) -> Option<KeyReply> {
        if !self.manifest.claims("input/key") {
            return None;
        }
        let live = self.live().await.ok()?;
        if !live.transport.ensure_alive(true).await {
            return None;
        }
        let mut params = press.to_json();
        params["session"] = session_json(&self.pinned_sid(), &live.cwd);
        let v = live
            .transport
            .request("input/key", Some(params), KEY_TTL)
            .await
            .ok()?;
        KeyReply::from_result(&v)
    }
    async fn input_mention(&self, query: &str) -> Vec<Mention> {
        if !self.manifest.claims("input/mention") {
            return Vec::new();
        }
        let Ok(live) = self.live().await else {
            return Vec::new();
        };
        if !live.transport.ensure_alive(true).await {
            return Vec::new();
        }
        let params =
            json!({"query": query, "session": session_json(&self.pinned_sid(), &live.cwd)});
        match live
            .transport
            .request("input/mention", Some(params), HOST_TTL)
            .await
        {
            Ok(v) => Mention::list_from_result(&v),
            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar {} input/mention failed: {e}", self.manifest.name);
                Vec::new()
            }
        }
    }
    async fn agent_before_start(&self) -> Option<String> {
        if !self.manifest.claims("agent/before_start") {
            return None;
        }
        let live = self.live().await.ok()?;
        let params = json!({"session": session_json(&self.pinned_sid(), &live.cwd)});
        let ttl = if live.asks { ASK_TTL } else { HOST_TTL };
        let v = live
            .transport
            .request("agent/before_start", Some(params), ttl)
            .await
            .ok()?;
        v.get("text")
            .and_then(|t| t.as_str())
            .filter(|t| !t.is_empty())
            .map(|t| t.to_string())
    }
    async fn context_build(&self, messages: &[Message]) -> Option<Vec<Message>> {
        if !self.manifest.claims("context/build") {
            return None;
        }
        let live = self.live().await.ok()?;

        let session = session_json(&self.pinned_sid(), &live.cwd);
        if context_frame_floor(messages) + serialized_len(&session) + 128 > MAX_FRAME {
            self.note_context_oversize();
            return None;
        }

        let (mut wire, media) = scrub_media_for_frame(messages);
        let (text, frame_len) = scrub_text_for_frame(&mut wire, &session);
        if frame_len + 128 > MAX_FRAME {
            self.note_context_oversize();
            return None;
        }
        let params = json!({"messages": wire, "session": session});
        let ttl = if live.asks { ASK_TTL } else { HOST_TTL };
        match live
            .transport
            .request("context/build", Some(params), ttl)
            .await
        {
            Ok(v) => match v.get("messages") {
                Some(m) => match serde_json::from_value::<Vec<Message>>(m.clone()) {
                    Ok(msgs) => Some(restore_media(restore_text(msgs, &text), &media)),
                    Err(e) => {
                        log::warn!(target: "gray_plugin", "sidecar context/build reply unparseable: {e}");
                        None
                    }
                },

                None => None,
            },
            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar context/build failed: {e}");
                None
            }
        }
    }

    async fn tool_after(&self, name: &str, output: &ToolOutput) -> Option<ToolOutput> {
        if !self.manifest.claims("tool/after") {
            return None;
        }
        let live = match self.live().await {
            Ok(live) => live,
            Err(e) if self.manifest.requires("tool/after") => {
                return Some(self.manifest.tool_after_withheld(&e));
            }
            Err(_) => return None,
        };
        let params = json!({"name": name, "content": output.content, "is_error": output.is_error, "session": session_json(&self.pinned_sid(), &live.cwd)});
        let ttl = if live.asks { ASK_TTL } else { HOST_TTL };
        let required = self.manifest.requires("tool/after");
        let v = match live
            .transport
            .request("tool/after", Some(params), ttl)
            .await
        {
            Ok(v) => v,
            Err(e) if required => return Some(self.manifest.tool_after_withheld(&e.to_string())),
            Err(_) => return None,
        };
        if required && (v.is_null() || v.get("error").is_some()) {
            let reason = v
                .get("error")
                .map_or("no result".to_string(), Value::to_string);
            return Some(self.manifest.tool_after_withheld(&reason));
        }
        let content = v.get("content").and_then(|c| c.as_str());
        let is_error = v.get("is_error").and_then(|e| e.as_bool());
        if content.is_none() && is_error.is_none() {
            return None;
        }
        let mut out = output.clone();
        if let Some(c) = content {
            out.content = c.to_string();
        }
        if let Some(e) = is_error {
            out.is_error = e;
        }
        Some(out)
    }
    async fn run_command(
        &self,
        name: &str,
        argv: Vec<String>,
        raw: Option<String>,
    ) -> Option<CommandOutcome> {
        if !self.manifest.commands.iter().any(|c| c == name)
            && !self.manifest.subcommands.iter().any(|c| c == name)
            && !crate::dynamic_commands()
                .iter()
                .any(|(p, n, _)| *p == self.manifest.name && name.trim_start_matches('/') == n)
        {
            return None;
        }
        let live = match self.live().await {
            Ok(live) => live,
            Err(e) => {
                return Some(CommandOutcome::Say(format!(
                    "plugin {} failed to start: {e}",
                    self.manifest.name
                )));
            }
        };
        let params = json!({"name": name, "argv": argv, "raw": raw, "same_chat": true, "session": session_json(&self.pinned_sid(), &live.cwd)});
        let v = match live
            .transport
            .request("command/run", Some(params), HOST_TTL)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                return Some(CommandOutcome::Say(format!(
                    "plugin {} command {name} failed: {e:#}",
                    self.manifest.name
                )));
            }
        };
        if let Some(err) = command_error_text(&v) {
            return Some(CommandOutcome::Say(format!(
                "{}: {err}",
                self.manifest.name
            )));
        }
        command_outcome(&v, &live.transport.argv)
    }
    async fn on_event(&self, e: CoreEvent) {
        if !self.manifest.claims(e.hook_name()) {
            return;
        }
        let Ok(live) = self.live().await else {
            return;
        };
        let session = session_json(&self.pinned_sid(), &live.cwd);
        let params = match &e {
            CoreEvent::PreTool { name, args } => {
                json!({"type": "pre_tool", "name": name, "args": args, "session": session})
            }
            CoreEvent::PostTool { name, output } => {
                json!({"type": "post_tool", "name": name, "content": output.content, "is_error": output.is_error, "session": session})
            }
            CoreEvent::TurnEnd { usage, info } => {
                let mut v = json!({
                    "type": "turn_end",
                    "usage": usage,
                    "session": session,
                    "session_id": info.session_id,
                    "interactive": info.interactive,
                    "focused": info.focused,
                    "took_ms": info.took_ms,
                });
                if let Some(err) = &info.error {
                    v["error"] = json!(err);
                }
                v
            }
            CoreEvent::SessionStart { interactive } => {
                json!({"type": "session_start", "interactive": interactive, "session": session})
            }
            CoreEvent::UserReturn { away_secs } => {
                json!({"type": "user_return", "away_secs": away_secs, "session": session})
            }
        };
        let name = self.manifest.name.clone();

        if !live
            .transport
            .send_notification("event/notify", params)
            .await
        {
            log::warn!(target: "gray_plugin", "sidecar {name} hook failed, skipping");
        }
    }
    async fn shutdown(&self) {
        self.shutdown(Duration::from_secs(2)).await;
    }
}

type PulledMedia<'a> = Vec<Vec<(usize, &'a gray_core::message::ContentBlock)>>;

fn scrub_media_for_frame(messages: &[Message]) -> (Vec<Message>, PulledMedia<'_>) {
    let mut pulled_all = Vec::with_capacity(messages.len());
    let wire = messages
        .iter()
        .map(|m| {
            let mut pulled = Vec::new();
            let content = m
                .content
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    if matches!(
                        b,
                        gray_core::message::ContentBlock::Image { .. }
                            | gray_core::message::ContentBlock::Media { .. }
                    ) {
                        pulled.push((i, b));
                        gray_core::message::ContentBlock::Text {
                            text: "[media omitted from context/build payload]".to_string(),
                        }
                    } else {
                        b.clone()
                    }
                })
                .collect();
            pulled_all.push(pulled);
            Message {
                role: m.role,
                content,
                injected: m.injected,
            }
        })
        .collect();
    (wire, pulled_all)
}

fn restore_media(
    mut msgs: Vec<Message>,
    media: &[Vec<(usize, &gray_core::message::ContentBlock)>],
) -> Vec<Message> {
    if msgs.len() != media.len() {
        return msgs;
    }
    for (m, pulled) in msgs.iter_mut().zip(media.iter()) {
        for &(idx, block) in pulled {
            let pos = idx.min(m.content.len());
            if matches!(
                m.content.get(pos),
                Some(gray_core::message::ContentBlock::Text { .. })
            ) {
                m.content[pos] = block.clone();
            } else {
                m.content.insert(pos, block.clone());
            }
        }
    }
    msgs
}

const MIN_STUB_BYTES: usize = 256;

fn context_frame_floor(messages: &[Message]) -> usize {
    let mut total = 64usize;
    for m in messages {
        total += 64;
        for b in &m.content {
            total += match b {
                gray_core::message::ContentBlock::Text { text } => {
                    text.len().min(MIN_STUB_BYTES + 64)
                }
                gray_core::message::ContentBlock::ToolResult { content, .. } => {
                    content.len().min(MIN_STUB_BYTES + 64)
                }
                gray_core::message::ContentBlock::ToolUse { args, .. } => {
                    serialized_len(args).min(MIN_STUB_BYTES + 64)
                }
                thinking @ gray_core::message::ContentBlock::Thinking { .. } => {
                    serialized_len(thinking).min(MIN_STUB_BYTES + 64)
                }
                _ => 128,
            };
        }
    }
    total
}

fn serialized_len<T: serde::Serialize + ?Sized>(v: &T) -> usize {
    serde_json::to_string(v).map(|s| s.len()).unwrap_or(0)
}

fn largest_scrubbable(wire: &[Message]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for (mi, m) in wire.iter().enumerate() {
        for (bi, b) in m.content.iter().enumerate() {
            let size = match b {
                gray_core::message::ContentBlock::Text { text } => text.len(),
                gray_core::message::ContentBlock::ToolResult { content, .. } => content.len(),
                gray_core::message::ContentBlock::ToolUse { args, .. } => serialized_len(args),
                thinking @ gray_core::message::ContentBlock::Thinking { .. } => {
                    serialized_len(thinking)
                }
                _ => 0,
            };
            if size >= MIN_STUB_BYTES && best.is_none_or(|(.., n)| size > n) {
                best = Some((mi, bi, size));
            }
        }
    }
    best.map(|(mi, bi, _)| (mi, bi))
}

#[allow(clippy::type_complexity)]
fn scrub_text_for_frame(
    wire: &mut Vec<Message>,
    session: &Value,
) -> (
    Vec<Vec<(usize, gray_core::message::ContentBlock, String)>>,
    usize,
) {
    let mut pulled: Vec<Vec<(usize, gray_core::message::ContentBlock, String)>> =
        wire.iter().map(|_| Vec::new()).collect();
    let mut frame_len = serialized_len(&json!({"messages": &*wire, "session": session}));

    while frame_len + 128 > MAX_FRAME {
        let Some((mi, bi)) = largest_scrubbable(wire) else {
            break;
        };
        let original = wire[mi].content[bi].clone();
        let stub = format!(
            "[{} bytes elided — context/build frame cap]",
            serialized_len(&original)
        );
        let stub_block = gray_core::message::ContentBlock::Text { text: stub.clone() };
        let saved = serialized_len(&original).saturating_sub(serialized_len(&stub_block));
        wire[mi].content[bi] = stub_block;
        pulled[mi].push((bi, original, stub));
        frame_len = frame_len.saturating_sub(saved);
    }
    (pulled, frame_len)
}

fn restore_text(
    mut msgs: Vec<Message>,
    pulled: &[Vec<(usize, gray_core::message::ContentBlock, String)>],
) -> Vec<Message> {
    if msgs.len() != pulled.len() {
        return msgs;
    }
    for (m, stubs) in msgs.iter_mut().zip(pulled.iter()) {
        for (idx, original, stub) in stubs {
            if let Some(gray_core::message::ContentBlock::Text { text }) = m.content.get(*idx)
                && text == stub
            {
                m.content[*idx] = original.clone();
            }
        }
    }
    msgs
}

struct LazyTool {
    def: ToolDef,
    owner: std::sync::Weak<SidecarPlugin>,
}

#[async_trait]
impl Tool for LazyTool {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn def(&self) -> ToolDef {
        self.def.clone()
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let Some(owner) = self.owner.upgrade() else {
            return ToolOutput::error(format!("plugin tool {} unloaded", self.def.name));
        };
        let name = self.def.name.clone();
        if let Err(e) = owner.live().await {
            return ToolOutput::error(format!(
                "plugin {} failed to start for {name}: {e}",
                owner.manifest.name
            ));
        }
        let tool = owner
            .tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|t| t.def().name == name)
            .cloned();
        let Some(tool) = tool else {
            return ToolOutput::error(format!("plugin tool {name} not found after spawn"));
        };
        tool.execute(ctx, args).await
    }
}

struct SidecarTool {
    def: ToolDef,
    transport: Arc<Transport>,

    asks: bool,
    timeout_secs: Option<u64>,
}

impl SidecarTool {
    fn new(def: ToolDef, transport: Arc<Transport>, asks: bool, timeout_secs: Option<u64>) -> Self {
        Self {
            def,
            transport,
            asks,
            timeout_secs,
        }
    }
}

#[async_trait]
impl Tool for SidecarTool {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn def(&self) -> ToolDef {
        self.def.clone()
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let name = self.def.name.clone();
        let cwd = ctx.cwd.to_string_lossy().into_owned();
        let sid = ctx.session_id.as_deref().unwrap_or("");
        log::debug!(target: "gray_plugin", "plugin tool call: {name} (plugin-provided, session {sid})");
        let params = json!({"name": name, "args": args, "session": session_json(sid, &cwd)});
        let ttl = self
            .timeout_secs
            .map(Duration::from_secs)
            .unwrap_or_else(|| if self.asks { ASK_TOOL_TTL } else { HOST_TTL });
        let transport = self.transport.clone();
        let cancel = ctx.cancel.clone();
        let call =
            tokio::spawn(async move { transport.request("tool/call", Some(params), ttl).await });
        let outcome = tokio::select! {
            r = call => r.unwrap_or_else(|e| Err(anyhow::anyhow!("sidecar task join failed: {e}"))),
            _ = cancel.cancelled() => {
                let name = self.def.name.clone();
                let cwd = ctx.cwd.to_string_lossy().into_owned();
                let sid = ctx.session_id.as_deref().unwrap_or("").to_string();
                let t = self.transport.clone();
                tokio::spawn(async move {
                    t.send_notification(
                        "tool/cancel",
                        json!({"name": name, "session": session_json(&sid, &cwd)}),
                    )
                    .await;
                });
                return ToolOutput::error("cancelled by user");
            }
        };
        match outcome {
            Ok(v) => {
                let is_error = v.get("is_error").and_then(|b| b.as_bool()).unwrap_or(false);
                let content = v.get("content").and_then(|c| c.as_str());
                let usage = v
                    .get("usage")
                    .and_then(|u| serde_json::from_value::<gray_core::event::Usage>(u.clone()).ok())
                    .map(Box::new);
                match (is_error, content) {
                    (true, c) => {
                        let mut out = gray_core::tool_out::fail(c.unwrap_or_default().to_string());
                        out.usage = usage;
                        out
                    }
                    (false, Some(c)) => {
                        let mut out = gray_core::tool_out::finish(c.to_string());
                        attach_media(&name, &mut out, &v);
                        out.usage = usage;
                        out
                    }

                    (false, None) => ToolOutput::error(format!(
                        "plugin protocol error: {name} reply missing content"
                    )),
                }
            }
            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar {name} tool call failed, skipping: {e}");
                let msg = e.to_string();
                let kind = if msg.contains("timed out") || msg.contains("elapsed") {
                    "timeout"
                } else if msg.contains("closed stdout") || msg.contains("respawn failed") {
                    "crashed"
                } else {
                    "protocol error"
                };
                ToolOutput::error(format!("plugin {kind}: {name}"))
            }
        }
    }
}

fn attach_media(name: &str, out: &mut ToolOutput, reply: &Value) {
    let entries = |key: &str| {
        reply
            .get(key)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    let field = |e: &Value, k: &str| e.get(k).and_then(|s| s.as_str()).map(str::to_string);
    for e in entries("images") {
        match (field(&e, "mime"), field(&e, "data_base64")) {
            (Some(media_type), Some(data)) => out
                .images
                .push(gray_core::agent::AttachedImage { media_type, data }),
            _ => log::warn!(target: "gray_plugin", "{name}: dropped malformed image entry"),
        }
    }
    for e in entries("media") {
        match (field(&e, "mime"), field(&e, "data_base64")) {
            (Some(media_type), Some(data)) => {
                let fallback = field(&e, "fallback")
                    .filter(|f| !f.is_empty())
                    .map(|f| vec![gray_core::message::ContentBlock::Text { text: f }])
                    .unwrap_or_default();
                out.media.push(gray_core::agent::AttachedMedia {
                    media_type,
                    data,
                    fallback,
                })
            }
            _ => log::warn!(target: "gray_plugin", "{name}: dropped malformed media entry"),
        }
    }
}

fn command_error_text(v: &Value) -> Option<String> {
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let detail = |value: &Value| {
        let message = value.get("message").and_then(text);
        let code = value.get("code").and_then(|c| match c {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
        message.or(code)
    };
    if let Some(error) = v.get("error").filter(|e| !e.is_null()) {
        return text(error)
            .or_else(|| detail(error))
            .or_else(|| Some(error.to_string()));
    }
    if v.get("text").and_then(text).is_some() {
        return None;
    }
    v.get("message").and_then(text)
}

pub(crate) fn command_outcome(v: &Value, plugin_argv: &[String]) -> Option<CommandOutcome> {
    let field = |k: &str| v.get(k).and_then(|t| t.as_str()).filter(|t| !t.is_empty());
    if v.get("theme_picker").and_then(Value::as_bool) == Some(true) {
        return Some(CommandOutcome::HostPicker {
            kind: "theme".into(),
            arg: String::new(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(key) = field("composer_action") {
        return Some(CommandOutcome::HostPicker {
            kind: "action".into(),
            arg: key.to_string(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(args) = v.get("terminal").and_then(Value::as_array)
        && !plugin_argv.is_empty()
    {
        let args = args.iter().filter_map(|a| a.as_str().map(str::to_string));
        return Some(CommandOutcome::Terminal {
            argv: plugin_argv.iter().cloned().chain(args).collect(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(row) = field("model_picker") {
        return Some(CommandOutcome::HostPicker {
            kind: "model".into(),
            arg: row.to_string(),
            text: None,
        });
    }
    if let Some(cmd) = field("slash").filter(|c| c.starts_with('/')) {
        return Some(CommandOutcome::HostPicker {
            kind: "slash".into(),
            arg: cmd.to_string(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(p) = field("prompt") {
        return Some(CommandOutcome::Prompt(p.to_string()));
    }
    if let Some(spec) = v
        .get("card")
        .and_then(|c| serde_json::from_value::<gray_core::agent::CardSpec>(c.clone()).ok())
    {
        return Some(CommandOutcome::Card {
            spec,
            text: field("text").unwrap_or_default().to_string(),
        });
    }
    if let Some(spec) = v.get("panel") {
        return Some(match serde_json::from_value::<PanelSpec>(spec.clone()) {
            Ok(spec) => CommandOutcome::Panel(spec),
            Err(e) => match field("text") {
                Some(t) => CommandOutcome::Say(t.to_string()),
                None => CommandOutcome::Say(format!("invalid panel result: {e}")),
            },
        });
    }
    if let Some(spec) = v.get("picker") {
        return Some(match serde_json::from_value::<PickerSpec>(spec.clone()) {
            Ok(spec) => CommandOutcome::Picker(spec),
            Err(e) => match field("text") {
                Some(t) => CommandOutcome::Say(t.to_string()),
                None => CommandOutcome::Say(format!("invalid picker result: {e}")),
            },
        });
    }
    field("text").map(|t| CommandOutcome::Say(t.to_string()))
}

type DynRefresher = Arc<
    dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> + Send + Sync,
>;

fn dynamic_refreshers() -> std::sync::MutexGuard<'static, Vec<DynRefresher>> {
    static REFRESHERS: std::sync::OnceLock<std::sync::Mutex<Vec<DynRefresher>>> =
        std::sync::OnceLock::new();
    REFRESHERS
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub async fn refresh_dynamic_tools() {
    static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _gate = GATE.lock().await;
    let fns: Vec<DynRefresher> = dynamic_refreshers().clone();
    let mut set = tokio::task::JoinSet::new();
    for (i, f) in fns.iter().enumerate() {
        let f = f.clone();
        set.spawn(async move {
            let alive = tokio::time::timeout(std::time::Duration::from_secs(3), f())
                .await
                .unwrap_or(true);
            (i, alive)
        });
    }
    let mut alive = vec![true; fns.len()];
    while let Some(res) = set.join_next().await {
        if let Ok((i, a)) = res {
            alive[i] = a;
        }
    }
    let n = fns.len();
    let mut idx = 0;
    dynamic_refreshers().retain(|_| {
        let keep = idx >= n || alive[idx];
        idx += 1;
        keep
    });
}
