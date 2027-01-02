use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
pub use crate::error::CoreError as ProviderError;
use crate::event::{StreamEvent, Usage};
use crate::message::ChatRequest;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,

    #[serde(default)]
    pub images: Vec<AttachedImage>,

    #[serde(default, alias = "videos")]
    pub media: Vec<AttachedMedia>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Box<Usage>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachedImage {
    pub media_type: String,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachedMedia {
    pub media_type: String,
    pub data: String,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<ContentBlock>,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            images: Vec::new(),
            media: Vec::new(),
            usage: None,
            elapsed_ms: None,
        }
    }
    pub fn error(content: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::ok(content)
        }
    }

    pub fn image(content: impl Into<String>, media_type: String, data: String) -> Self {
        Self {
            images: vec![AttachedImage { media_type, data }],
            ..Self::ok(content)
        }
    }

    pub fn message_blocks(&self, id: &str) -> Vec<ContentBlock> {
        let mut blocks = vec![ContentBlock::ToolResult {
            id: id.to_string(),
            content: self.content.clone(),
            is_error: self.is_error,
            elapsed_ms: self.elapsed_ms,
        }];
        for img in &self.images {
            blocks.push(ContentBlock::image(&img.media_type, &img.data));
        }
        for m in &self.media {
            blocks.push(ContentBlock::media(
                &m.media_type,
                &m.data,
                m.fallback.clone(),
            ));
        }
        blocks
    }
}

#[derive(Debug, Clone)]
pub struct ToolContext {
    pub cwd: PathBuf,
    pub cancel: CancellationToken,
    pub session_id: Option<String>,
}

