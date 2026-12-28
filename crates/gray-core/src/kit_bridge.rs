use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::agent::{PluginHooks, ToolBefore, ToolContext, ToolExecutor, ToolOutput};
use crate::kit;
use crate::message::ToolDef;

const MAX_CARRIED_ATTACHMENTS: usize = 8;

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

    pub(crate) fn set_turn(&self, ctx: Option<ToolContext>) {
        if let Ok(mut guard) = self.state.ctx.lock() {
            self.state.turn.fetch_add(1, Ordering::SeqCst);
            self.state.take_carried();
            *guard = ctx;
        }
    }

    pub(crate) fn attach_carried(&self, output: &mut ToolOutput) {
        merge_attachments(output, self.state.take_carried());
    }
}

impl BridgeState {
    fn active(&self) -> Option<(ToolContext, u64)> {
        let ctx = self.ctx.lock().ok()?.clone()?;
        Some((ctx, self.turn.load(Ordering::SeqCst)))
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

async fn dispatch(req: Value, state: &BridgeState) -> Value {
    if let Some(expected) = state.token.as_deref() {
        let got = req.get("token").and_then(Value::as_str).unwrap_or("");
        if got != expected {
            return json!({"ok": false, "error": "unauthorized"});
        }
    }
    let tools = state.tools.read().map(|g| g.clone()).unwrap_or_default();
    let action = req.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "list" => json!({"ok": true, "text": kit::list_text(&tools)}),
        "search" => {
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
            let Some((name, _)) = kit::resolve_target(&tools, &argv) else {
                return unresolved_reply(&tools, &argv);
            };
            match tools.iter().find(|t| t.name == name) {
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
                let Some((resolved, consumed)) = kit::resolve_target(&tools, &argv) else {
                    return unresolved_reply(&tools, &argv);
                };
                let Some(def) = tools.iter().find(|t| t.name == resolved) else {
                    return json!({"ok": false, "error": kit::unknown_tool_message(&resolved)});
                };
                let stdin_json = req.get("stdin").and_then(Value::as_str);
                match kit::parse_cli_args(def, &argv[consumed..], stdin_json) {
                    Ok(v) => (resolved, v),
                    Err(e) => return json!({"ok": false, "error": e}),
                }
            } else {
                let target = req.get("target").and_then(Value::as_str).unwrap_or("");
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
            let Some((ctx, turn)) = state.active() else {
                return json!({"ok": false, "error": "kit: no active session turn"});
            };

            let hooks = state.hooks.read().map(|g| g.clone()).unwrap_or_default();
            let effective_args = match guard(&hooks, &ctx, &name, args).await {
                Ok(args) => args,
                Err(reason) => {
                    return json!({"ok": false, "is_error": true, "content": reason});
                }
            };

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
            let Some((ctx, _)) = state.active() else {
                return json!({"ok": false, "error": "kit: no active session turn"});
            };
            let hooks = state.hooks.read().map(|g| g.clone()).unwrap_or_default();
            match guard(&hooks, &ctx, name, args).await {
                Ok(args) => json!({"ok": true, "args": args}),
                Err(reason) => json!({"ok": false, "error": reason}),
            }
        }
        other => json!({"ok": false, "error": format!("kit: unknown action '{other}'")}),
    }
}
