pub mod ask;
pub mod auth;
pub mod cache;
pub mod cmd;
pub mod compact;
pub mod composer;
pub mod config;
pub mod default_plugins;
pub(crate) mod failed_turn;
pub(crate) mod ghost;
pub mod host;
pub mod keymap;
pub mod kit_cli;
pub mod logging;
pub(crate) mod logo;
pub mod machines;
pub(crate) mod mascot;
pub(crate) mod oneshot;
pub mod plugin_cli;
pub(crate) mod plugin_status;
pub(crate) mod presence;
pub mod print;
mod print_meter;
pub mod profile;
pub mod project_context;
pub mod project_trust;
pub mod prompt_history;
pub mod prompts;
pub mod providers;
pub mod repl;
pub mod resume;
mod rotation;
#[cfg(unix)]
pub mod serve;
pub mod session_mailbox;
pub mod session_send;
pub(crate) mod settings;
pub mod setup;
pub mod shell_drain;
mod spend;
pub mod spill;
pub mod statusline;
pub mod stdio;
pub mod sys_editor;
pub mod system_prompt;
pub mod term_keys;
pub(crate) mod term_signals;
pub(crate) mod text_width;
pub mod theme;
pub mod tool_fmt;
pub(crate) mod trajectory;
pub mod tui;
pub mod turn_caps;
pub mod update;
pub(crate) mod usage_cache;
pub(crate) mod util;

use clap::{ArgGroup, Parser};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use config::Config;
pub use profile::{build_registry, take_profile_warnings};
pub use repl::{ReplCommand, parse_command, run_repl_mode};
pub use tui::{clear_screen, print_wrapped};

pub const DEFAULT_SYS_PROMPT: &str = r#"<!--
Gray generated this file and refreshes it when the shipped default changes —
but only while it stays byte-identical to a default it wrote (the managed
stamp on line 1 is how it knows). Edit anything, even whitespace, and it
becomes yours forever. `/agentsmd` Ctrl-R restores the default and its stamp.

This file IS the stored system prompt. Comments like this one stay in the
file but are stripped before the prompt reaches the model. Per turn gray may
also inject ephemeral context: <project_context> from every AGENTS.md /
CLAUDE.md at or above cwd, and notes from plugins installed with --global.

Edit with `/agentsmd` (Ctrl-S save & apply, Ctrl-R reset to default,
Ctrl-X cancel).
-->
You are gray. Be ambitious about the outcome, conservative about complexity.

Whatever a call prints is sent again on every later step, so print only what you need.

Before you finish, reread the task and list every requirement and every restriction it states, including limits that apply to the whole result. For each one, run a check that would fail if you had broken it: run the real program the way its user would, and compare with the original files or a reference you did not write.
"#;

const MANAGED_STAMP_PREFIX: &str = "<!-- gray:managed sha256:";

fn managed_stamp(body: &str) -> String {
    use sha2::Digest;
    let digest = format!("{:x}", sha2::Sha256::digest(body.as_bytes()));
    format!("{MANAGED_STAMP_PREFIX}{} -->", &digest[..16])
}

pub fn stamped_system_prompt(body: &str) -> String {
    format!("{}\n{}", managed_stamp(body), body)
}

fn managed_body(file: &str) -> Option<&str> {
    let (first, rest) = file.split_once('\n')?;
    (first == managed_stamp(rest)).then_some(rest)
}

pub fn sys_prompt_path() -> anyhow::Result<PathBuf> {
    Ok(crate::setup::gray_home()?.join("AGENTS.md"))
}

