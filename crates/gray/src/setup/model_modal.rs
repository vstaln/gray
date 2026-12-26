use super::*;

pub(crate) fn provider_models_for_config(config: &Config) -> (String, Vec<(String, String)>) {
    let (name, _key, plugin) = picker_scope(config);
    let models = match plugin {
        Some(installed) => super::context::fetch_plugin_provider_models(installed),
        None => picker_models_for(&config.base_url, config.api_key.as_deref()),
    };
    (name, models)
}

pub(crate) fn picker_scope(
    config: &Config,
) -> (String, String, Option<crate::providers::InstalledProvider>) {
    if config.uses_plugin_credentials()
        && let Ok(home) = super::catalog::gray_home()
        && let Some(installed) = crate::providers::ProviderRegistry::load_cached(&home)
            .installed()
            .into_iter()
            .find(|p| p.provider_id() == config.provider_id)
    {
        let key = super::catalog::plugin_models_key(&installed.provider_id());
        return (installed.provider.name.clone(), key, Some(installed));
    }
    let catalog = load_catalog().unwrap_or_default();
    let name = catalog
        .iter()
        .find(|(_, p)| p.base_url == config.base_url)
        .map(|(_, p)| p.name.clone())
        .unwrap_or_else(|| "Custom".to_string());
    (name, config.base_url.clone(), None)
}

pub(crate) fn saved_models_for(list_key: &str, sort_base: &str) -> Vec<(String, String)> {
    let mut models = super::context::load_provider_model_list(list_key);
    saved_config_locked().sort_models(list_key, sort_base, &mut models);
    models
}

pub(crate) fn validate_direct_model_id(
    raw: &str,
    models: &[(String, String)],
) -> Result<String, String> {
    let input = raw.trim();
    if input.is_empty() {
        return Err("usage: /models <model-id> — type /models to browse models".to_string());
    }
    if models.is_empty() {
        return Ok(input.to_string());
    }
    if let Some((id, _)) = models.iter().find(|(id, _)| id == input) {
        return Ok(id.clone());
    }
    let lower = input.to_lowercase();
    if let Some((id, _)) = models.iter().find(|(id, _)| id.to_lowercase() == lower) {
        return Ok(id.clone());
    }
    if let Some((id, _)) = models.iter().find(|(_, name)| name.to_lowercase() == lower) {
        return Ok(id.clone());
    }
    if !input.contains('/') {
        let tails: Vec<&(String, String)> = models
            .iter()
            .filter(|(id, _)| {
                id.rsplit('/')
                    .next()
                    .is_some_and(|t| t.to_lowercase() == lower)
            })
            .collect();
        if tails.len() == 1 {
            return Ok(tails[0].0.clone());
        }
        if tails.len() > 1 {
            let mut ids: Vec<&str> = tails.iter().map(|(id, _)| id.as_str()).collect();
            ids.sort();
            let shown = ids.iter().take(5).copied().collect::<Vec<_>>().join(", ");
            return Err(format!(
                "ambiguous model '{input}' — matches {} models ({shown}{}); type /models to pick",
                ids.len(),
                if ids.len() > 5 { ", …" } else { "" },
            ));
        }
    }
    Err(format!(
        "unknown model '{input}' — no match; type /models to browse {} models",
        models.len(),
    ))
}

mod variants;
pub(crate) use variants::*;
mod rows;
pub(crate) use rows::*;
mod pricing;
pub(crate) use pricing::*;
mod catalog;
pub(crate) use catalog::*;
mod draw;
pub(crate) use draw::*;
