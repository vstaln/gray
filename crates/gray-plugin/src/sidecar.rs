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

mod dynamic;
mod frame;
mod process;
mod tools;
mod transport;

pub use dynamic::refresh_dynamic_tools;
use dynamic::{command_outcome, dynamic_refreshers};
use frame::{
    context_frame_floor, restore_media, restore_text, scrub_media_for_frame, scrub_text_for_frame,
    serialized_len,
};
pub(crate) use process::last_stderr;
pub use process::sidecar_stderr_path;
use process::{
    RESPAWN_MAX_FAILURES, RespawnState, SidecarExit, binary_replaced, knows_asks, program_mtime,
    respawn_backoff, short_exit_status, spawn_child,
};
use tools::{LazyTool, build_tools};
use transport::{MAX_FRAME, Transport};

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

pub struct SidecarPlugin {
    manifest: Manifest,
    argv: Vec<String>,
    live: tokio::sync::OnceCell<Live>,
    deferred: bool,
    links: Links,

    tools: Arc<std::sync::RwLock<Vec<Arc<dyn Tool>>>>,

    session_id: std::sync::Mutex<String>,

    global: std::sync::atomic::AtomicBool,

    installed: std::sync::Mutex<Option<crate::Installed>>,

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
    /// Another owner replaces this process when its files change.
    managed: Arc<AtomicBool>,
    /// A newer version took over; this process is never started again.
    retired: Arc<AtomicBool>,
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
            installed: std::sync::Mutex::default(),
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
            installed: std::sync::Mutex::default(),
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
        self.stop("session_end", grace).await;
    }

    async fn stop(&self, reason: &str, grace: Duration) {
        let Some(live) = self.live.get() else {
            return;
        };
        let _ = live
            .transport
            .send_notification("plugin/shutdown", json!({"reason": reason}))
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

    async fn context_trim(&self, old_output: usize) -> bool {
        let Ok(live) = self.live().await else {
            return false;
        };
        let params = json!({"old_output": old_output, "session": session_json(&self.pinned_sid(), &live.cwd)});
        live.transport
            .request("context/trim", Some(params), HOST_TTL)
            .await
            .is_ok_and(|v| v["clear"] == true)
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
    async fn retire(&self, reason: &str) {
        if let Some(live) = self.live.get() {
            live.transport.finish_requests().await;
        }
        self.links.retired.store(true, Ordering::Relaxed);
        self.stop(reason, Duration::from_secs(5)).await;
    }
    fn installed(&self) -> Option<crate::Installed> {
        self.installed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    fn set_installed(&self, installed: crate::Installed) {
        *self.installed.lock().unwrap_or_else(|e| e.into_inner()) = Some(installed);
    }
    fn set_managed(&self) {
        self.links.managed.store(true, Ordering::Relaxed);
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