pub fn load_or_create_system_prompt_at(path: &Path) -> anyhow::Result<String> {
    if let Ok(file) = gray_core::paths::read_text(path) {
        if let Some(body) = managed_body(&file) {
            if body != DEFAULT_SYS_PROMPT
                && std::fs::write(path, stamped_system_prompt(DEFAULT_SYS_PROMPT)).is_ok()
            {
                return Ok(DEFAULT_SYS_PROMPT.to_string());
            }
            return Ok(body.to_string());
        }
        if file == DEFAULT_SYS_PROMPT {
            let _ = std::fs::write(path, stamped_system_prompt(&file));
        }
        return Ok(file);
    }

    if path.file_name().is_some_and(|n| n == "AGENTS.md")
        && let Some(parent) = path.parent()
        && let Ok(body) = std::fs::read_to_string(parent.join("sys.md"))
        && !body.trim().is_empty()
        && std::fs::write(path, &body).is_ok()
    {
        return Ok(body);
    }
    match std::fs::read_to_string(path) {
        Ok(body) => Ok(body),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, stamped_system_prompt(DEFAULT_SYS_PROMPT))?;
            Ok(DEFAULT_SYS_PROMPT.to_string())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn term_width() -> usize {
    crossterm::terminal::size()
        .map(|(w, _)| w as usize)
        .ok()
        .filter(|&w| w >= 20)
        .unwrap_or(80)
}

pub fn rule(label: &str) -> String {
    let prefix = format!("\u{2500}\u{2500} {label} ");
    let used = prefix.chars().count();
    let fill = term_width().saturating_sub(used);
    format!("{prefix}{}", "\u{2500}".repeat(fill))
}

pub use gray_plugin::builder::{
    PROMPT_CACHE_KEY_MAX_LENGTH, clamp_prompt_cache_key, provider_cache_key,
};

fn cache_warm_policy(
    config: &Config,
    model: &str,
    plugin_warm_replay: bool,
    cache_ttl_secs: u64,
    enabled: bool,
) -> Option<gray_core::cache_warm::CacheWarmPolicy> {
    let cacheable = !config.uses_plugin_credentials() || plugin_warm_replay;
    static LOGGED: std::sync::Mutex<Option<(String, bool)>> = std::sync::Mutex::new(None);
    let state = (config.provider_id.clone(), cacheable);
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if logged.as_ref() != Some(&state) {
        if !cacheable {
            log::info!(target: "gray_agent",
                "cache warm disabled: provider is plugin-credentialed without request.warm_replay");
        }
        if config.uses_plugin_credentials() && plugin_warm_replay {
            log::info!(target: "gray_agent", "cache warm enabled: plugin declares request.warm_replay");
        }
        *logged = Some(state);
    }
    drop(logged);
    if config.bare || !enabled || !cacheable || std::env::var_os("GRAY_NO_CACHE_WARM").is_some() {
        return None;
    }
    let model = model.to_string();
    Some(gray_core::cache_warm::CacheWarmPolicy {
        ttl: std::time::Duration::from_secs(cache_ttl_secs),
        idle: true,
        prices: std::sync::Arc::new(move || {
            let r = crate::setup::get_model_rate(&model)?;
            r.has_cache_prices.then_some(gray_core::cache_warm::Prices {
                input: r.input,
                output: r.output,
                cache_read: r.cache_read,
                cache_write: r.cache_write,
            })
        }),
    })
}

pub(crate) fn sync_context_budget(agent: &mut gray_core::agent::Agent, config: &Config) {
    let model = config.model.as_deref().unwrap_or("");
    let window = crate::setup::context::resolve_model_context_length(model);
    let reserve = crate::setup::context::user_reserve_tokens_for(window);
    let price_cliff_limit = (!config.bare)
        .then(|| crate::setup::model_price_cliff(config).map(|c| c as usize))
        .flatten();
    let (ceiling, price_cliff) =
        crate::compact::ceiling_for(config.compact_at, window, reserve, price_cliff_limit);
    agent.set_context_budget(
        window,
        reserve,
        crate::setup::context::user_keep_for(window),
        ceiling,
        price_cliff,
    );
}

pub async fn build_agent(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
) -> anyhow::Result<gray_core::agent::Agent> {
    let agent = build_agent_with(config, cwd, session_id, true).await?;
    metered(agent, config, session_id)
}

fn metered(
    agent: gray_core::agent::Agent,
    config: &Config,
    session_id: Option<&str>,
) -> anyhow::Result<gray_core::agent::Agent> {
    static LAST: Mutex<Option<(Option<String>, crate::print_meter::Meter)>> = Mutex::new(None);
    let Some(meter) = session_meter(config)? else {
        return Ok(agent);
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((chat, before)) = last.as_ref()
        && (chat.is_none() || chat.as_deref() == session_id)
    {
        meter.carry_spend(before);
    }
    *last = Some((session_id.map(str::to_string), meter.clone()));
    Ok(agent.map_provider(|provider| meter.wrap(provider)))
}

pub(crate) async fn build_agent_plain(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
) -> anyhow::Result<gray_core::agent::Agent> {
    build_agent_with(config, cwd, session_id, true).await
}

fn session_meter(config: &Config) -> anyhow::Result<Option<crate::print_meter::Meter>> {
    if config.max_cost_micros.is_none()
        && config.input_price.is_none()
        && config.output_price.is_none()
    {
        return Ok(None);
    }
    let meter = crate::print_meter::Meter::new(
        crate::print_meter::PrintLimits {
            max_requests: None,
            input_price: config.input_price,
            output_price: config.output_price,
        },
        config.model.as_deref(),
        config.max_cost_micros,
        None,
    )?;
    Ok(Some(meter))
}

pub fn set_active_model(config: &Config) {
    gray_plugin::set_active_model(serde_json::json!({
        "id": config.model,
        "parts": config.model_parts,
        "provider_id": config.provider_id,
        "base_url": config.base_url,
    }));
}

pub async fn build_model_agent(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
) -> anyhow::Result<gray_core::agent::Agent> {
    let agent = build_agent_with(config, cwd, session_id, false).await?;
    metered(agent, config, session_id)
}

async fn build_agent_with(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
    spawn_plugins: bool,
) -> anyhow::Result<gray_core::agent::Agent> {
    set_active_model(config);
    let mut agent = build_agent_inner(config, cwd, session_id, spawn_plugins).await?;
    agent.set_max_steps(config.max_turns);
    agent.set_compaction_provider(compaction_provider(config, cwd, session_id).await);
    Ok(agent)
}

pub(crate) async fn compaction_provider(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
) -> Option<std::sync::Arc<dyn gray_core::agent::Provider>> {
    let model = config.compaction_model.as_deref()?;
    if config.bare || config.model.as_deref() == Some(model) {
        return None;
    }
    let mut c = config.clone();
    c.model = Some(model.to_string());
    c.model_parts = Default::default();
    c.thinking_effort = None;
    c.compaction_model = None;
    c.bare = true;
    match Box::pin(build_agent_inner(&c, cwd, session_id, false)).await {
        Ok(agent) => Some(agent.provider_handle()),
        Err(e) => {
            log::warn!(target: "gray_agent", "compaction model {model} unavailable, using chat model: {e:#}");
            None
        }
    }
}

fn key_pool_source(
    config: &Config,
) -> Option<std::sync::Arc<dyn gray_core::credential::CredentialSource>> {
    if config.uses_plugin_credentials() {
        return None;
    }
    let home = crate::setup::gray_home().ok()?;
    let path = home.join("auth.json");
    let provider_id = crate::setup::catalog::key_pool_id(config);
    crate::auth::has_multiple_keys(&provider_id, &path, config.api_key.as_deref())
        .then(|| crate::auth::key_pool_source(provider_id, path.clone()))
        .map(|source| source as std::sync::Arc<dyn gray_core::credential::CredentialSource>)
}

async fn build_agent_inner(
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
    spawn_plugins: bool,
) -> anyhow::Result<gray_core::agent::Agent> {
    let Some(model) = &config.model else {
        anyhow::bail!(
            "no model configured yet — set one with the models picker (TUI), --model/--api-key, or GRAY_MODEL/GRAY_API_KEY"
        );
    };

    let api_key = config.api_key.as_deref().unwrap_or("");

    let body = if config.bare {
        DEFAULT_SYS_PROMPT.to_string()
    } else {
        load_or_create_system_prompt_at(&sys_prompt_path()?)?
    };

    let build_started = std::time::Instant::now();
    let dynamic = if config.uses_plugin_credentials() {
        let home = setup::gray_home()?;
        let dynamic = crate::providers::connect_dynamic_provider(config, &home).await?;
        crate::setup::context::warm_plugin_model_context(config).await;
        Some(dynamic)
    } else {
        None
    };
    log::debug!(target: "gray_timing", "build_agent provider_connect elapsed_ms={}", build_started.elapsed().as_millis());

    let wire_model = crate::setup::wire_model_for(config).unwrap_or_else(|| model.clone());

    let scope = crate::setup::variants::models_scope(config);
    let effort_model = if crate::setup::variants::row_shape(&scope, model).is_some() {
        crate::setup::effort_owner(&scope, model, &config.model_parts)
    } else {
        wire_model.clone()
    };
    let reasoning_effort = config.thinking_effort.as_deref().map(|effort| {
        crate::setup::clamp_thinking_level(&scope, &effort_model, effort).to_string()
    });
    let plugin_warm_replay = dynamic
        .as_ref()
        .is_some_and(|p| p.installed().provider.transport.request.warm_replay);

    let single_thread_cache = dynamic
        .as_ref()
        .is_some_and(|p| p.installed().provider.transport.request.single_thread_cache);
    let cache_ttl_secs = dynamic
        .as_ref()
        .and_then(|p| p.installed().provider.transport.request.cache_ttl_secs)
        .unwrap_or_else(|| crate::cache::default_ttl(&wire_model).as_secs());
    crate::cache::set_cache_ttl(std::time::Duration::from_secs(cache_ttl_secs));
    crate::spend::follow(&wire_model, &config.provider_id);
    let saved = crate::setup::catalog::saved_config_path()
        .ok()
        .map(|p| crate::setup::catalog::load_saved_config_at(&p))
        .unwrap_or_default();
    gray_core::tool_out::set_inline_bytes(if config.bare {
        gray_core::tool_out::DEFAULT_INLINE_BYTES
    } else {
        saved
            .tool_inline_bytes
            .unwrap_or(gray_core::tool_out::DEFAULT_INLINE_BYTES)
    });
    crate::cache::set_cold_confirm_usd(if config.uses_plugin_credentials() {
        0.0
    } else {
        saved
            .cold_confirm_usd
            .unwrap_or(crate::cache::COLD_CONFIRM_USD)
    });
    let cache_warm = cache_warm_policy(
        config,
        &wire_model,
        plugin_warm_replay,
        cache_ttl_secs,
        saved.cache_warming.unwrap_or(true),
    );

    let attribution = (!config.bare && crate::settings::commit_attribution())
        .then(|| system_prompt::commit_attribution(model));
    let prebooted_plugins = if !config.bare && spawn_plugins {
        match crate::plugin_status::take_boot().await {
            Some(Ok(plugins)) => Some(plugins),
            Some(Err(e)) => return Err(anyhow::anyhow!(e)),
            None => None,
        }
    } else {
        None
    };
    let agent = gray_plugin::builder::build_agent(gray_plugin::builder::BuilderOptions {
        model: wire_model.clone(),
        api_key: api_key.to_string(),
        base_url: config.base_url.clone(),
        reasoning_effort,
        temperature: config.temperature,
        top_p: config.top_p,

        context_window: Some(crate::setup::context::resolve_model_context_length(model)),
        session_id: session_id.map(str::to_string),
        cwd: cwd.to_path_buf(),

        system_prompt: {
            Box::new(
                move |_registry: &gray_tools::Registry, _manifests: &[gray_plugin::Manifest]| {
                    let mut prompt = system_prompt::build_system_prompt(Some(body));
                    if let Some(attribution) = &attribution {
                        prompt.push_str("\n\n");
                        prompt.push_str(attribution);
                    }
                    prompt
                },
            )
        },

        extra_plugins: extra_surface_plugins(config, spawn_plugins),

        bare: config.bare || !spawn_plugins,
        host_handler: Some(host::default_handler(cwd.to_path_buf())),
        profile_path: "gray.yml".to_string(),
        abort_on_spawn_failure: true,
        dynamic_provider_profile: dynamic.as_ref().map(|provider| provider.profile().clone()),
        dynamic_credential_source: dynamic
            .as_ref()
            .map(|provider| provider.credential_source()),
        key_pool_credential_source: key_pool_source(config),
        prebooted_plugins,
    })
    .await?;
    tokio::spawn(gray_plugin::refresh_dynamic_tools());
    log::debug!(target: "gray_timing", "build_agent plugins+agent elapsed_ms={}", build_started.elapsed().as_millis());
    for w in gray_plugin::builder::take_builder_warnings() {
        profile::queue_profile_warning(w);
    }
    if let Some(t) = crate::host::registered_tui()
        && let Ok(mut t) = t.lock()
    {
        t.set_plugin_stats(crate::plugin_status::stats_line(config.bare));
        if !t.modal_open {
            let _ = t.draw();
        }
    }

    let mut agent = agent;
    sync_context_budget(&mut agent, config);

    agent.set_prefix_rewrite_ok(!config.uses_plugin_credentials() || plugin_warm_replay);

    agent.set_kit(!config.bare);
    agent.set_background_compaction(config.background_compaction && !single_thread_cache);

    Ok(agent
        .with_tool_timeout(crate::shell_drain::SHELL_TOOL_TIMEOUT)
        .with_cache_warm(cache_warm))
}

pub(crate) fn extra_surface_plugins(
    config: &Config,
    spawn_plugins: bool,
) -> Vec<Arc<dyn gray_plugin::Plugin>> {
    if config.bare || !spawn_plugins {
        return Vec::new();
    }
    vec![Arc::new(crate::project_context::ProjectContextPlugin)]
}

#[derive(Parser, Debug, Clone)]
#[command(
    name = "gray",
    version,
    about = "Gray — a minimal, modular agent harness in Rust.",
    after_help = "Run with no arguments for the interactive REPL. Use -p for one-shot print mode.",
    group(ArgGroup::new("one_shot_input").args(["print", "input_json"]))
)]
pub struct Cli {
    #[arg(
        long,
        help = "Model id to use (env GRAY_MODEL; overrides the saved config)"
    )]
    pub model: Option<String>,

    #[arg(
        long,
        value_name = "K=V,...",
        help = "Composite model slot selection, e.g. lead=m1,sidekick=m2"
    )]
    pub model_parts: Option<String>,

    #[arg(long, help = "Provider base URL (env GRAY_BASE_URL)")]
    pub base_url: Option<String>,

    #[arg(
        long,
        value_name = "ID",
        help = "Provider to use for this run — an id from the /models rail or --dump-models (does not change the saved provider)"
    )]
    pub provider: Option<String>,

    #[arg(
        short = 'p',
        long = "print",
        value_name = "PROMPT",
        num_args = 0..=1,
        default_missing_value = "-",
        help = "One-shot print mode: answer PROMPT ('-' or no value reads stdin) and exit"
    )]
    pub print: Option<String>,

    #[arg(
        long,
        value_name = "PATH",
        conflicts_with = "print",
        requires = "json",
        help = "Read a structured input envelope from PATH ('-' = stdin); implies one-shot"
    )]
    pub input_json: Option<PathBuf>,

    #[arg(
        long,
        requires = "one_shot_input",
        help = "Emit machine-readable JSONL instead of rendered text"
    )]
    pub json: bool,

    #[arg(
        long,
        requires = "one_shot_input",
        value_parser = clap::value_parser!(u32),
        help = "Cap on model requests; 0 = unlimited (default unlimited)"
    )]
    pub max_requests: Option<u32>,

    #[arg(
        long,
        value_name = "USD",
        help = "USD per 1M input tokens, for cost accounting"
    )]
    pub input_price: Option<f64>,

    #[arg(
        long,
        value_name = "USD",
        help = "USD per 1M output tokens, for cost accounting"
    )]
    pub output_price: Option<f64>,

    #[arg(long, help = "Provider API key (env GRAY_API_KEY)")]
    pub api_key: Option<String>,

    #[arg(
        short = 'c',
        long = "continue",
        help = "Continue the most recent session in this directory"
    )]
    pub continue_last: bool,

    #[arg(long, value_name = "ID", help = "Attach to a session by id or prefix")]
    pub session: Option<String>,

    #[arg(
        short = 'r',
        long = "resume",
        value_name = "ID",
        num_args = 0..=1,
        conflicts_with = "session",
        conflicts_with = "continue_last",
        help = "Resume a session: pick interactively, or pass an id/prefix"
    )]
    pub resume: Option<Option<String>>,

    #[arg(long, value_name = "TOKENS", value_parser = parse_context_window_cli, help = "Override the model context window, e.g. 128000, 128k, 1m")]
    pub context_window: Option<usize>,

    #[arg(long, value_name = "auto|TOKENS", value_parser = parse_compact_at_cli, help = "Compact once context passes this many tokens, or 'auto'")]
    pub compact_at: Option<crate::setup::CompactAt>,

    #[arg(
        long = "dump-manifest",
        help = "Print the resolved gray.yml tool manifests as JSON and exit"
    )]
    pub dump_manifest: bool,

    #[arg(
        long = "dump-protocol",
        help = "Print the `gray --stdio` protocol reference as markdown and exit"
    )]
    pub dump_protocol: bool,

    #[arg(
        long = "dump-customization",
        help = "Print the guide to changing how Gray looks and behaves, as markdown, and exit"
    )]
    pub dump_customization: bool,

    #[arg(
        long = "dump-models",
        value_name = "MODE",
        num_args = 0..=1,
        default_missing_value = "cached",
        value_enum,
        help = "Print the /models provider rail and model lists as JSON and exit ('cached': model ids already fetched, the default; 'live': fetch every provider now)"
    )]
    pub dump_models: Option<crate::setup::DumpModels>,

    #[arg(
        long,
        conflicts_with_all = ["print", "input_json", "json", "dump_manifest", "dump_protocol", "dump_models"],
        help = "Serve the persistent NDJSON machine protocol on stdin/stdout (for embedding surfaces like gray-gui)"
    )]
    pub stdio: bool,

    #[arg(
        long,
        help = "Bare mode: no plugins, memory, background jobs or auto-compact"
    )]
    pub bare: bool,
    #[arg(long, hide = true)]
    pub lean: bool,

    #[arg(long, value_name = "N", help = "Stop the turn after N agent steps")]
    pub max_turns: Option<u32>,

    #[arg(
        long,
        value_name = "USD",
        help = "Stop the turn when estimated spend exceeds USD"
    )]
    pub max_cost_usd: Option<f64>,

    #[arg(
        long,
        value_name = "SECS",
        help = "Stop the turn after SECS wall-clock seconds"
    )]
    pub max_wall_secs: Option<u64>,

    #[arg(
        long,
        value_name = "FILE",
        help = "Write the run to FILE as an ATIF trajectory, updated as it goes (with -p)"
    )]
    pub trajectory: Option<std::path::PathBuf>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