impl Default for ToolContext {
    fn default() -> Self {
        Self {
            cwd: PathBuf::from("."),
            cancel: CancellationToken::new(),
            session_id: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderTelemetry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_effort: Option<String>,
    pub reasoning_sent_requests: u32,
    pub reasoning_fallback_count: u32,
    pub reasoning_replayed_messages: u32,
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn stream(&self, req: ChatRequest) -> BoxStream<'static, Result<StreamEvent, ProviderError>>;

    fn model_id(&self) -> &str {
        ""
    }

    fn warm_output_cap(&self, _req: &ChatRequest) -> u32 {
        1
    }

    fn telemetry(&self) -> ProviderTelemetry {
        ProviderTelemetry::default()
    }
}

pub struct Steer {
    pub text: String,
    pub attachments: Vec<String>,
    pub message: Message,
}

pub type SteerHook = std::sync::Arc<dyn Fn() -> Option<Steer> + Send + Sync>;

pub struct ModelSwap {
    pub provider: Arc<dyn Provider>,
    pub compaction_provider: Option<Arc<dyn Provider>>,
    pub context_window: Option<usize>,
    pub compact_reserve: Option<usize>,
    pub compact_keep: Option<usize>,
    pub compact_ceiling: Option<usize>,
    pub price_cliff: Option<usize>,
    pub system: String,
    pub cache_warm: Option<crate::cache_warm::CacheWarmPolicy>,
}

pub type SwitchHook = std::sync::Arc<
    dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<ModelSwap>> + Send>>
        + Send
        + Sync,
>;

pub type CheckpointHook = std::sync::Arc<
    dyn Fn(
            &[Message],
            u64,
            Option<usize>,
            usize,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

pub type ToolOutputHook = Arc<dyn Fn(&str, &[u8]) + Send + Sync>;

#[derive(Clone)]
pub struct ToolOutputSink {
    pub(crate) id: String,
    pub(crate) hook: ToolOutputHook,
}

#[derive(Debug, Default)]
pub struct HostedShell {
    pub folder: Option<PathBuf>,
    pub code: Option<i32>,
}

impl ToolOutputSink {
    pub fn emit(&self, bytes: &[u8]) {
        (self.hook)(&self.id, bytes);
    }
}

tokio::task_local! {
    static TOOL_OUTPUT: ToolOutputSink;
    static HOSTED_SHELL: Arc<std::sync::Mutex<HostedShell>>;
}

pub fn hosted_shell() -> Option<Arc<std::sync::Mutex<HostedShell>>> {
    HOSTED_SHELL.try_with(Clone::clone).ok()
}

pub(crate) async fn scope_hosted_shell<T>(
    shell: Arc<std::sync::Mutex<HostedShell>>,
    fut: impl std::future::Future<Output = T>,
) -> T {
    HOSTED_SHELL.scope(shell, fut).await
}

pub fn current_tool_output() -> Option<ToolOutputSink> {
    TOOL_OUTPUT.try_with(Clone::clone).ok()
}

pub(crate) async fn scope_tool_output<T>(
    sink: ToolOutputSink,
    fut: impl std::future::Future<Output = T>,
) -> T {
    TOOL_OUTPUT.scope(sink, fut).await
}

#[derive(Clone, Default)]
pub struct IsolatedStream {
    pub session_id: Option<String>,
    pub cache_off: bool,
}

tokio::task_local! {
    static ISOLATED_STREAM: IsolatedStream;
}

pub fn current_isolated_stream() -> Option<IsolatedStream> {
    ISOLATED_STREAM.try_with(Clone::clone).ok()
}

pub async fn scope_isolated_stream<T>(
    iso: IsolatedStream,
    fut: impl std::future::Future<Output = T>,
) -> T {
    ISOLATED_STREAM.scope(iso, fut).await
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn def(&self) -> crate::message::ToolDef;

    fn as_any(&self) -> &dyn std::any::Any;

    fn drain_notifications(&self, _ctx: &ToolContext) -> Vec<String> {
        Vec::new()
    }

    async fn execute(&self, ctx: &ToolContext, args: serde_json::Value) -> ToolOutput;
}

#[async_trait]
pub trait ToolExecutor: Send + Sync {
    fn drain_notifications(&self, _ctx: &ToolContext) -> Vec<String> {
        Vec::new()
    }

    fn live_defs(&self) -> Option<Vec<crate::message::ToolDef>> {
        None
    }

    fn refresh_live_tools(&self) -> BoxFuture<'static, ()> {
        Box::pin(std::future::ready(()))
    }

    fn live_tools_epoch(&self) -> Option<u64> {
        None
    }

    fn wait_for_notification(
        &self,
        _ctx: &ToolContext,
        _timeout: std::time::Duration,
    ) -> BoxFuture<'static, Option<()>> {
        Box::pin(std::future::ready(None))
    }

    fn has_pending_background(&self, _ctx: &ToolContext) -> bool {
        false
    }

    fn inject_shell_env(
        &self,
        _vars: Vec<(String, String)>,
        _path_prepend: Vec<std::path::PathBuf>,
    ) {
    }

    fn repin_session(&self, _id: &str) {}

    /// Starts, replaces and stops plugins that changed on disk. `asked`: the
    /// person asked for it. `None`: nothing changed.
    async fn reload_plugins(&self, _asked: bool) -> Option<PluginReload> {
        None
    }

    fn background_jobs(&self, _ctx: &ToolContext) -> Vec<BackgroundJob> {
        Vec::new()
    }

    fn running_jobs_note(&self, _ctx: &ToolContext) -> Option<String> {
        None
    }

    fn cancel_background(&self, _ctx: &ToolContext, _id: &str) -> bool {
        false
    }

    fn has_foreground_command(&self) -> bool {
        false
    }

    fn background_foreground_commands(&self) -> bool {
        false
    }

    fn execute(
        &self,
        ctx: &ToolContext,
        name: &str,
        args: serde_json::Value,
    ) -> BoxFuture<'static, ToolOutput>;
}

/// The plugins after a reload, and what happened to each one that changed.
pub struct PluginReload {
    pub changes: Vec<PluginChange>,
    pub hooks: Vec<Arc<dyn PluginHooks>>,
    pub tool_labels: Vec<(String, String)>,
    pub tool_previews: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginChange {
    pub name: String,
    pub state: PluginState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    Running {
        version: String,
        replaced: bool,
    },
    Stopped,
    Failed {
        error: String,
        /// The version from before is still running.
        kept: bool,
    },
    /// It checks what the agent does, so it waits for the person's `/reload`.
    Held,
}

impl std::fmt::Display for PluginChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = &self.name;
        match &self.state {
            PluginState::Running { version, replaced } => {
                let verb = if *replaced { "reloaded" } else { "started" };
                write!(f, "{name} {verb} ({version})")
            }
            PluginState::Stopped => write!(f, "{name} stopped"),
            PluginState::Failed { error, kept: true } => {
                write!(
                    f,
                    "{name} not reloaded, the version from before keeps running: {error}"
                )
            }
            PluginState::Failed { error, kept: false } => {
                write!(f, "{name} not started: {error}")
            }
            PluginState::Held => write!(
                f,
                "{name} changed, and keeps running as it was until the user types /reload, because it checks commands"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundJob {
    pub id: String,
    pub command: String,
    pub elapsed: Duration,

    pub stopping: bool,

    pub log: std::path::PathBuf,
}

pub type ProviderStream = BoxStream<'static, Result<StreamEvent, ProviderError>>;

#[derive(Debug, Clone, PartialEq)]
pub enum ToolBefore {
    Allow,

    Modify(serde_json::Value),

    Deny(String),

    Cancel(String),
}

impl ToolBefore {
    pub fn from_result(v: &serde_json::Value) -> Self {
        match v.get("decision").and_then(|d| d.as_str()) {
            Some("deny") => Self::Deny(
                v.get("reason")
                    .and_then(|r| r.as_str())
                    .filter(|r| !r.is_empty())
                    .unwrap_or("denied by plugin")
                    .to_string(),
            ),
            Some("modify") => match v.get("args") {
                Some(a) if a.is_object() => Self::Modify(a.clone()),
                _ => Self::Deny("plugin modify verdict missing object args".to_string()),
            },

            Some("cancel") => Self::Cancel(
                v.get("reason")
                    .and_then(|r| r.as_str())
                    .filter(|r| !r.is_empty())
                    .unwrap_or("cancelled by plugin")
                    .to_string(),
            ),
            Some("allow") => Self::Allow,
            _ => Self::Deny("plugin returned an unrecognized policy verdict".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputSubmit {
    Pass,

    Rewrite(String),

    Handled,
}

impl InputSubmit {
    pub fn from_result(v: &serde_json::Value) -> Self {
        if v.get("handled").and_then(|h| h.as_bool()) == Some(true) {
            return Self::Handled;
        }
        if let Some(text) = v.get("text").and_then(|t| t.as_str()) {
            return Self::Rewrite(text.to_string());
        }
        Self::Pass
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyPress {
    pub text: String,
    pub cursor: usize,
    pub completing: bool,
    pub code: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    HistoryPrevious,
    HistoryNext,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyReply {
    pub text: Option<String>,
    pub cursor: Option<usize>,
    pub badge: Option<String>,
    pub action: Option<KeyAction>,
    pub clear_badge: bool,
}

impl KeyReply {
    pub fn from_result(v: &serde_json::Value) -> Option<Self> {
        if v.get("handled").and_then(|h| h.as_bool()) != Some(true) {
            return None;
        }
        let action = match v.get("action").and_then(|a| a.as_str()) {
            Some("history_prev") => Some(KeyAction::HistoryPrevious),
            Some("history_next") => Some(KeyAction::HistoryNext),
            _ => None,
        };
        let badge = match v.get("badge") {
            Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        Some(Self {
            text: v.get("text").and_then(|t| t.as_str()).map(str::to_string),
            cursor: v.get("cursor").and_then(|c| c.as_u64()).map(|c| c as usize),
            badge,
            action,
            clear_badge: v.get("badge").is_some_and(|b| b.is_null()),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mention {
    pub label: String,
    pub detail: String,
    pub insert: String,
}

impl Mention {
    pub fn list_from_result(v: &serde_json::Value) -> Vec<Self> {
        let text = |item: &serde_json::Value, key: &str| {
            item.get(key).and_then(|t| t.as_str()).map(str::to_string)
        };
        v.get("items")
            .and_then(|i| i.as_array())
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let label = text(item, "label").filter(|l| !l.is_empty())?;
                Some(Self {
                    detail: text(item, "detail").unwrap_or_default(),
                    insert: text(item, "insert").unwrap_or_else(|| label.clone()),
                    label,
                })
            })
            .collect()
    }
}

impl KeyPress {
    pub fn to_json(&self) -> serde_json::Value {
        let mut key = serde_json::Map::new();
        key.insert("code".into(), serde_json::Value::String(self.code.clone()));
        for (name, on) in [
            ("ctrl", self.ctrl),
            ("alt", self.alt),
            ("shift", self.shift),
        ] {
            if on {
                key.insert(name.into(), serde_json::Value::Bool(true));
            }
        }
        serde_json::json!({
            "key": serde_json::Value::Object(key),
            "text": self.text,
            "cursor": self.cursor,
            "completing": self.completing,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCommand {
    pub name: String,
    pub turn_local_verbs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelStyle {
    #[serde(default)]
    pub fg: Option<String>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub dim: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelSpan {
    pub text: String,
    #[serde(default)]
    pub style: Option<PanelStyle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelPage {
    pub tab: String,
    pub title: String,
    pub lines: Vec<Vec<PanelSpan>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelSpec {
    pub title: String,
    pub pages: Vec<PanelPage>,
    #[serde(default)]
    pub refreshable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSpec {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default)]
    pub rows: Vec<CardRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerItem {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_key: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gap_before: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerSpec {
    pub title: String,
    pub items: Vec<PickerItem>,
    #[serde(default)]
    pub selected_id: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<PickerKey>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cursor_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerKey {
    pub key: char,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    Say(String),

    Card {
        spec: CardSpec,
        text: String,
    },
    Prompt(String),

    Panel(PanelSpec),

    Picker(PickerSpec),

    HostPicker {
        kind: String,
        arg: String,
        text: Option<String>,
    },

    Terminal {
        argv: Vec<String>,
        text: Option<String>,
    },
}

pub static TERMINAL_FOCUSED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

pub static INTERACTIVE_SESSION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub static FALLBACK_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Debug, Clone, serde::Serialize)]
pub struct TurnError {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct TurnEndInfo {
    pub session_id: Option<String>,
    pub interactive: bool,
    pub focused: bool,
    pub took_ms: u64,
    pub error: Option<TurnError>,
}

impl TurnEndInfo {
    pub fn error_for(e: &crate::error::CoreError) -> TurnError {
        match e.class() {
            crate::error::CoreError::Quota { resets_in, .. } => TurnError {
                kind: "usage_limit",
                resets_at: resets_in.map(|d| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|now| now.as_secs())
                        .unwrap_or(0)
                        + d.as_secs()
                }),
            },
            _ => TurnError {
                kind: "other",
                resets_at: None,
            },
        }
    }
}

pub(crate) struct LateContext {
    pub(crate) source: String,
    pub(crate) session: Option<String>,
    pub(crate) answer: tokio::task::JoinHandle<Option<String>>,
}

#[async_trait]
pub trait PluginHooks: Send + Sync {
    fn repin_session(&self, _id: &str) {}

    /// A plugin's hooks, which a reload replaces. Gray's own stay.
    fn reloadable(&self) -> bool {
        false
    }

    fn claims(&self, _hook: &str) -> bool {
        false
    }
    fn context_source(&self) -> &str {
        std::any::type_name::<Self>()
    }
    async fn prompt_context(&self) -> Option<String> {
        None
    }

    async fn tool_before(&self, _name: &str, _args: &serde_json::Value) -> ToolBefore {
        ToolBefore::Allow
    }

    fn commands(&self) -> Vec<PluginCommand> {
        Vec::new()
    }

    async fn run_command(
        &self,
        _name: &str,
        _argv: Vec<String>,
        _raw: Option<String>,
    ) -> Option<CommandOutcome> {
        None
    }

    async fn input_submit(&self, _text: &str) -> InputSubmit {
        InputSubmit::Pass
    }

    async fn input_key(&self, _press: &KeyPress) -> Option<KeyReply> {
        None
    }

    async fn input_mention(&self, _query: &str) -> Vec<Mention> {
        Vec::new()
    }

    async fn agent_before_start(&self) -> Option<String> {
        None
    }

    async fn context_build(&self, _messages: &[Message]) -> Option<Vec<Message>> {
        None
    }

    async fn context_trim(&self, _old_output: usize) -> bool {
        false
    }

    async fn tool_after(&self, _name: &str, _output: &ToolOutput) -> Option<ToolOutput> {
        None
    }
    async fn pre_tool(&self, _name: &str, _args: &serde_json::Value) {}
    async fn post_tool(&self, _name: &str, _output: &ToolOutput) {}
    async fn turn_end(&self, _usage: &Usage, _info: &TurnEndInfo) {}

    async fn user_return(&self, _away_secs: u64) {}

    async fn session_start(&self, _interactive: bool) {}

    async fn shutdown(&self) {}

    fn is_global(&self) -> bool {
        false
    }
}

use futures::StreamExt as _;

use crate::message::{ContentBlock, Message, Role, ToolDef};

pub use super::agent_compact::{estimate_message_tokens, summary_message};

pub struct Agent {
    pub(crate) provider: Arc<dyn Provider>,
    pub(crate) executor: std::sync::Arc<dyn ToolExecutor>,
    pub(crate) system: String,

    pub(crate) turn_system: Option<String>,
    pub(crate) tools: Vec<ToolDef>,

    pub(crate) tool_labels: std::collections::HashMap<String, String>,

    pub(crate) tool_previews: std::collections::HashMap<String, String>,
    pub(crate) messages: Vec<Message>,
    pub(crate) tool_timeout: Duration,
    pub(crate) hooks: Vec<Arc<dyn PluginHooks>>,
    pub(crate) late_context: Vec<LateContext>,
    pub(crate) context_window: Option<usize>,

    pub(crate) compact_reserve: Option<usize>,
    pub(crate) compact_keep: Option<usize>,

    pub(crate) price_cliff: Option<usize>,
    pub(crate) compact_ceiling: Option<usize>,
    pub(crate) compact_failed_at: Option<usize>,

    pub(crate) context_usage: Option<(usize, usize)>,
    history_revision: u64,
    replayed_len: usize,

    pub(crate) prefix_fp_sink: Option<crate::prefix_guard::FingerprintSink>,

    pub(crate) steer: Option<SteerHook>,
    pub(crate) switch: Option<SwitchHook>,

    pub(crate) checkpoint: Option<CheckpointHook>,
    pub(crate) turn_end_deferred: bool,
    pub(crate) pending_turn_end: Option<(crate::event::Usage, TurnEndInfo)>,
    pub(crate) tool_output_hook: Option<ToolOutputHook>,

    pub(crate) session_id: Option<String>,

    pub(crate) contaminated: std::collections::BTreeSet<usize>,

    pub(crate) masked_prefix: usize,

    pub(crate) cache_warm: Option<crate::cache_warm::CacheWarmPolicy>,

    pub(crate) warm_run: Option<crate::cache_warm::ActiveWarm>,

    pub(crate) warm_hint: std::sync::Arc<std::sync::Mutex<crate::cache_warm::WarmHint>>,

    pub(crate) warm_refreshed: crate::cache_warm::WarmRefreshed,

    pub(crate) prefix_guard: crate::prefix_guard::PrefixGuard,

    pub(crate) warm_cache_reported: Option<bool>,

    pub(crate) prefix_rewrite_ok: bool,

    pub(crate) background_compaction: bool,
    pub(crate) compaction_provider: Option<Arc<dyn Provider>>,

    pub(crate) held_summary: Option<crate::background_compact::HeldSummary>,

    pub(crate) background_failures: u8,

    pub(crate) unbilled: Usage,

    pub(crate) pending_tools: Option<Vec<ToolDef>>,

    pub(crate) toolbox: bool,

    pub(crate) sent_tools: Vec<ToolDef>,

    pub(crate) toolbox_announced: std::collections::BTreeSet<String>,

    pub(crate) kit_bridge: Option<crate::kit_bridge::KitBridge>,

    pub(crate) last_request_at: Option<std::time::Instant>,

    pub(crate) retry_quota: bool,
    pub(crate) max_steps: Option<u32>,
    pub(crate) steps_completed: u32,

    pub(crate) turn_billed: std::sync::Mutex<Usage>,
}

const CHEAP_REWRITE_TOKENS: usize = 16_000;

struct SharedProvider(Arc<dyn Provider>);

impl Provider for SharedProvider {
    fn stream(&self, req: ChatRequest) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        self.0.stream(req)
    }

    fn model_id(&self) -> &str {
        self.0.model_id()
    }

    fn warm_output_cap(&self, req: &ChatRequest) -> u32 {
        self.0.warm_output_cap(req)
    }

    fn telemetry(&self) -> ProviderTelemetry {
        self.0.telemetry()
    }
}

impl Agent {
    pub fn new(provider: Box<dyn Provider>, executor: std::sync::Arc<dyn ToolExecutor>) -> Self {
        Self {
            provider: Arc::from(provider),
            executor,
            system: String::new(),
            turn_system: None,
            tools: Vec::new(),
            tool_labels: std::collections::HashMap::new(),
            tool_previews: std::collections::HashMap::new(),
            messages: Vec::new(),
            tool_timeout: Duration::from_secs(120),
            hooks: Vec::new(),
            late_context: Vec::new(),
            context_window: None,
            compact_reserve: None,
            compact_keep: None,
            price_cliff: None,
            compact_ceiling: None,
            compact_failed_at: None,
            context_usage: None,
            history_revision: 0,
            replayed_len: 0,
            prefix_fp_sink: None,
            steer: None,
            switch: None,
            checkpoint: None,
            turn_end_deferred: false,
            pending_turn_end: None,
            tool_output_hook: None,
            session_id: None,
            contaminated: std::collections::BTreeSet::new(),
            masked_prefix: 0,
            cache_warm: None,
            warm_run: None,
            warm_hint: std::sync::Arc::new(std::sync::Mutex::new(
                crate::cache_warm::WarmHint::default(),
            )),
            warm_refreshed: Default::default(),
            prefix_guard: crate::prefix_guard::PrefixGuard::default(),
            warm_cache_reported: None,
            prefix_rewrite_ok: true,
            pending_tools: None,
            toolbox: true,
            sent_tools: Vec::new(),
            toolbox_announced: Default::default(),
            kit_bridge: None,
            last_request_at: None,
            background_compaction: false,
            compaction_provider: None,
            held_summary: None,
            background_failures: 0,
            retry_quota: true,
            max_steps: None,
            steps_completed: 0,
            unbilled: Usage::default(),
            turn_billed: std::sync::Mutex::new(Usage::default()),
        }
    }

    pub fn set_retry_quota(&mut self, retry: bool) {
        self.retry_quota = retry;
    }

    pub fn set_max_steps(&mut self, max: Option<u32>) {
        self.max_steps = max;
    }

    pub fn warm_refreshed(&self) -> crate::cache_warm::WarmRefreshed {
        self.warm_refreshed.clone()
    }

    pub fn set_idle_cache_warm(&mut self, idle: bool) {
        if let Some(policy) = self.cache_warm.as_mut() {
            policy.idle = idle;
        }
    }

    pub fn with_cache_warm(mut self, policy: Option<crate::cache_warm::CacheWarmPolicy>) -> Self {
        self.cache_warm = policy;
        self
    }

    pub fn set_background_compaction(&mut self, enabled: bool) {
        self.background_compaction = enabled;
    }

    pub fn set_compaction_provider(&mut self, provider: Option<Arc<dyn Provider>>) {
        self.compaction_provider = provider;
    }

    pub fn map_provider(
        mut self,
        wrap: impl FnOnce(Box<dyn Provider>) -> Box<dyn Provider>,
    ) -> Self {
        self.provider = Arc::from(wrap(Box::new(SharedProvider(self.provider.clone()))));
        self
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn provider_handle(&self) -> Arc<dyn Provider> {
        self.provider.clone()
    }

    pub fn history_revision(&self) -> u64 {
        self.history_revision
    }

    pub fn replayed_len(&self) -> usize {
        self.replayed_len
    }

    pub fn prefix_rewrite_ok(&self) -> bool {
        self.prefix_rewrite_ok
    }

    pub fn set_prefix_rewrite_ok(&mut self, ok: bool) {
        self.prefix_rewrite_ok = ok;
    }

    pub fn set_steer(&mut self, hook: SteerHook) {
        self.steer = Some(hook);
    }

    pub fn set_switch_hook(&mut self, hook: SwitchHook) {
        self.switch = Some(hook);
    }

    pub fn model_swap(&self) -> ModelSwap {
        ModelSwap {
            provider: self.provider.clone(),
            compaction_provider: self.compaction_provider.clone(),
            context_window: self.context_window,
            compact_reserve: self.compact_reserve,
            compact_keep: self.compact_keep,
            compact_ceiling: self.compact_ceiling,
            price_cliff: self.price_cliff,
            system: self.system.clone(),
            cache_warm: self.cache_warm.clone(),
        }
    }

    pub fn adopt_model(&mut self, swap: ModelSwap) {
        if let Some(warm) = self.warm_run.take() {
            warm.settle();
        }
        self.provider = swap.provider;
        self.compaction_provider = swap.compaction_provider;
        self.context_window = swap.context_window;
        self.compact_reserve = swap.compact_reserve;
        self.compact_keep = swap.compact_keep;
        self.compact_ceiling = swap.compact_ceiling;
        self.price_cliff = swap.price_cliff;
        self.turn_system = Some(swap.system.clone());
        self.system = swap.system;
        self.cache_warm = swap.cache_warm;
        self.warm_cache_reported = None;
    }

    pub fn set_checkpoint(&mut self, hook: Option<CheckpointHook>) {
        self.checkpoint = hook;
    }

    pub fn defer_turn_end(&mut self) {
        self.turn_end_deferred = true;
    }

    pub(crate) fn stash_turn_end(&mut self, usage: crate::event::Usage, info: TurnEndInfo) {
        let merged = match self.pending_turn_end.take() {
            Some((mut pending, _)) => {
                pending.accumulate(&usage);
                pending
            }
            None => usage,
        };
        self.pending_turn_end = Some((merged, info));
    }

    pub fn record_cancelled_turn_end(&mut self, took_ms: u64) {
        let usage = *self.turn_billed.lock().unwrap_or_else(|e| e.into_inner());
        let info = TurnEndInfo {
            session_id: self.session_id.clone(),
            interactive: INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed),
            focused: TERMINAL_FOCUSED.load(std::sync::atomic::Ordering::Relaxed),
            took_ms,
            error: Some(TurnError {
                kind: "cancelled",
                resets_at: None,
            }),
        };
        self.stash_turn_end(usage, info);
    }

    pub async fn flush_turn_end(&mut self) {
        let Some((usage, info)) = self.pending_turn_end.take() else {
            return;
        };
        for hook in &self.hooks {
            hook.turn_end(&usage, &info).await;
        }
    }

    pub fn set_tool_output_hook(&mut self, hook: Option<ToolOutputHook>) {
        self.tool_output_hook = hook;
    }

    pub(crate) fn tool_output_sink(&self, call_id: &str) -> Option<ToolOutputSink> {
        self.tool_output_hook.as_ref().map(|hook| ToolOutputSink {
            id: call_id.to_owned(),
            hook: hook.clone(),
        })
    }

    pub(crate) fn history_rewritten(&mut self) {
        self.held_summary = None;
        self.context_usage = None;

        self.contaminated.clear();

        self.masked_prefix = 0;
        self.prefix_guard.expect_change("history rewrite");
        if let Some(tools) = self.pending_tools.take() {
            self.tools = tools;
        }
        self.toolbox_announced.clear();
        self.history_revision = self.history_revision.wrapping_add(1);
        self.replayed_len = self.messages.len();
        self.warm_run = None;
    }

    pub(crate) fn history_edited_in_place(&mut self, reason: &'static str) {
        self.context_usage = None;
        self.prefix_guard.expect_change(reason);
        self.warm_run = None;
    }

    pub fn set_prefix_fp_sink(&mut self, sink: Option<crate::prefix_guard::FingerprintSink>) {
        self.prefix_fp_sink = sink;
    }

    pub fn seed_prefix_fingerprint(
        &mut self,
        fp: crate::prefix_guard::Fingerprint,
        session_id: &str,
    ) {
        if self.prefix_guard.last().is_none() {
            self.session_id = Some(session_id.into());
            self.prefix_guard.seed(fp);
            self.restore_mask();
        }
    }

    pub fn sent_to_another_model(&self) -> bool {
        self.prefix_guard
            .last()
            .is_some_and(|sent| !sent.same_provider(self.provider.model_id()))
    }

    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = system.into();
        self.turn_system = None;
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolDef>) -> Self {
        self.tools = tools;
        self
    }

    pub fn request_tools(&self) -> Vec<ToolDef> {
        let mut tools = crate::kit::request_tools(&self.tools);
        for tool in &mut tools {
            if let Some(sent) = self
                .sent_tools
                .iter()
                .find(|sent| sent.name == tool.name && sent.parameters == tool.parameters)
            {
                *tool = sent.clone();
            }
        }
        tools
    }

    pub fn keep_sent_tools(&mut self, sent: Vec<ToolDef>) {
        self.sent_tools = sent;
    }

    pub fn set_kit(&mut self, on: bool) {
        self.toolbox = on;
        self.toolbox_announced.clear();
    }

    pub(crate) fn ensure_kit_bridge(&mut self) {
        let hides_tools = self.toolbox && crate::kit::hidden(&self.tools).next().is_some();
        let guards_tools = self.hooks.iter().any(|h| h.claims("tool/before"));
        let watched = self.tool_output_hook.is_some();
        if self.kit_bridge.is_none() && !self.toolbox && !hides_tools && !guards_tools && !watched {
            crate::kit_bridge::set_session_shell(Default::default());
            return;
        }
        if let Some(ref bridge) = self.kit_bridge {
            bridge.sync_tools(&self.tools);
            bridge.sync_hooks(&self.hooks);
            bridge.sync_output(self.tool_output_hook.clone());
            bridge.publish_shell();
            return;
        }
        match crate::kit_bridge::KitBridge::start(
            self.tools.clone(),
            std::sync::Arc::clone(&self.executor),
            self.hooks.clone(),
        ) {
            Ok(bridge) => {
                bridge.sync_output(self.tool_output_hook.clone());
                self.kit_bridge = Some(bridge);
            }
            Err(e) => log::warn!("kit bridge disabled: {e}"),
        }
    }

    pub(crate) fn toolbox_prepare(&mut self) {
        if !self.toolbox {
            return;
        }
        if let Some(text) = crate::kit::announcement(&self.tools, &self.toolbox_announced) {
            self.toolbox_announced = crate::kit::hidden_names(&self.tools);
            if !self.messages.iter().any(|m| m.text_content() == text) {
                self.messages.push(Message::user_injected(text));
            }
        }
    }

    pub fn refresh_tools(&mut self) {
        let Some(defs) = self.executor.live_defs() else {
            return;
        };
        if defs == self.tools {
            self.pending_tools = None;
            return;
        }
        if self.toolbox {
            self.tools = defs;
            self.pending_tools = None;
            return;
        }
        if self.tool_change_is_free() {
            self.tools = defs;
            self.pending_tools = None;
            self.prefix_guard.expect_change("tool list changed");
        } else {
            log::info!(target: "gray_agent", "tool list changed ({} -> {} tools); held until the prompt cache is cold or the next compaction", self.tools.len(), defs.len());
            self.pending_tools = Some(defs);
        }
    }

    /// Takes over plugins that changed on disk, and tells the model about it.
    pub async fn reload_plugins(&mut self, asked: bool) -> Option<Vec<PluginChange>> {
        let reload = self.executor.reload_plugins(asked).await?;
        let own = self.hooks.drain(..).filter(|h| !h.reloadable());
        let own: Vec<_> = own.collect();
        self.hooks = reload.hooks;
        self.hooks.extend(own);
        self.tool_labels = reload.tool_labels.into_iter().collect();
        self.tool_previews = reload.tool_previews.into_iter().collect();
        self.refresh_tools();
        if let Some(bridge) = &self.kit_bridge {
            bridge.sync_tools(&self.tools);
            bridge.sync_hooks(&self.hooks);
        }
        if !reload.changes.is_empty() {
            let note = crate::agent_loop::reload_note(&reload.changes);
            self.messages.push(Message::user_injected(note));
        }
        Some(reload.changes)
    }

    fn tool_change_is_free(&self) -> bool {
        let Some(last) = self.last_request_at else {
            return true;
        };
        let ttl = self
            .cache_warm
            .as_ref()
            .map_or(Duration::from_secs(5 * 60), |p| p.ttl);
        let warmed = if self.cache_warm.is_some() {
            crate::cache_warm::MAX_WARMING_AGE
        } else {
            Duration::ZERO
        };
        last.elapsed() >= ttl + warmed || self.estimate_tokens() < CHEAP_REWRITE_TOKENS
    }

    pub fn repin_session_id(&self, id: &str) {
        self.executor.repin_session(id);
        for h in &self.hooks {
            h.repin_session(id);
        }
    }

    pub fn with_tool_labels(
        mut self,
        labels: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        self.tool_labels = labels
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        self
    }

    pub fn with_tool_previews(
        mut self,
        previews: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        self.tool_previews = previews
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        self
    }

    pub fn with_hooks(mut self, hooks: Vec<Arc<dyn PluginHooks>>) -> Self {
        self.hooks = hooks;
        self.turn_system = None;
        self
    }

    pub fn hooks(&self) -> &[Arc<dyn PluginHooks>] {
        &self.hooks
    }

    pub fn with_tool_surface_of(mut self, donor: Agent) -> Self {
        self.executor = donor.executor;
        self.tools = donor.tools;
        self.tool_labels = donor.tool_labels;
        self.tool_previews = donor.tool_previews;
        self.hooks = donor.hooks;
        self.prefix_fp_sink = donor.prefix_fp_sink;
        self
    }

    pub fn with_messages(mut self, messages: Vec<Message>) -> Self {
        self.messages = messages;
        self.history_rewritten();
        self
    }

    pub fn with_tool_timeout(mut self, timeout: Duration) -> Self {
        self.tool_timeout = timeout;
        self
    }

    pub fn with_context_window(mut self, window: Option<usize>) -> Self {
        self.context_window = window;
        self
    }

    pub fn set_context_budget(
        &mut self,
        window: usize,
        reserve: usize,
        keep: usize,
        ceiling: Option<usize>,
        price_cliff: Option<usize>,
    ) {
        self.context_window = Some(window);
        self.compact_reserve = Some(reserve);
        self.compact_keep = Some(keep);
        self.compact_ceiling = ceiling;
        self.price_cliff = if ceiling.is_some() { price_cliff } else { None };
    }

    pub fn price_cliff(&self) -> Option<usize> {
        self.price_cliff
    }

    pub fn compact_ceiling(&self) -> Option<usize> {
        self.compact_ceiling
    }

    pub fn estimate_tokens(&self) -> usize {
        match self.context_usage {
            Some((tokens, covered)) if covered <= self.messages.len() => {
                tokens + crate::agent_compact::est_tokens(&self.messages[covered..])
            }
            _ => crate::agent_compact::est_tokens(&self.messages),
        }
    }

    pub fn measured_context_tokens(&self) -> Option<usize> {
        self.context_usage
            .filter(|&(_, covered)| covered <= self.messages.len())
            .map(|(tokens, covered)| {
                tokens + crate::agent_compact::est_tokens(&self.messages[covered..])
            })
    }

    pub fn seed_context_usage(&mut self, tokens: usize, covered: usize) {
        if tokens > 0 && covered <= self.messages.len() {
            self.context_usage = Some((tokens, covered));
        }
    }

    pub(crate) fn record_context_usage(&mut self, usage: &crate::event::Usage) {
        let tokens = usage.total();
        if tokens == 0 {
            return;
        }
        let local = crate::agent_compact::est_tokens(&self.messages);
        if tokens > local.saturating_mul(4).saturating_add(64_000) {
            log::debug!(target: "gray_agent", "usage {tokens} tok vs ~{local} sent: not a context measurement, ignored");
            self.context_usage = None;
            return;
        }
        self.context_usage = Some((tokens, self.messages.len()));
    }

    pub fn executor_handle(&self) -> std::sync::Arc<dyn ToolExecutor> {
        std::sync::Arc::clone(&self.executor)
    }

    pub fn background_jobs(&self, ctx: &ToolContext) -> Vec<BackgroundJob> {
        self.executor.background_jobs(ctx)
    }

    pub fn cancel_background(&self, ctx: &ToolContext, id: &str) -> bool {
        self.executor.cancel_background(ctx, id)
    }

    pub fn drain_background_notifications(&self, ctx: &ToolContext) -> Vec<String> {
        self.executor.drain_notifications(ctx)
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn system_prompt(&self) -> &str {
        &self.system
    }

    pub fn set_system_prompt(&mut self, system: String) {
        self.system = system;
        self.turn_system = None;
    }

    pub fn push_injected(&mut self, text: String) {
        self.messages.push(Message::user_injected(text));
    }

    pub fn set_messages(&mut self, messages: Vec<Message>) {
        self.messages = messages;
        self.history_rewritten();
    }

    pub fn repair_orphaned_tool_calls(&mut self) {
        self.answer_orphaned_tool_calls("interrupted before this tool call completed");
    }

    fn answer_orphaned_tool_calls(&mut self, reason: &str) {
        let mut answered = std::collections::HashSet::new();
        for message in &self.messages {
            for block in &message.content {
                if let ContentBlock::ToolResult { id, .. } = block {
                    answered.insert(id.clone());
                }
            }
        }
        let mut at = 0usize;
        while at < self.messages.len() {
            let orphaned: Vec<String> = if self.messages[at].role == Role::Assistant {
                self.messages[at]
                    .content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::ToolUse { id, .. } if !answered.contains(id) => {
                            Some(id.clone())
                        }
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            at += 1;
            for id in orphaned {
                crate::agent_tools::insert_synthetic(self, at, &id, reason);
                at += 1;
            }
        }
    }

    pub fn repair_dropped_cancel(&mut self, thinking: &str, text: &str) {
        self.answer_orphaned_tool_calls("cancelled by user");

        let already_recorded = self.messages[current_turn_start(&self.messages)..]
            .iter()
            .any(|m| {
                m.role == Role::Assistant
                    && m.content
                        .iter()
                        .any(|b| matches!(b, ContentBlock::Text { text: seen } if seen == text))
            });
        if !text.is_empty() && !already_recorded {
            salvage_partial_text(
                &mut self.messages,
                thinking.to_string(),
                text.to_string(),
                &[],
                self.provider.model_id(),
            );
        }
    }

    pub(crate) fn system_text(&self) -> &str {
        self.turn_system.as_deref().unwrap_or(&self.system)
    }

    pub fn tool_defs(&self) -> &[ToolDef] {
        &self.tools
    }
}

pub(crate) async fn complete_isolated_detached(
    provider: Arc<dyn Provider>,
    session_id: Option<String>,
    system: Option<String>,
    messages: Vec<Message>,
    tools: Vec<ToolDef>,
    shared_cache: bool,
) -> Result<(String, Usage), CoreError> {
    let req = ChatRequest {
        system,
        messages,
        tools,
        max_tokens: None,
    };
    let iso = IsolatedStream {
        session_id: Some(if shared_cache {
            session_id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
        } else {
            uuid::Uuid::new_v4().to_string()
        }),
        cache_off: !shared_cache,
    };
    scope_isolated_stream(iso, async {
        drain_reply_text(
            provider.stream(req),
            provider.model_id(),
            session_id.as_deref(),
        )
        .await
    })
    .await
}

async fn drain_reply_text(
    mut stream: ProviderStream,
    model: &str,
    session: Option<&str>,
) -> Result<(String, Usage), CoreError> {
    let mut result = String::new();
    let mut spent = Usage::default();
    while let Some(event) = stream.next().await {
        match event? {
            StreamEvent::TextDelta { delta } => {
                result.push_str(&delta);
            }
            StreamEvent::MessageComplete { usage, .. } => {
                let kind = if current_isolated_stream().is_some_and(|i| !i.cache_off) {
                    "compaction-shared"
                } else {
                    "compaction"
                };
                spent = usage.unwrap_or_default();
                spent.log_request(kind, model, session);
                break;
            }
            _ => {}
        }
    }
    Ok((result, spent))
}

pub(crate) fn thinking_blocks(
    text: String,
    reasoning: &[(String, String)],
    model: &str,
) -> Vec<ContentBlock> {
    if reasoning.is_empty() || model.is_empty() {
        return Vec::from_iter((!text.is_empty()).then(|| ContentBlock::thinking(text)));
    }
    let mut text = Some(text);
    reasoning
        .iter()
        .map(|(id, encrypted)| ContentBlock::Thinking {
            text: text.take().unwrap_or_default(),
            encrypted_content: Some(encrypted.clone()),
            item_id: Some(id.clone()),
            model: Some(model.to_string()),
        })
        .collect()
}

fn current_turn_start(messages: &[Message]) -> usize {
    messages
        .iter()
        .rposition(|m| {
            m.role == Role::User
                && m.content
                    .iter()
                    .any(|b| !matches!(b, ContentBlock::ToolResult { .. }))
        })
        .map_or(0, |i| i + 1)
}

pub(crate) fn salvage_partial_text(
    messages: &mut Vec<Message>,
    thinking: String,
    text: String,
    pending_reasoning: &[(String, String)],
    model: &str,
) {
    let mut content = thinking_blocks(thinking, pending_reasoning, model);
    content.push(ContentBlock::Text { text });
    messages.push(Message {
        role: Role::Assistant,
        injected: false,
        content,
    });
}
