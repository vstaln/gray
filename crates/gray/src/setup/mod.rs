pub(crate) struct TuiSession {
    was_raw: bool,
}

impl TuiSession {
    pub(crate) fn acquire() -> std::io::Result<Self> {
        let was_raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
        if !was_raw {
            crossterm::terminal::enable_raw_mode()?;
        }
        Ok(Self { was_raw })
    }
}

pub(crate) type ModalTerminal = ratatui::Terminal<
    crate::composer::LeveledBackend<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
>;

pub(crate) fn open_modal() -> std::io::Result<(TuiSession, ModalTerminal)> {
    let (session, terminal) = open_modal_alt()?;
    drain_queued_events();
    Ok((session, terminal))
}

pub(crate) fn open_modal_queued() -> std::io::Result<(TuiSession, ModalTerminal)> {
    open_modal_alt()
}

fn open_modal_alt() -> std::io::Result<(TuiSession, ModalTerminal)> {
    let session = TuiSession::acquire()?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(
        stdout,
        crossterm::terminal::EnterAlternateScreen,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
        crossterm::cursor::Hide
    )?;
    let terminal = ratatui::Terminal::new(crate::composer::LeveledBackend::new(
        ratatui::backend::CrosstermBackend::new(stdout),
    ))?;
    Ok((session, terminal))
}

static TYPEAHEAD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub(crate) fn take_typeahead() -> String {
    std::mem::take(&mut *TYPEAHEAD.lock().unwrap_or_else(|e| e.into_inner()))
}

fn drain_queued_events() {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll, read};
    use std::time::Duration;

    let mut typed = String::new();
    for _ in 0..256 {
        match poll(Duration::ZERO) {
            Ok(true) => match read() {
                Ok(Event::Key(k))
                    if k.kind == KeyEventKind::Press
                        && (k.modifiers - KeyModifiers::SHIFT).is_empty() =>
                {
                    match k.code {
                        KeyCode::Char(c) if !(typed.is_empty() && c == ' ') => typed.push(c),
                        KeyCode::Backspace => {
                            typed.pop();
                        }
                        _ => typed.clear(),
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            },
            _ => break,
        }
    }
    *TYPEAHEAD.lock().unwrap_or_else(|e| e.into_inner()) = typed;
}

impl Drop for TuiSession {
    fn drop(&mut self) {
        use std::io::Write as _;
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::cursor::Show,
        );
        if self.was_raw {
            let _ = crossterm::terminal::enable_raw_mode();
        } else {
            let _ = crossterm::terminal::disable_raw_mode();
        }
        let _ = std::io::stdout().flush();
    }
}

pub mod catalog;
pub(crate) use catalog::effort_memory_key;
pub(crate) use catalog::save_auth_key;
pub use catalog::{
    AUTH_MODE_API_KEY, AUTH_MODE_NONE, Catalog, CatalogProvider, ConnectAuth, ConnectItem,
    SavedConfig, auto_update_enabled, build_connect_items, gray_home, intro_enabled,
    load_auth_keys, load_catalog, load_saved_config_at, lock_saved_config_at, mask_key_pretty,
    normalize_custom_base_url, save_saved_config_at, saved_config_path,
};
pub(crate) use catalog::{saved_config_locked, saved_config_locked_at};

pub fn user_home() -> anyhow::Result<std::path::PathBuf> {
    gray_core::paths::user_home()
        .ok_or_else(|| anyhow::anyhow!("cannot resolve the user home; set HOME"))
}

pub mod context;
pub use context::{
    CompactAt, ContextParts, DEFAULT_KEEP_RECENT_TOKENS, ModelRate, cache_model_context,
    cache_model_context_if_absent, cache_model_reasoning, cached_model_ids, clamp_thinking_level,
    context_source, default_keep_for_window, default_reserve_for_window, estimate_str_tokens,
    extract_context_length_from_json, fetch_live_provider_models, fetch_openrouter_catalog,
    fetch_provider_metadata, fetch_recommended_models, format_context_length, format_cost,
    friendly_model_name, get_cached_model_context, get_model_rate, get_user_context_window,
    load_models_cache_to_memory, model_context_info, model_max_context, model_price_cliff,
    model_supports_reasoning, parse_compact_at, parse_context_window, resolve_model_context_length,
    save_models_cache_to_disk, set_active_model_provider, set_user_context_window,
    set_user_keep_recent_tokens, set_user_reserve_tokens, supported_efforts,
    supported_thinking_levels, turn_cost, uncached_cost, user_keep_for, user_keep_recent_tokens,
    user_reserve_tokens_for,
};

