use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};

use gray_core::agent::{Agent, FALLBACK_READY};

use super::handlers::{apply_model_selection_at, switch_agent_model};
use crate::config::Config;
use crate::setup::catalog::Fallback;

pub(crate) const CONTINUE: &str = "Continue where you left off.";

static TRIED: Mutex<Vec<Fallback>> = Mutex::new(Vec::new());

pub(crate) fn forget() {
    TRIED.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

pub(crate) fn begin(prompt: &str, config: &Config) {
    if prompt != CONTINUE {
        forget();
    }
    FALLBACK_READY.store(untried(config).is_some(), Ordering::Relaxed);
}

fn untried(config: &Config) -> Option<Fallback> {
    let path = crate::setup::saved_config_path().ok()?;
    let listed = crate::setup::load_saved_config_at(&path).fallbacks;
    let current = crate::usage_cache::provider_key(&config.provider_id);
    let tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    listed.into_iter().find(|f| {
        let serving = config.model.as_deref() == Some(f.model.as_str())
            && crate::usage_cache::provider_key(&f.provider) == current;
        !serving && !tried.contains(f)
    })
}

fn next(config: &Config) -> Option<Fallback> {
    let found = untried(config);
    let mut tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    match &found {
        Some(f) => tried.push(f.clone()),
        None => tried.clear(),
    }
    found
}

fn select(config: &Config, to: &Fallback) -> Result<Config, String> {
    let mut picked = config.clone();
    crate::setup::select_cli_provider(&mut picked, &to.provider, Some(&to.model), false)
        .map_err(|e| format!("{e:#}"))?;
    let effort = config.thinking_effort.clone();
    apply_model_selection_at(&mut picked, &to.model, effort.as_deref(), None, None)?;
    Ok(picked)
}

pub(crate) async fn take_over(
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
) -> bool {
    while let Some(to) = next(config) {
        match select(config, &to) {
            Ok(picked) => *config = picked,
            Err(e) => {
                super::say_err(tui, &format!("Could not fall back to {}: {e}", to.model));
                continue;
            }
        }
        crate::config::export_provider_env(config);
        switch_agent_model(agent, config, cwd, session_id, tui).await;
        let name = crate::setup::selected_model_label(config).unwrap_or(to.model);
        super::say(tui, &format!("Limit reached. Continuing with {name}."));
        return true;
    }
    false
}