impl Cli {
    pub fn is_bare(&self) -> bool {
        self.bare || std::env::var("GRAY_BARE").is_ok_and(|v| v.trim() == "1")
    }
}

fn parse_context_window_cli(s: &str) -> Result<usize, String> {
    crate::setup::parse_context_window(s)
        .ok_or_else(|| format!("invalid context window '{s}' — use e.g. 128000, 128k, 1m"))
}

fn parse_compact_at_cli(s: &str) -> Result<crate::setup::CompactAt, String> {
    crate::setup::parse_compact_at(s).ok_or_else(|| {
        format!("invalid --compact-at '{s}' — use \"auto\" or e.g. 90000, 90k, 1.5m")
    })
}

#[derive(Parser, Debug, Clone)]
pub enum Commands {
    #[command(
        about = "Call a plugin, MCP, or host tool from the live session",
        disable_help_flag = true
    )]
    Kit {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    #[command(about = "Resume a past session — picker by default, or pass an id / --last")]
    Resume {
        #[arg(value_name = "SESSION_ID", help = "Session id or unique prefix")]
        session_id: Option<String>,

        #[arg(long, help = "Resume the most recent session")]
        last: bool,

        #[arg(long, help = "Include sessions from other directories")]
        all: bool,
    },

    #[command(
        about = "Read a session's recent conversation, or list live sessions",
        after_help = "Examples:\n  gray read --live            live sessions: id, pid, cwd, model, last activity\n  gray read <SESSION_ID>      last 20 messages, tool calls summarized\n  gray read <SESSION_ID> --last 50 --json\nReads the owner's session store ($GRAY_USER_HOME, else $GRAY_HOME). A session is live only while its .open lock is held."
    )]
    Read {
        #[arg(value_name = "SESSION_ID", help = "Session id or unique prefix")]
        session: Option<String>,

        #[arg(long, help = "List live sessions instead of reading one")]
        live: bool,

        #[arg(
            long,
            value_name = "N",
            default_value_t = 20,
            help = "Show the last N messages"
        )]
        last: usize,

        #[arg(long, help = "Emit JSON instead of rendered text")]
        json: bool,
    },

    #[command(about = "Send a message (and attachments) into a live session")]
    Send {
        #[arg(value_name = "SESSION_ID", required_unless_present_any = ["reply_to", "status_of"])]
        session: Option<String>,

        #[arg(value_name = "TEXT", default_value = "", help = "Message text")]
        text: String,

        #[arg(
            long = "attach",
            value_name = "PATH",
            help = "Attach a file (repeatable)"
        )]
        attach: Vec<std::path::PathBuf>,

        #[arg(long, value_name = "LABEL", help = "Sender label shown in the session")]
        from: Option<String>,

        #[arg(long, value_name = "SECS", help = "Wait up to SECS for the reply")]
        wait: Option<u64>,

        #[arg(long, value_name = "ID", help = "Answer a message this chat received")]
        reply_to: Option<String>,

        #[arg(
            long,
            value_name = "STATUS",
            help = "With --reply-to: working, done or declined"
        )]
        status: Option<String>,

        #[arg(
            long,
            value_name = "ID",
            help = "Print a message's status and answer as JSON"
        )]
        status_of: Option<String>,
    },

    #[command(
        visible_alias = "plugins",
        about = "Manage plugins (install, update, enable)"
    )]
    Plugin {
        #[command(subcommand)]
        cmd: PluginCmd,
    },

    #[command(
        disable_help_flag = true,
        about = "The always-on gateway daemon: chat apps, cron, scheduling (gateway plugin)"
    )]
    Gateway {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARGS",
            help = "Forwarded to the installed gateway plugin"
        )]
        args: Vec<String>,
    },

    #[command(about = "Open the sessions on another computer over SSH, or list your machines")]
    Machines {
        #[arg(
            value_name = "MACHINE",
            help = "A name from ~/.ssh/config, or user@host"
        )]
        machine: Option<String>,
    },

    #[command(about = "Trust a directory's .gray/prompts")]
    Trust {
        #[arg(
            value_name = "DIR",
            help = "Directory to trust (default: current directory)"
        )]
        dir: Option<std::path::PathBuf>,

        #[arg(long, help = "Revoke trust for DIR")]
        revoke: bool,
    },

    #[command(visible_alias = "upgrade", about = "Install a newer Gray build")]
    Update {
        #[arg(
            long,
            value_name = "on|off|status|run",
            help = "Turn auto-update on/off, show its state, or run it now"
        )]
        auto: Option<String>,

        #[arg(long, help = "Also update plugins and provider CLIs")]
        everything: bool,
    },

    #[command(visible_alias = "session", about = "Manage saved sessions")]
    Sessions {
        #[command(subcommand)]
        cmd: SessionsCmd,
    },

    #[command(
        visible_alias = "commands",
        alias = "command",
        about = "Machine-readable command registry — list and run commands (used by gateways)"
    )]
    Cmd {
        #[command(subcommand)]
        cmd: CmdVerb,
    },

    #[command(about = "Read spilled tool output that overflowed the transcript")]
    Spill {
        #[command(subcommand)]
        cmd: SpillCmd,
    },

    #[command(
        about = "Install a catalog plugin or register a native executable (gray install plugin NAME)"
    )]
    Install {
        #[command(subcommand)]
        cmd: InstallCmd,
    },

    #[cfg(unix)]
    #[command(about = "Run chats on this machine for a Gray window on another one, over SSH")]
    Serve {
        #[command(subcommand)]
        cmd: Option<serve::ServeCmd>,
    },

    #[command(external_subcommand)]
    External(Vec<String>),
}