pub mod ui;
pub(crate) use ui::centered_modal;
pub use ui::{BackgroundSnapshot, dim_color, render_dimmed_background};

pub(crate) mod accounts;
pub(crate) mod composite_rows;
mod context_modal;
mod install_manager;
mod login_pty;
mod logins;
mod model_dump;
mod model_modal;
mod model_panes;
pub(crate) mod offers;
mod plugins_modal;
pub(crate) mod presets;
pub(crate) mod theme_modal;
pub(crate) mod variants;

pub use context_modal::{ContextModalExit, compaction_label, run_context_modal};
mod connect;
mod connect_draw;
mod provider_auth;
mod recommend;

pub use connect::{ConnectOutcome, active_connect_id, run_connect_modal, run_connect_modal_for};
pub(crate) use install_manager::{ManagerItem, ManagerSpec, run_install_manager};
pub(crate) use model_dump::model_catalog;
pub use model_dump::{DumpModels, dump_model_catalog_json, select_cli_provider};
pub(crate) use model_modal::{
    VARIANT_EFFORT_WORDS, canonical_model_rows, canonicalize_adopted_model, composite_label_for,
    composite_label_parts_for, decompose_model_variant, effort_chip, effort_owner, picker_scope,
    provider_models_for_config, row_levels, saved_models_for, selected_model_label,
    selection_parts, validate_direct_model_id, variant_owner, wire_model_for,
};
pub(crate) use model_panes::{PanesOutcome, run_model_panes};
pub(crate) use model_panes::{offers_fast, runs_fast};
pub(crate) use plugins_modal::run_plugins_manager;
pub(crate) use provider_auth::{
    PluginLoginProgress, adopt_connection_effort, apply_connection_effort, run_plugin_login,
    save_provider,
};
pub use provider_auth::{
    activate_plugin_connection, adopt_saved_key, connect_saved_key, select_api_key_connection,
};
pub(crate) use theme_modal::run_theme_picker;

use crate::{config::Config, tui::print_wrapped};

pub const THINKING_LEVELS: &[(&str, &str)] = &[
    ("off", "No reasoning"),
    ("minimal", "Very brief reasoning"),
    ("low", "Light reasoning"),
    ("medium", "Moderate reasoning"),
    ("high", "Deep reasoning"),
    ("xhigh", "Very deep reasoning"),
    ("max", "Maximum reasoning"),
    ("ultra", "Maximum reasoning, shared across subagents"),
    ("persistent", "Keeps working for up to 24 hours"),
];

pub(crate) fn plain_thinking_levels() -> &'static [(&'static str, &'static str)] {
    let modes = THINKING_LEVELS.iter().position(|(l, _)| *l == "ultra");
    &THINKING_LEVELS[..modes.unwrap_or(THINKING_LEVELS.len())]
}

pub fn warm_unknown_context(config: &Config) {
    let known = |m: &str| context::known_context_window(m).is_some();
    if !config.uses_plugin_credentials() && config.model.as_deref().is_some_and(|m| !known(m)) {
        warm_model_context_cache(config);
    }
}

pub fn warm_model_context_cache(config: &Config) {
    let base = config.base_url.clone();
    let key = config.api_key.clone();
    tokio::task::spawn_blocking(move || {
        fetch_live_provider_models(&base, key.as_deref());
    });
}

pub(crate) const WELCOME_HEADLINE: &str = "Welcome to Gray by alignment";
pub(crate) const WELCOME_TAGLINE: &str =
    "Gray is a minimal agent that runs tools, edits code, and works with any model provider.";

pub async fn run_onboarding(config: &mut Config) -> anyhow::Result<bool> {
    let model_ok = config
        .model
        .as_deref()
        .is_some_and(|m| !m.trim().is_empty());
    let key_ok = config
        .api_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty());
    if model_ok && key_ok {
        let _ = crossterm::terminal::disable_raw_mode();
        crate::tui::clear_screen();
        print!("\r\n");
        crate::tui::print_logo();
        print!("\r\n");
        print_wrapped(&format!("\x1b[2m{WELCOME_HEADLINE}\x1b[0m"), 2);
        print_wrapped(&format!("\x1b[2m{WELCOME_TAGLINE}\x1b[0m"), 2);
        print!("\r\n");
        let model = config.model.as_deref().unwrap_or("default");
        print_wrapped(&format!("using {model} — /models to change"), 2);
        print!("\r\n");
        return Ok(true);
    }

    match connect::run_onboarding_modal(config)? {
        ConnectOutcome::Connected => Ok(true),
        ConnectOutcome::Removed(_) | ConnectOutcome::Dismissed => Ok(false),
    }
}
