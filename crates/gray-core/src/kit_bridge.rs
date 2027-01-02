use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::agent::{
    HostedShell, PluginHooks, ToolBefore, ToolContext, ToolExecutor, ToolOutput, ToolOutputHook,
    ToolOutputSink,
};
use crate::kit;
use crate::message::ToolDef;

const MAX_CARRIED_ATTACHMENTS: usize = 8;
const MAX_SHELL_CALLS: usize = 1024;
const RUNNER: &str = " kit --shell ";
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

static SHELL_CALLS: Mutex<Vec<ShellCall>> = Mutex::new(Vec::new());

#[derive(Clone)]
struct ShellCall {
    id: String,
    command: String,
    timeout: Option<u64>,
    ran: bool,
}

fn shell_calls() -> std::sync::MutexGuard<'static, Vec<ShellCall>> {
    SHELL_CALLS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn original_command(command: &str) -> Option<String> {
    let (_, rest) = command.split_once(RUNNER)?;
    let id = rest.get(..32)?;
    let calls = shell_calls();
    let call = calls.iter().find(|call| call.id == id)?;
    Some(call.command.clone())
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

static BRIDGE_SEQ: AtomicU64 = AtomicU64::new(0);

static SESSION_SHELL: RwLock<Option<SessionShell>> = RwLock::new(None);

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionShell {
    pub vars: Vec<(String, String)>,
    pub path: Vec<PathBuf>,
}

pub fn session_shell() -> Option<SessionShell> {
    SESSION_SHELL.read().ok()?.clone()
}

pub(crate) fn set_session_shell(shell: SessionShell) {
    if let Ok(mut current) = SESSION_SHELL.write() {
        *current = Some(shell);
    }
}

#[derive(Clone)]
pub(crate) struct BridgeState {
    pub(crate) tools: Arc<RwLock<Vec<ToolDef>>>,
    pub(crate) executor: Arc<dyn ToolExecutor>,
    pub(crate) hooks: Arc<RwLock<Vec<Arc<dyn PluginHooks>>>>,
    pub(crate) ctx: Arc<Mutex<Option<ToolContext>>>,
    pub(crate) token: Option<String>,
    pub(crate) carried: Arc<Mutex<ToolOutput>>,
    pub(crate) turn: Arc<AtomicU64>,
    tools_epoch: Arc<Mutex<Option<u64>>>,
    dir: PathBuf,
    gray_bin: String,
    drafts: Arc<Mutex<Vec<(String, String)>>>,
    output: Arc<RwLock<Option<ToolOutputHook>>>,
}

pub(crate) struct KitBridge {
    pub(crate) state: BridgeState,
    dir: PathBuf,
    task: tokio::task::JoinHandle<()>,
    shell: SessionShell,
}

impl Drop for KitBridge {
    fn drop(&mut self) {
        if let Ok(mut current) = SESSION_SHELL.write() {
            current.take_if(|shell| *shell == self.shell);
        }
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl KitBridge {
    pub(crate) fn start(
        tools: Vec<ToolDef>,
        executor: Arc<dyn ToolExecutor>,
        hooks: Vec<Arc<dyn PluginHooks>>,
    ) -> std::io::Result<Self> {
        let seq = BRIDGE_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let dir = std::env::temp_dir().join(format!("gray-kit-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }

        let shim = bin_dir.join("kit");
        std::fs::write(&shim, "#!/bin/sh\nexec \"$GRAY_BIN\" kit \"$@\"\n")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755));
        }

        let gray_bin = crate::paths::gray_exe()
            .map_or_else(|| "gray".to_string(), |p| p.to_string_lossy().into_owned());

        #[cfg(unix)]
        let (sock_addr, token, task, state) = {
            let sock_path = dir.join("kit.sock");
            let listener = tokio::net::UnixListener::bind(&sock_path)?;
            {
                use std::os::unix::fs::PermissionsExt;
                let _ =
                    std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
            }
            let state = BridgeState {
                tools: Arc::new(RwLock::new(tools)),
                executor: Arc::clone(&executor),
                hooks: Arc::new(RwLock::new(hooks)),
                ctx: Arc::new(Mutex::new(None)),
                token: None,
                carried: Arc::new(Mutex::new(ToolOutput::ok(""))),
                turn: Arc::new(AtomicU64::new(0)),
                tools_epoch: Arc::new(Mutex::new(None)),
                dir: dir.clone(),
                gray_bin: gray_bin.clone(),
                drafts: Arc::default(),
                output: Arc::default(),
            };
            let st = state.clone();
            let task = tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        break;
                    };
                    let st = st.clone();
                    tokio::spawn(async move {
                        handle_stream(stream, st).await;
                    });
                }
            });
            (sock_path.to_string_lossy().into_owned(), None, task, state)
        };

        #[cfg(not(unix))]
        let (sock_addr, token, task, state) = {
            let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            std_listener.set_nonblocking(true)?;
            let addr = std_listener.local_addr()?.to_string();
            let listener = tokio::net::TcpListener::from_std(std_listener)?;
            let tok = uuid::Uuid::new_v4().to_string();
            let state = BridgeState {
                tools: Arc::new(RwLock::new(tools)),
                executor: Arc::clone(&executor),
                hooks: Arc::new(RwLock::new(hooks)),
                ctx: Arc::new(Mutex::new(None)),
                token: Some(tok.clone()),
                carried: Arc::new(Mutex::new(ToolOutput::ok(""))),
                turn: Arc::new(AtomicU64::new(0)),
                tools_epoch: Arc::new(Mutex::new(None)),
                dir: dir.clone(),
                gray_bin: gray_bin.clone(),
                drafts: Arc::default(),
                output: Arc::default(),
            };
            let st = state.clone();
            let task = tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        break;
                    };
                    let st = st.clone();
                    tokio::spawn(async move {
                        handle_stream(stream, st).await;
                    });
                }
            });
            (addr, Some(tok), task, state)
        };

        let mut vars = vec![
            ("GRAY_KIT_SOCK".to_string(), sock_addr),
            ("GRAY_BIN".to_string(), gray_bin),
        ];
        if let Some(tok) = token {
            vars.push(("GRAY_KIT_TOKEN".to_string(), tok));
        }
        let shell = SessionShell {
            vars,
            path: vec![bin_dir],
        };
        executor.inject_shell_env(shell.vars.clone(), shell.path.clone());
        set_session_shell(shell.clone());

        Ok(Self {
            state,
            dir,
            task,
            shell,
        })
    }

    pub(crate) fn publish_shell(&self) {
        set_session_shell(self.shell.clone());
    }

    pub(crate) fn sync_tools(&self, tools: &[ToolDef]) {
        if let Ok(mut guard) = self.state.tools.write() {
            *guard = tools.to_vec();
        }
    }

    pub(crate) fn sync_hooks(&self, hooks: &[Arc<dyn PluginHooks>]) {
        if let Ok(mut guard) = self.state.hooks.write() {
            *guard = hooks.to_vec();
        }
    }

    pub(crate) fn sync_output(&self, hook: Option<ToolOutputHook>) {
        if let Ok(mut guard) = self.state.output.write() {
            *guard = hook;
        }
    }

    pub(crate) fn note_draft(&self, id: &str, args: &str) {
        let Ok(args) = serde_json::from_str::<Value>(args) else {
            return;
        };
        if let (Some(command), Ok(mut drafts)) =
            (args["command"].as_str(), self.state.drafts.lock())
        {
            drafts.retain(|(known, _)| known != id);
            drafts.push((id.to_string(), command.to_string()));
        }
    }

    pub(crate) fn set_turn(&self, ctx: Option<ToolContext>) {
        if let Ok(mut guard) = self.state.ctx.lock() {
            self.state.turn.fetch_add(1, Ordering::SeqCst);
            self.state.take_carried();
            if let Ok(mut drafts) = self.state.drafts.lock() {
                drafts.clear();
            }
            *guard = ctx;
        }
    }

    pub(crate) fn attach_carried(&self, output: &mut ToolOutput) {
        merge_attachments(output, self.state.take_carried());
    }
}