#[derive(Parser, Debug, Clone)]
pub enum SpillCmd {
    #[command(about = "Show the first N lines of a spill")]
    Head {
        #[arg(value_name = "HANDLE", help = "Spill handle, e.g. spill:abc123")]
        handle: String,

        #[arg(long, short = 'n', default_value_t = 50, help = "Number of lines")]
        lines: usize,
    },

    #[command(about = "Show the last N lines of a spill")]
    Tail {
        #[arg(value_name = "HANDLE", help = "Spill handle, e.g. spill:abc123")]
        handle: String,

        #[arg(long, short = 'n', default_value_t = 50, help = "Number of lines")]
        lines: usize,
    },

    #[command(about = "Show a 1-based line range from a spill")]
    Slice {
        #[arg(value_name = "HANDLE", help = "Spill handle, e.g. spill:abc123")]
        handle: String,

        #[arg(value_name = "START", help = "1-based starting line number")]
        start: usize,

        #[arg(long, short = 'n', default_value_t = 80, help = "Number of lines")]
        lines: usize,
    },

    #[command(about = "Search inside a spill")]
    Grep {
        #[arg(value_name = "HANDLE", help = "Spill handle, e.g. spill:abc123")]
        handle: String,

        #[arg(value_name = "PATTERN", help = "Regex pattern (literal with -F)")]
        pattern: String,

        #[arg(
            long,
            short = 'n',
            default_value_t = 0,
            help = "Context lines around each match"
        )]
        context: usize,

        #[arg(long, short, help = "Case-insensitive matching")]
        ignore_case: bool,

        #[arg(long, short = 'F', help = "Treat PATTERN as literal text, not regex")]
        literal: bool,

        #[arg(long, value_name = "N", help = "Cap the number of matches")]
        limit: Option<usize>,
    },
}

