use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use serde_json::Value;

use gray_core::agent::ToolOutput;
use gray_core::agent::{PluginCommand, PluginHooks};
use gray_core::event::Usage;
use gray_core::message::{Message, ToolDef};

pub mod builder;
pub mod capabilities;
pub mod claude_code;
pub mod host;
pub mod lazy;
mod live;
pub mod lock;
pub mod profile;
mod provider;
mod reload;
pub mod scan;
pub mod sidecar;

pub use lazy::cached_manifest;
pub use live::LiveRegistry;
pub use reload::{Installed, request_reload};
pub use sidecar::{refresh_dynamic_tools, set_active_model};

pub use sidecar::{
    ASK_HANDLER_TTL, ASK_TOOL_TTL, ASK_TTL, HOST_ASK, HOST_RUN, HOST_SAY, HOST_TTL, HostHandler,
    SidecarPlugin,
};

pub use capabilities::{CapabilitySpec, HOST_TURN, SHELL_ENV, TOOL_OVERRIDE, WIDGET_OVERRIDE};

pub const DYNAMIC_PROTOCOL: &str = "1.3";

pub use provider::{
    AuthMethodDecl, ModelSlot, ModelVariant, PROVIDER_CREDENTIALS, PROVIDER_PROTOCOL,
    ProviderAuthPoll, ProviderAuthStart, ProviderAuthorizationDecl, ProviderChatRequest,
    ProviderChatResult, ProviderDecl, ProviderHeaderDecl, ProviderHeaderSourceDecl, ProviderModel,
    ProviderModelCatalog, ProviderModelsRequest, ProviderRefreshRequest, ProviderRequestPolicyDecl,
    ProviderRevokeRequest, ProviderRevokeResult, ProviderRpcError, ProviderRpcFailure,
    ProviderTransportDecl, ProviderValidationError, SlotOption,
};

#[derive(Debug, Clone)]
pub enum CoreEvent {
    PreTool {
        name: String,
        args: Value,
    },
    PostTool {
        name: String,
        output: ToolOutput,
    },
    TurnEnd {
        usage: Usage,
        info: gray_core::agent::TurnEndInfo,
    },
    SessionStart {
        interactive: bool,
    },
    UserReturn {
        away_secs: u64,
    },
}