impl BridgeState {
    fn active(&self) -> Option<(ToolContext, u64)> {
        let ctx = self.ctx.lock().ok()?;
        Some((ctx.clone()?, self.turn.load(Ordering::SeqCst)))
    }

    fn host_shell(&self, name: &str, mut args: Value) -> Value {
        let hosted = cfg!(unix)
            && name == "bash"
            && args["run_in_background"] != true
            && std::env::var_os("GRAY_NO_JOBS").is_none();
        let command = args["command"].as_str().unwrap_or("");
        if !hosted || command.trim().is_empty() || command.contains(RUNNER) {
            return args;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let call = ShellCall {
            id: id.clone(),
            command: command.to_string(),
            timeout: args["timeout"].as_u64().map(|n| match n {
                1000.. => n.div_ceil(1000),
                _ => n.max(1),
            }),
            ran: false,
        };
        let mut calls = shell_calls();
        let extra = (calls.len() + 1).saturating_sub(MAX_SHELL_CALLS);
        calls.drain(..extra);
        calls.push(call);
        drop(calls);
        args["command"] = json!(format!(
            "GRAY_KIT_SOCK={} {}{RUNNER}{id} && cd \"$(cat {})\"",
            quote(&self.dir.join("kit.sock").to_string_lossy()),
            quote(&self.gray_bin),
            quote(&self.dir.join(&id).to_string_lossy())
        ));
        args
    }

    fn output_sink(&self, command: &str) -> Option<(ToolOutputSink, Arc<Mutex<Option<String>>>)> {
        let hook = self.output.read().ok()?.clone()?;
        let drafts = self.drafts.clone();
        let command = command.to_string();
        let shown = Arc::new(Mutex::new(None::<String>));
        let step = shown.clone();
        let sink = ToolOutputSink {
            id: String::new(),
            hook: Arc::new(move |_, bytes| {
                let mut step = step.lock().unwrap_or_else(|e| e.into_inner());
                if step.is_none() {
                    let mut drafts = drafts.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(at) = drafts.iter().position(|(_, said)| *said == command) {
                        *step = Some(drafts.remove(at).0);
                    }
                }
                if let Some(id) = step.as_deref() {
                    hook(id, bytes);
                }
            }),
        };
        Some((sink, shown))
    }

    async fn run_shell(&self, req: &Value, gone: impl Future<Output = ()>) -> Value {
        let id = req["target"].as_str().unwrap_or("");
        let call = {
            let mut calls = shell_calls();
            let call = calls.iter_mut().find(|call| call.id == id && !call.ran);
            call.map(|call| {
                call.ran = true;
                call.clone()
            })
        };
        let Some(call) = call else {
            return json!({"ok": false, "error": "Gray does not know this command"});
        };
        let Some((mut ctx, _)) = self.active() else {
            return json!({"ok": false, "error": "kit: no active session turn"});
        };
        if let Some(cwd) = req["cwd"].as_str() {
            ctx.cwd = cwd.into();
        }
        let cancel = ctx.cancel.child_token();
        ctx.cancel = cancel.clone();
        let mut args = json!({"command": call.command});
        if let Some(secs) = call.timeout {
            args["timeout"] = json!(secs);
        }
        let report = Arc::new(Mutex::new(HostedShell::default()));
        let run = crate::agent::scope_hosted_shell(
            report.clone(),
            self.executor.execute(&ctx, "bash", args),
        );
        let run = async {
            let Some((sink, shown)) = self.output_sink(&call.command) else {
                return run.await;
            };
            let ticks = sink.clone();
            let announce = async {
                while shown.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                    ticks.emit(b"");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
                std::future::pending::<()>().await
            };
            tokio::select! {
                out = crate::agent::scope_tool_output(sink, run) => out,
                () = announce => unreachable!(),
            }
        };
        tokio::pin!(run);
        let out = tokio::select! {
            out = &mut run => out,
            () = gone => {
                cancel.cancel();
                let _ = tokio::time::timeout(STOP_GRACE, &mut run).await;
                return json!({"ok": false, "error": "stopped"});
            }
        };
        let (folder, code) = {
            let mut report = report.lock().unwrap_or_else(|e| e.into_inner());
            (report.folder.take(), report.code)
        };
        let folder = folder.unwrap_or_else(|| ctx.cwd.clone());
        let _ = std::fs::write(self.dir.join(id), folder.to_string_lossy().as_bytes());
        let mut content = out.content;
        if code.is_none() && !out.is_error {
            content.push_str(
                "\nYou are woken when it finishes, so end your turn if you need its result.",
            );
        }
        json!({
            "ok": true,
            "content": content,
            "code": code.unwrap_or(i32::from(out.is_error)),
        })
    }

    fn authorized(&self, req: &Value) -> bool {
        self.token
            .as_deref()
            .is_none_or(|expected| req["token"].as_str() == Some(expected))
    }

    fn take_carried(&self) -> ToolOutput {
        let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *carried, ToolOutput::ok(""))
    }