#[derive(Parser, Debug, Clone)]
pub enum SessionsCmd {
    #[command(about = "List saved sessions, newest first")]
    List {
        #[arg(long, help = "Include sessions from other directories")]
        all: bool,
        #[arg(long, default_value_t = 20, help = "Most sessions to show")]
        limit: usize,
    },
    #[command(
        about = "Keep a session for good, as a standing chat",
        after_help = "A standing chat is never pruned, and it is summarized when it goes idle, like General in the desktop app. Run it again to change something: what you leave out stays, and an empty value goes back to Gray's own setting.\nThe model, effort and pause are for turns that run with no window open."
    )]
    Keep {
        #[arg(required_unless_present = "new")]
        session: Option<String>,
        #[arg(
            long,
            conflicts_with = "session",
            requires = "name",
            help = "Start an empty session in this directory and keep that"
        )]
        new: bool,
        #[arg(long, help = "Name shown for the chat")]
        name: Option<String>,
        #[arg(long, value_name = "LABEL", help = "Who keeps it, such as a plugin")]
        by: Option<String>,
        #[arg(long, value_name = "ID", help = "Provider of the model")]
        provider: Option<String>,
        #[arg(long, help = "Model for background turns")]
        model: Option<String>,
        #[arg(long, help = "Thinking effort for background turns")]
        effort: Option<String>,
        #[arg(long, value_name = "true|false", help = "Hold background turns back")]
        paused: Option<bool>,
    },
    #[command(about = "Make a standing chat an ordinary session again")]
    Release { session: String },
    #[command(about = "Delete saved sessions older than N days")]
    Prune {
        #[arg(long, default_value_t = 90, help = "Age threshold in days")]
        older_than_days: u64,
    },
}