impl CoreEvent {
    pub fn hook_name(&self) -> &'static str {
        match self {
            Self::PreTool { .. } => "pre_tool",
            Self::PostTool { .. } => "post_tool",
            Self::TurnEnd { .. } => "turn_end",
            Self::SessionStart { .. } => "session_start",
            Self::UserReturn { .. } => "user_return",
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub tools: Vec<ToolDef>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_hooks: Vec<String>,

    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub turn_local: HashMap<String, Vec<String>>,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autostart: bool,

    #[serde(default)]
    pub protocol: Option<String>,

    #[serde(default)]
    pub subcommands: Vec<String>,

    #[serde(default)]
    pub completion: Vec<String>,

    #[serde(default)]
    pub capabilities: Vec<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_env: Option<ShellEnvDecl>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_plugins: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<ProviderDecl>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub composite_rows: Vec<CompositeRowDecl>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_labels: Vec<CommandLabel>,
    #[serde(skip)]
    pub provider_errors: Vec<ProviderValidationError>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShellEnvDecl {
    #[serde(default)]
    pub vars: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub path_prepend: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CompositeRowDecl {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slots: Vec<CompositeSlotDecl>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CompositeSlotDecl {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub source: CompositeSource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompositeSource {
    #[default]
    Own,
    All,
}

pub fn parse_tool_entry(v: &Value) -> Option<ToolDef> {
    if let Some(name) = v.as_str() {
        return Some(ToolDef::new(
            name,
            format!("sidecar tool {name}"),
            serde_json::json!({}),
        ));
    }
    let obj = v.as_object()?;
    let name = obj.get("name")?.as_str()?;
    if name.is_empty() {
        return None;
    }
    let description = obj
        .get("description")
        .and_then(|d| d.as_str())
        .unwrap_or_default()
        .to_string();
    let parameters = obj
        .get("parameters")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let mut def = ToolDef::new(name, description, parameters);
    def.read_only = obj
        .get("read_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    def.hide_body = obj.get("body").and_then(Value::as_bool) == Some(false);
    if let Some(label) = obj.get("label").and_then(|l| l.as_str()) {
        let label = label.trim();
        if !label.is_empty() {
            def = def.with_label(label.to_string());
        }
    }
    if let Some(preview) = obj.get("preview").and_then(|x| x.as_str()) {
        let preview = preview.trim();
        if !preview.is_empty() {
            def = def.with_preview(preview.to_string());
        }
    }
    def.cli_aliases = obj
        .get("cli_aliases")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(def)
}

pub fn completion_args(v: &Value) -> Vec<String> {
    v.get("completion")
        .and_then(|t| t.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    e.as_str()
                        .or_else(|| e.get("arg").and_then(Value::as_str))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn parse_tools(tools: &Value) -> Vec<(ToolDef, &Value)> {
    tools
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|raw| Some((parse_tool_entry(raw)?, raw)))
        .collect()
}

pub fn manifest_tools(v: &Value) -> Vec<ToolDef> {
    parse_tools(v.get("tools").unwrap_or(&Value::Null))
        .into_iter()
        .map(|(def, _)| def)
        .collect()
}

impl Manifest {
    pub fn claims(&self, hook: &str) -> bool {
        self.hooks.iter().any(|h| h == hook)
    }

    pub fn requires(&self, hook: &str) -> bool {
        self.claims(hook) && self.required_hooks.iter().any(|h| h == hook)
    }

    pub fn tool_after_withheld(&self, reason: &str) -> ToolOutput {
        ToolOutput::error(format!(
            "plugin '{}' tool/after is required and failed ({reason:.160}); output withheld",
            self.name
        ))
    }

    pub fn from_result(v: &Value) -> Self {
        let str_list = |key: &str| {
            v.get(key)
                .and_then(|t| t.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|e| e.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut providers = Vec::new();
        let mut provider_errors = Vec::new();
        let protocol = v.get("protocol").and_then(|s| s.as_str()).unwrap_or("1.0");
        if let Some(raw_providers) = v.get("providers") {
            if protocol == PROVIDER_PROTOCOL || protocol == DYNAMIC_PROTOCOL {
                match raw_providers.as_array() {
                    Some(raw_providers) => {
                        let mut ids = std::collections::BTreeSet::new();
                        for raw in raw_providers {
                            match ProviderDecl::from_value(raw) {
                                Ok(provider) if !ids.insert(provider.id.clone()) => {
                                    provider_errors.push(ProviderValidationError {
                                        message: "duplicate provider id".into(),
                                    });
                                }
                                Ok(provider) => providers.push(provider),
                                Err(error) => provider_errors.push(error),
                            }
                        }
                    }
                    None => provider_errors.push(ProviderValidationError {
                        message: "providers must be an array".into(),
                    }),
                }
            } else if raw_providers
                .as_array()
                .is_some_and(|providers| !providers.is_empty())
            {
                provider_errors.push(ProviderValidationError {
                    message: "providers require protocol 1.2 or later".into(),
                });
            }
        }
        let commands: Vec<String> = str_list("commands");
        let turn_local = v
            .get("turn_local")
            .and_then(|t| t.as_object())
            .map(|obj| {
                obj.iter()
                    .filter(|(k, _)| commands.iter().any(|c| c == *k))
                    .map(|(k, val)| {
                        let verbs = val
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|e| e.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        (k.clone(), verbs)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: v
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .into(),
            version: v
                .get("version")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .into(),
            tools: manifest_tools(v),
            commands,
            turn_local,
            hooks: str_list("hooks"),
            required_hooks: str_list("required_hooks"),
            autostart: v
                .get("autostart")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            protocol: v.get("protocol").and_then(|s| s.as_str()).map(|s| s.into()),
            subcommands: str_list("subcommands"),
            completion: completion_args(v),
            capabilities: crate::capabilities::parse_declared(&str_list("capabilities")),
            shell_env: v.get("shell_env").and_then(|raw| {
                serde_json::from_value(raw.clone())
                    .map_err(|e| log::warn!("ignoring invalid shell_env in plugin manifest: {e}"))
                    .ok()
            }),
            requires_plugins: str_list("requires_plugins"),
            providers,
            composite_rows: serde_json::from_value(
                v.get("composite_rows").cloned().unwrap_or_default(),
            )
            .unwrap_or_default(),
            command_labels: serde_json::from_value(
                v.get("command_labels").cloned().unwrap_or_default(),
            )
            .unwrap_or_default(),
            provider_errors,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommandLabel {
    pub label: String,
    pub commands: Vec<String>,
}

static COMMAND_LABELS: std::sync::RwLock<Vec<CommandLabel>> = std::sync::RwLock::new(Vec::new());

pub(crate) fn set_command_labels(manifests: &[Manifest]) {
    *COMMAND_LABELS.write().unwrap_or_else(|e| e.into_inner()) = manifests
        .iter()
        .flat_map(|m| m.command_labels.clone())
        .collect();
}

pub fn command_label(command: &str) -> Option<(String, String)> {
    let rules = COMMAND_LABELS.read().unwrap_or_else(|e| e.into_inner());
    rules.iter().find_map(|rule| {
        let pattern = rule.commands.iter().find(|p| glob(p, command))?;
        let fixed = pattern
            .split_whitespace()
            .take_while(|w| !w.contains('*'))
            .count();
        let shown = (0..fixed).fold(command.trim(), |rest, _| {
            rest.split_once(char::is_whitespace)
                .map_or("", |(_, tail)| tail.trim_start())
        });
        Some((rule.label.clone(), shown.to_string()))
    })
}

fn glob(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_ascii_lowercase(), text.to_ascii_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

pub use gray_core::agent::{CommandOutcome, InputSubmit, KeyPress, KeyReply, Mention, ToolBefore};

static INPUT_KEY_HOOKS: std::sync::Mutex<Vec<Arc<dyn PluginHooks>>> =
    std::sync::Mutex::new(Vec::new());
static INPUT_MENTION_HOOKS: std::sync::Mutex<Vec<Arc<dyn PluginHooks>>> =
    std::sync::Mutex::new(Vec::new());
static INPUT_KEY_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_input_hooks(hooks: &[Arc<dyn PluginHooks>]) {
    let claimed_by = |hook: &str| -> Vec<Arc<dyn PluginHooks>> {
        hooks.iter().filter(|h| h.claims(hook)).cloned().collect()
    };
    let claiming = claimed_by("input/key");
    INPUT_KEY_ANY.store(!claiming.is_empty(), std::sync::atomic::Ordering::Relaxed);
    *INPUT_KEY_HOOKS.lock().unwrap_or_else(|e| e.into_inner()) = claiming;
    *INPUT_MENTION_HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = claimed_by("input/mention");
}

pub fn input_mention_hooks() -> Vec<Arc<dyn PluginHooks>> {
    INPUT_MENTION_HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn has_input_key_hook() -> bool {
    INPUT_KEY_ANY.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn input_key_hooks() -> Vec<Arc<dyn PluginHooks>> {
    INPUT_KEY_HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[async_trait]
pub trait Plugin: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn tools(&self) -> Vec<Arc<dyn gray_core::agent::Tool>> {
        vec![]
    }

    fn capabilities(&self) -> Vec<String> {
        Vec::new()
    }
    async fn on_event(&self, _e: CoreEvent) {}

    async fn prompt_context(&self, _cwd: &str) -> Option<String> {
        None
    }

    fn set_session_id(&self, _id: &str) {}

    async fn tool_before(&self, _name: &str, _args: &Value) -> ToolBefore {
        ToolBefore::Allow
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

    async fn shutdown(&self) {}

    fn is_global(&self) -> bool {
        false
    }

    fn set_global(&self, _global: bool) {}

    /// Stops this plugin for good once the calls it is answering are done.
    async fn retire(&self, _reason: &str) {
        self.shutdown().await;
    }

    /// The lock entry and files this plugin was started from.
    fn installed(&self) -> Option<Installed> {
        None
    }

    fn set_installed(&self, _installed: Installed) {}

    /// From now on a reload replaces this plugin, not its own process.
    fn set_managed(&self) {}
}

pub fn merge_manifests(manifests: Vec<Manifest>) -> HashMap<String, String> {
    let mut owner = HashMap::new();
    for m in manifests {
        for t in &m.tools {
            owner.insert(t.name.clone(), m.name.clone());
        }
    }
    owner
}

pub fn friendly_spawn_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => {
            "binary missing — plugin removed? reinstall or `gray plugin remove`".to_string()
        }
        std::io::ErrorKind::PermissionDenied => "not executable".to_string(),
        _ => e.to_string(),
    }
}

pub fn friendly_exit_status(status: &str) -> String {
    match status {
        "signal 15" | "signal 9" => "killed".to_string(),
        "exit -1073741510" | "exit 3221225786" | "signal 2" => "interrupted".to_string(),
        _ => status.to_string(),
    }
}

static DYNAMIC_COMMANDS: std::sync::RwLock<Vec<(String, String, String)>> =
    std::sync::RwLock::new(Vec::new());

pub fn set_dynamic_commands(plugin: &str, params: &Value) {
    let rows: Vec<(String, String, String)> = params
        .get("commands")
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let (name, desc) = match c {
                Value::String(n) => (n.as_str(), ""),
                Value::Object(o) => (
                    o.get("name")?.as_str()?,
                    o.get("description").and_then(|d| d.as_str()).unwrap_or(""),
                ),
                _ => return None,
            };
            let name = name.trim().trim_start_matches('/');
            (!name.is_empty() && !name.contains(char::is_whitespace)).then(|| {
                (
                    plugin.to_string(),
                    name.to_string(),
                    desc.trim().to_string(),
                )
            })
        })
        .collect();
    let mut all = DYNAMIC_COMMANDS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(p, _, _)| p != plugin);
    all.extend(rows);
}

pub fn dynamic_commands() -> Vec<(String, String, String)> {
    DYNAMIC_COMMANDS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Gray's side of one plugin. Everything that holds the adapter sees the new
/// version as soon as a reload replaces the plugin behind it.
pub struct PluginHookAdapter {
    name: String,
    plugin: std::sync::RwLock<Arc<dyn Plugin>>,
    cwd: String,
}

struct Stopped(String);

impl Plugin for Stopped {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: self.0.clone(),
            ..Manifest::default()
        }
    }
}

impl PluginHookAdapter {
    pub fn new(plugin: Arc<dyn Plugin>, cwd: impl Into<String>) -> Self {
        Self {
            name: plugin.manifest().name,
            plugin: std::sync::RwLock::new(plugin),
            cwd: cwd.into(),
        }
    }

    pub fn for_plugins(plugins: &[Arc<dyn Plugin>], cwd: &str) -> Vec<Arc<dyn PluginHooks>> {
        let hooks: Vec<Arc<dyn PluginHooks>> = plugins
            .iter()
            .map(|p| Arc::new(Self::new(p.clone(), cwd)) as Arc<dyn PluginHooks>)
            .collect();
        set_input_hooks(&hooks);
        hooks
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn plugin(&self) -> Arc<dyn Plugin> {
        self.plugin
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn replace(&self, plugin: Arc<dyn Plugin>) -> Arc<dyn Plugin> {
        std::mem::replace(
            &mut self.plugin.write().unwrap_or_else(|e| e.into_inner()),
            plugin,
        )
    }

    pub(crate) fn stop(&self) -> Arc<dyn Plugin> {
        self.replace(Arc::new(Stopped(self.name.clone())))
    }
}

#[async_trait]
impl PluginHooks for PluginHookAdapter {
    fn reloadable(&self) -> bool {
        true
    }
    fn repin_session(&self, id: &str) {
        self.plugin().set_session_id(id);
    }
    fn claims(&self, hook: &str) -> bool {
        self.plugin().manifest().claims(hook)
    }
    fn is_global(&self) -> bool {
        self.plugin().is_global()
    }
    fn context_source(&self) -> &str {
        &self.name
    }
    async fn prompt_context(&self) -> Option<String> {
        self.plugin().prompt_context(&self.cwd).await
    }
    async fn tool_before(&self, name: &str, args: &Value) -> ToolBefore {
        self.plugin().tool_before(name, args).await
    }
    fn commands(&self) -> Vec<PluginCommand> {
        let m = self.plugin().manifest();
        let mut out: Vec<PluginCommand> = m
            .commands
            .iter()
            .chain(m.subcommands.iter())
            .map(|name| PluginCommand {
                turn_local_verbs: m.turn_local.get(name).cloned().unwrap_or_default(),
                name: name.clone(),
            })
            .collect();
        for (plugin, name, _) in dynamic_commands() {
            let slashed = format!("/{name}");
            if plugin == m.name && !out.iter().any(|c| c.name == slashed || c.name == name) {
                out.push(PluginCommand {
                    name: slashed,
                    turn_local_verbs: Vec::new(),
                });
            }
        }
        out
    }
    async fn run_command(
        &self,
        name: &str,
        argv: Vec<String>,
        raw: Option<String>,
    ) -> Option<CommandOutcome> {
        match self.plugin().run_command(name, argv, raw).await? {
            CommandOutcome::Say(s) if s.is_empty() => None,
            CommandOutcome::Prompt(s) if s.is_empty() => None,
            o => Some(o),
        }
    }
    async fn pre_tool(&self, name: &str, args: &Value) {
        self.plugin()
            .on_event(CoreEvent::PreTool {
                name: name.to_string(),
                args: args.clone(),
            })
            .await;
    }
    async fn post_tool(&self, name: &str, output: &ToolOutput) {
        self.plugin()
            .on_event(CoreEvent::PostTool {
                name: name.to_string(),
                output: output.clone(),
            })
            .await;
    }
    async fn turn_end(&self, usage: &Usage, info: &gray_core::agent::TurnEndInfo) {
        self.plugin()
            .on_event(CoreEvent::TurnEnd {
                usage: *usage,
                info: info.clone(),
            })
            .await;
    }
    async fn user_return(&self, away_secs: u64) {
        self.plugin()
            .on_event(CoreEvent::UserReturn { away_secs })
            .await;
    }
    async fn session_start(&self, interactive: bool) {
        self.plugin()
            .on_event(CoreEvent::SessionStart { interactive })
            .await;
    }
    async fn input_submit(&self, text: &str) -> InputSubmit {
        self.plugin().input_submit(text).await
    }
    async fn input_key(&self, press: &KeyPress) -> Option<KeyReply> {
        self.plugin().input_key(press).await
    }
    async fn input_mention(&self, query: &str) -> Vec<Mention> {
        self.plugin().input_mention(query).await
    }
    async fn agent_before_start(&self) -> Option<String> {
        self.plugin().agent_before_start().await
    }
    async fn context_build(&self, messages: &[Message]) -> Option<Vec<Message>> {
        self.plugin().context_build(messages).await
    }
    async fn context_trim(&self, old_output: usize) -> bool {
        self.plugin().context_trim(old_output).await
    }
    async fn tool_after(&self, name: &str, output: &ToolOutput) -> Option<ToolOutput> {
        self.plugin().tool_after(name, output).await
    }
    async fn shutdown(&self) {
        self.plugin().shutdown().await;
    }
}