    fn carry(&self, out: ToolOutput, turn: u64) {
        let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
        if self.turn.load(Ordering::SeqCst) != turn {
            return;
        }
        merge_attachments(&mut carried, out);
        let extra = carried.images.len().saturating_sub(MAX_CARRIED_ATTACHMENTS);
        carried.images.drain(..extra);
        let extra = carried.media.len().saturating_sub(MAX_CARRIED_ATTACHMENTS);
        carried.media.drain(..extra);
    }
}

fn merge_attachments(into: &mut ToolOutput, from: ToolOutput) {
    into.images.extend(from.images);
    into.media.extend(from.media);
    if let Some(usage) = from.usage {
        into.usage
            .get_or_insert_with(Default::default)
            .accumulate(&usage);
    }
}

async fn handle_stream<S>(stream: S, state: BridgeState)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();
    let Ok(Some(line)) = lines.next_line().await else {
        return;
    };
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(req) if req["action"] == "shell" && state.authorized(&req) => {
            let gone = async { while let Ok(Some(_)) = lines.next_line().await {} };
            state.run_shell(&req, gone).await
        }
        Ok(req) => dispatch(req, &state).await,
        Err(e) => json!({"ok": false, "error": format!("invalid request: {e}")}),
    };
    let mut bytes = serde_json::to_vec(&reply).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    bytes.push(b'\n');
    let _ = writer.write_all(&bytes).await;
    let _ = writer.flush().await;
}