#[derive(Parser, Debug, Clone)]
pub enum CmdVerb {
    #[command(about = "List the command table as JSON")]
    List,

    #[command(about = "Run a command by name")]
    Run {
        #[arg(value_name = "NAME", help = "Command name, e.g. 'usage', 'compact'")]
        name: String,

        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARGS",
            help = "Arguments passed through to the command"
        )]
        args: Vec<String>,
    },

    #[command(about = "Answer a pending command interaction (option/select prompts)")]
    Interact {
        #[arg(
            value_name = "TOKEN",
            help = "Interaction token from the pending prompt"
        )]
        token: String,

        #[arg(
            value_name = "ACTION",
            help = "Chosen action; omit to re-show the prompt"
        )]
        action: Option<String>,
    },
}

#[derive(Parser, Debug, Clone)]
pub enum PluginCmd {
    #[command(about = "List installed plugins")]
    List,

    #[command(about = "Install plugins by index name, https URL, or local path")]
    Install {
        #[arg(
            value_name = "SPEC",
            num_args = 1..,
            required = true,
            help = "Plugin names from the index, https URLs, or local dirs/files"
        )]
        specs: Vec<String>,

        #[arg(short, long, help = "Reinstall even if already present")]
        force: bool,

        #[arg(short = 'y', long, help = "Skip the capability/trust prompt")]
        yes: bool,

        #[arg(
            long,
            value_name = "A,B",
            help = "Turn exactly these parts of a bundle on; every other part off"
        )]
        parts: Option<String>,
    },

    #[command(about = "List the parts of an installed bundle plugin")]
    Parts {
        #[arg(value_name = "BUNDLE")]
        bundle: String,

        #[arg(long, help = "Print the list as JSON")]
        json: bool,
    },

    #[command(about = "Remove an installed plugin")]
    Remove {
        #[arg(value_name = "NAME")]
        name: String,
    },

    #[command(about = "Update plugins — a name or 'all'")]
    Update {
        #[arg(default_value = "all", value_name = "NAME|all")]
        target: String,

        #[arg(long, help = "Only report what would update")]
        check: bool,
    },

    #[command(about = "Enable a disabled plugin")]
    Enable {
        #[arg(value_name = "NAME")]
        name: String,

        #[arg(long, help = "Load it in every GRAY_HOME (e.g. memory everywhere)")]
        global: bool,
    },

    #[command(about = "Disable a plugin without removing it")]
    Disable {
        #[arg(value_name = "NAME")]
        name: String,
    },

    #[command(about = "Run conformance checks on a plugin directory (for authors)")]
    Check {
        #[arg(value_name = "DIR")]
        dir: String,
    },

    #[command(about = "Show a plugin's declared capabilities; --all grants them")]
    Capabilities {
        #[arg(value_name = "NAME")]
        name: Option<String>,

        #[arg(long, help = "Grant every declared capability (needs NAME)")]
        all: bool,
    },

    #[command(about = "Print the guide to writing and changing plugins")]
    Docs,

    #[command(about = "Sync plugins for the active profile (default, bare, or custom)")]
    Sync {
        #[arg(
            long,
            value_name = "NAME",
            help = "Set and sync a profile (default, bare, custom)"
        )]
        profile: Option<String>,

        #[arg(short = 'y', long, help = "Skip the capability/trust prompt")]
        yes: bool,
    },
}

#[derive(Parser, Debug, Clone)]
pub enum InstallCmd {
    #[command(about = "Register a plugin command from the catalog, PATH, or GRAY_PLUGIN_PATH")]
    Plugin {
        #[arg(value_name = "NAME")]
        name: String,
    },
}