fn unresolved_reply(tools: &[ToolDef], argv: &[String]) -> Value {
    match kit::unresolved(tools, argv) {
        Ok(text) => json!({"ok": true, "text": text}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

async fn guard(
    hooks: &[Arc<dyn PluginHooks>],
    ctx: &ToolContext,
    name: &str,
    mut args: Value,
) -> Result<Value, String> {
    for hook in hooks {
        match hook.tool_before(name, &args).await {
            ToolBefore::Allow => {}
            ToolBefore::Modify(rewritten) => args = rewritten,
            ToolBefore::Deny(reason) => return Err(reason),
            ToolBefore::Cancel(reason) => {
                ctx.cancel.cancel();
                return Err(reason);
            }
        }
    }
    for hook in hooks {
        hook.pre_tool(name, &args).await;
    }
    Ok(args)
}

fn copy_live_tools(state: &BridgeState) -> Vec<ToolDef> {
    if let Some(defs) = state.executor.live_defs()
        && let Ok(mut guard) = state.tools.write()
    {
        *guard = defs;
    }
    state.tools.read().map(|g| g.clone()).unwrap_or_default()
}

async fn refresh_tools_now(state: &BridgeState) -> Vec<ToolDef> {
    state.executor.refresh_live_tools().await;
    let epoch = state.executor.live_tools_epoch();
    if let Ok(mut guard) = state.tools_epoch.lock() {
        *guard = epoch;
    }
    copy_live_tools(state)
}

async fn fresh_tools(state: &BridgeState) -> Vec<ToolDef> {
    let epoch = state.executor.live_tools_epoch();
    let seen = state.tools_epoch.lock().ok().and_then(|guard| *guard);
    if seen.is_none() || epoch != seen {
        return refresh_tools_now(state).await;
    }
    copy_live_tools(state)
}

fn server_has_tools(state: &BridgeState, server: &str) -> bool {
    let wanted = kit::sanitise_name(server);
    state
        .tools
        .read()
        .map(|tools| {
            tools
                .iter()
                .any(|t| kit::mcp_server(&t.name) == Some(wanted.as_str()))
        })
        .unwrap_or(false)
}

async fn probe_server(state: &BridgeState, server: &str, ctx: &ToolContext) -> Option<Value> {
    let present = state
        .tools
        .read()
        .map(|tools| tools.iter().any(|t| t.name == "mcp_doctor"))
        .unwrap_or(false);
    if !present {
        return None;
    }
    let out = state
        .executor
        .execute(ctx, "mcp_doctor", json!({"name": server, "state": true}))
        .await;
    if out.is_error {
        return None;
    }
    serde_json::from_str(out.content.trim()).ok()
}

async fn await_server_tools(
    state: &BridgeState,
    server: &str,
    ctx: &ToolContext,
    turn: u64,
) -> bool {
    if server.starts_with('-') || server == "bash" || kit::is_kit_name(server) {
        return false;
    }
    let started = tokio::time::Instant::now();
    let grace = started + std::time::Duration::from_secs(2);
    let mut deadline = None;
    let mut ready_deadline = None;
    let mut last_forced = None;
    loop {
        if ctx.cancel.is_cancelled() || state.turn.load(Ordering::SeqCst) != turn {
            return false;
        }
        fresh_tools(state).await;
        if server_has_tools(state, server) {
            return false;
        }
        let until = ready_deadline
            .or(deadline)
            .unwrap_or(started + std::time::Duration::from_secs(32));
        let probe = tokio::select! {
            _ = ctx.cancel.cancelled() => return false,
            probe = tokio::time::timeout_at(until, probe_server(state, server, ctx)) => probe,
        };
        let Ok(probe) = probe else {
            return true;
        };
        match probe {
            Some(info) => {
                if !info
                    .get("configured")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    return false;
                }
                let server_state = info.get("state").and_then(Value::as_str).unwrap_or("");
                if server_state == "ready" {
                    if info.get("tools").and_then(Value::as_u64) == Some(0) {
                        return false;
                    }
                    let now = tokio::time::Instant::now();
                    if last_forced.is_none_or(|at| {
                        now.duration_since(at) >= std::time::Duration::from_millis(200)
                    }) {
                        refresh_tools_now(state).await;
                        last_forced = Some(now);
                    }
                    if server_has_tools(state, server) {
                        return false;
                    }
                    let deadline = ready_deadline
                        .get_or_insert_with(|| now + std::time::Duration::from_secs(2));
                    if now >= *deadline {
                        return true;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    continue;
                }
                ready_deadline = None;
                if server_state != "connecting" && server_state != "failed" {
                    return false;
                }
                let timeout_secs = info
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .min(3600);
                let deadline = deadline.get_or_insert_with(|| {
                    started + std::time::Duration::from_secs(timeout_secs + 2)
                });
                if tokio::time::Instant::now() >= *deadline {
                    return true;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            None => {
                if tokio::time::Instant::now() >= grace {
                    return false;
                }
                let now = tokio::time::Instant::now();
                if last_forced.is_none_or(|at| {
                    now.duration_since(at) >= std::time::Duration::from_millis(500)
                }) {
                    refresh_tools_now(state).await;
                    last_forced = Some(now);
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

async fn resolve_or_wait(
    state: &BridgeState,
    argv: &[String],
    active: Option<&(ToolContext, u64)>,
) -> (Vec<ToolDef>, Option<(String, usize)>, bool) {
    let mut tools = fresh_tools(state).await;
    if let Some(resolved) = kit::resolve_target(&tools, argv) {
        return (tools, Some(resolved), false);
    }
    let mut connecting = false;
    if let Some(first) = argv.first().filter(|first| !first.starts_with('-'))
        && let Some((ctx, turn)) = active
    {
        let server = kit::mcp_server(first).unwrap_or(first);
        connecting = await_server_tools(state, server, ctx, *turn).await;
        tools = fresh_tools(state).await;
    }
    let resolved = kit::resolve_target(&tools, argv);
    let connecting = connecting && resolved.is_none();
    (tools, resolved, connecting)
}

fn connecting_reply(server: &str) -> Value {
    json!({"ok": false, "error": format!("kit: {server} is still connecting")})
}

async fn dispatch(req: Value, state: &BridgeState) -> Value {
    if !state.authorized(&req) {
        return json!({"ok": false, "error": "unauthorized"});
    }
    let active = state.active();
    match req["action"].as_str().unwrap_or("") {
        "list" => json!({"ok": true, "text": kit::list_text(&fresh_tools(state).await)}),
        "search" => {
            let tools = fresh_tools(state).await;
            let query = req.get("target").and_then(Value::as_str).unwrap_or("");
            let limit = req
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(10);
            json!({"ok": true, "text": kit::search_text(&tools, query, limit)})
        }
        "help" | "open" => {
            let argv: Vec<String> = req
                .get("argv")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| {
                    req.get("target")
                        .and_then(Value::as_str)
                        .map(|s| vec![s.to_string()])
                        .unwrap_or_default()
                });
            let (tools, resolution, connecting) =
                resolve_or_wait(state, &argv, active.as_ref()).await;
            let Some((name, _)) = resolution else {
                if connecting && let Some(server) = argv.first() {
                    return connecting_reply(server);
                }
                return unresolved_reply(&tools, &argv);
            };
            match tools.iter().find(|t| t.name == name) {
                Some(def) if req["help_flag"] == true && kit::schema_owns(def, "help") => {
                    let Some((_, turn)) = active else {
                        return json!({"ok": false, "error": "kit: no active session turn"});
                    };
                    json!({"ok": true, "run_help": name, "turn": turn})
                }
                Some(def) => json!({"ok": true, "text": kit::format_help(&tools, def)}),
                None => json!({"ok": false, "error": kit::unknown_tool_message(&name)}),
            }
        }
        "run" => {
            let argv: Vec<String> = req
                .get("argv")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let (name, args) = if !argv.is_empty() {
                let (tools, resolution, connecting) =
                    resolve_or_wait(state, &argv, active.as_ref()).await;
                let Some((resolved, consumed)) = resolution else {
                    if connecting && let Some(server) = argv.first() {
                        return connecting_reply(server);
                    }
                    return unresolved_reply(&tools, &argv);
                };
                let Some(def) = tools.iter().find(|t| t.name == resolved) else {
                    return json!({"ok": false, "error": kit::unknown_tool_message(&resolved)});
                };
                if let Some(expected) = req["run_help"].as_str()
                    && (expected != resolved || !kit::schema_owns(def, "help"))
                {
                    return json!({"ok": false, "error": "kit: tool changed while reading input"});
                }
                let stdin_json = req.get("stdin").and_then(Value::as_str);
                match kit::parse_cli_args(def, &argv[consumed..], stdin_json) {
                    Ok(v) => (resolved, v),
                    Err(e) => return json!({"ok": false, "error": e}),
                }
            } else {
                let target = req.get("target").and_then(Value::as_str).unwrap_or("");
                let tools = fresh_tools(state).await;
                if !tools.iter().any(|t| t.name == target) {
                    return json!({"ok": false, "error": kit::unknown_tool_message(target)});
                }
                let args = req
                    .get("args")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default()));
                (target.to_string(), args)
            };

            if name == "bash" || kit::is_kit_name(&name) {
                return json!({"ok": false, "error": format!("kit: cannot recurse into '{name}'")});
            }
            let Some((ctx, turn)) = active else {
                return json!({"ok": false, "error": "kit: no active session turn"});
            };
            let stale = || ctx.cancel.is_cancelled() || state.turn.load(Ordering::SeqCst) != turn;
            if stale()
                || req["turn"]
                    .as_u64()
                    .is_some_and(|expected| expected != turn)
            {
                return json!({"ok": false, "error": "kit: session turn ended"});
            }

            let hooks = state.hooks.read().map(|g| g.clone()).unwrap_or_default();
            let effective_args = match guard(&hooks, &ctx, &name, args).await {
                Ok(args) => args,
                Err(reason) => {
                    return json!({"ok": false, "is_error": true, "content": reason});
                }
            };

            if stale() {
                return json!({"ok": false, "error": "kit: session turn ended"});
            }
            let out = state
                .executor
                .execute(&ctx, &name, effective_args.clone())
                .await;

            for hook in &hooks {
                hook.post_tool(&name, &out).await;
            }
            let reply = json!({
                "ok": !out.is_error,
                "content": out.content,
                "is_error": out.is_error,
            });
            state.carry(out, turn);
            reply
        }
        "check" => {
            let name = req.get("target").and_then(Value::as_str).unwrap_or("");
            let args = req.get("args").cloned().unwrap_or_default();
            let Some((ctx, _)) = active else {
                return json!({"ok": false, "error": "kit: no active session turn"});
            };
            let hooks = state.hooks.read().map(|g| g.clone()).unwrap_or_default();
            match guard(&hooks, &ctx, name, args).await {
                Ok(args) => json!({"ok": true, "args": state.host_shell(name, args)}),
                Err(reason) => json!({"ok": false, "error": reason}),
            }
        }
        other => json!({"ok": false, "error": format!("kit: unknown action '{other}'")}),
    }
}
