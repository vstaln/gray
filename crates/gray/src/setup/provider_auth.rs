use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, anyhow};
use gray_core::credential::{CredentialEnvelope, CredentialError, CredentialSource};
use gray_plugin::ProviderModelsRequest;
use tokio_util::sync::CancellationToken;

use crate::auth::CredentialStore;
use crate::config::Config;
use crate::providers::registry::{InstalledProvider, ProviderRpc};
use crate::providers::runtime::ProviderRuntime;
use crate::setup::catalog::{
    AUTH_MODE_API_KEY, SavedConfig, load_saved_config_at, lock_saved_config_at,
    normalize_custom_base_url, save_saved_config_at, saved_config_path,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PluginLoginProgress {
    Started { verification_uri: String },
    Pending,
    CredentialSaved,
    Models(Vec<super::variants::CachedRow>),
    ModelsUnavailable(String),
    Cancelled,
    Failed(String),
    SignInNeeded(super::logins::SignIn),
}

pub(crate) async fn run_plugin_login(
    installed: InstalledProvider,
    cancel: CancellationToken,
    progress: tokio::sync::mpsc::UnboundedSender<PluginLoginProgress>,
) -> anyhow::Result<()> {
    if installed
        .auth_method
        .operations
        .iter()
        .any(|operation| operation == "chat")
    {
        return run_external_login(installed, cancel, progress).await;
    }
    let home = crate::setup::gray_home()?;
    let runtime = ProviderRuntime::start(installed.clone()).await?;
    let rpc = runtime.rpc();
    let operation = rpc
        .auth_start(&installed.provider.id, &installed.auth_method.id)
        .await
        .map_err(|e| anyhow!("provider login unavailable: {e}"))?;
    let _ = progress.send(PluginLoginProgress::Started {
        verification_uri: operation.verification_uri.clone(),
    });

    let mut opened_uri = None;
    if !operation.verification_uri.trim().is_empty() {
        crate::util::open_in_browser(&operation.verification_uri);
        opened_uri = Some(operation.verification_uri.clone());
    }

    let mut delay = std::time::Duration::from_millis(1_000);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = rpc.auth_cancel(&operation.operation_id).await;
                let _ = progress.send(PluginLoginProgress::Cancelled);
                return Ok(());
            }
            _ = tokio::time::sleep(delay) => {}
        }
        if cancel.is_cancelled() {
            let _ = rpc.auth_cancel(&operation.operation_id).await;
            let _ = progress.send(PluginLoginProgress::Cancelled);
            return Ok(());
        }
        match rpc.auth_poll(&operation.operation_id).await {
            Ok(gray_plugin::ProviderAuthPoll::Pending {
                retry_after_ms,
                verification_uri,
            }) => {
                if let Some(uri) = verification_uri
                    && opened_uri.as_deref() != Some(uri.as_str())
                {
                    crate::util::open_in_browser(&uri);
                    opened_uri = Some(uri);
                }
                delay = std::time::Duration::from_millis(
                    retry_after_ms.unwrap_or(2_000).clamp(200, 10_000),
                );
                let _ = progress.send(PluginLoginProgress::Pending);
            }
            Ok(gray_plugin::ProviderAuthPoll::Completed(material)) => {
                if cancel.is_cancelled() {
                    let _ = rpc.auth_cancel(&operation.operation_id).await;
                    let _ = progress.send(PluginLoginProgress::Cancelled);
                    return Ok(());
                }
                let envelope = CredentialEnvelope::new(
                    installed.plugin.clone(),
                    installed.provider.id.clone(),
                    installed.auth_method.id.clone(),
                    installed.profile_binding.clone(),
                    material,
                )
                .map_err(|e| anyhow!("provider credential rejected: {e}"))?;
                envelope
                    .credential
                    .validate()
                    .map_err(|e| anyhow!("provider credential rejected: {e}"))?;
                if envelope.credential.secrets.is_empty() {
                    let _ = progress.send(PluginLoginProgress::Failed(
                        "provider login returned no credential".into(),
                    ));
                    return Ok(());
                }
                let store = CredentialStore::new(home.join("auth.json"));
                store
                    .put_plugin(envelope.clone())
                    .context("cannot save provider credential")?;
                let _ = progress.send(PluginLoginProgress::CredentialSaved);
                let request = ProviderModelsRequest {
                    provider: installed.provider.id.clone(),
                    auth_method: installed.auth_method.id.clone(),
                    profile_binding: installed.profile_binding.clone(),
                    credential: envelope,
                };
                match rpc.models(request).await {
                    Ok(catalog) => {
                        let rows = super::context::plugin_catalog_rows(&catalog);
                        super::variants::register_rows(
                            &super::catalog::plugin_models_key(&installed.provider_id()),
                            &rows,
                        );
                        let _ = progress.send(PluginLoginProgress::Models(rows));
                    }
                    Err(_) => {
                        let _ = progress.send(PluginLoginProgress::ModelsUnavailable(
                            "provider model discovery unavailable".into(),
                        ));
                    }
                }
                return Ok(());
            }
            Ok(gray_plugin::ProviderAuthPoll::Failed(_)) => {
                let _ = progress.send(PluginLoginProgress::Failed(
                    "provider rejected login".into(),
                ));
                return Ok(());
            }
            Ok(gray_plugin::ProviderAuthPoll::Cancelled) => {
                let _ = progress.send(PluginLoginProgress::Cancelled);
                return Ok(());
            }
            Ok(gray_plugin::ProviderAuthPoll::OperationLost) => {
                let _ = progress.send(PluginLoginProgress::Failed(
                    "provider login was lost".into(),
                ));
                return Ok(());
            }
            Err(e) => {
                let _ = progress.send(PluginLoginProgress::Failed(format!(
                    "provider login unavailable: {e}"
                )));
                return Ok(());
            }
        }
    }
}

async fn run_external_login(
    installed: InstalledProvider,
    cancel: CancellationToken,
    progress: tokio::sync::mpsc::UnboundedSender<PluginLoginProgress>,
) -> anyhow::Result<()> {
    if cancel.is_cancelled() {
        let _ = progress.send(PluginLoginProgress::Cancelled);
        return Ok(());
    }
    let home = crate::setup::gray_home()?;
    let runtime = ProviderRuntime::start(installed.clone()).await?;
    let rpc = runtime.rpc();
    let store = CredentialStore::new(home.join("auth.json"));
    let source = crate::auth::shared_plugin_source(
        installed.clone(),
        store,
        Arc::clone(&runtime.rpc()) as Arc<dyn ProviderRpc>,
    );
    let _ = progress.send(PluginLoginProgress::Pending);
    match source.acquire().await {
        Ok(_) => {}
        Err(error @ CredentialError::ReauthRequired(_)) => {
            let plugin = installed.plugin.clone();
            let text = error.to_string();
            let reason = gray_core::credential::login_prompt(&text)
                .map(str::to_string)
                .unwrap_or(text);
            let message = reason.clone();
            let sign_in =
                tokio::task::spawn_blocking(move || super::logins::sign_in_for(&plugin, &reason))
                    .await
                    .ok()
                    .flatten();
            let _ = progress.send(match sign_in {
                Some(sign_in) => PluginLoginProgress::SignInNeeded(sign_in),
                None => PluginLoginProgress::Failed(message),
            });
            return Ok(());
        }
        Err(error) => {
            let _ = progress.send(PluginLoginProgress::Failed(format!("{error}")));
            return Ok(());
        }
    }
    if cancel.is_cancelled() {
        let _ = progress.send(PluginLoginProgress::Cancelled);
        return Ok(());
    }
    if let Err(error) = source.mark_relay_verified().await {
        let _ = progress.send(PluginLoginProgress::Failed(format!("{error}")));
        return Ok(());
    }
    let _ = progress.send(PluginLoginProgress::CredentialSaved);
    let request = ProviderModelsRequest {
        provider: installed.provider.id.clone(),
        auth_method: installed.auth_method.id.clone(),
        profile_binding: installed.profile_binding.clone(),
        credential: gray_core::credential::CredentialEnvelope::new(
            installed.plugin.clone(),
            installed.provider.id.clone(),
            installed.auth_method.id.clone(),
            installed.profile_binding.clone(),
            gray_core::credential::CredentialMaterial::empty(),
        )
        .map_err(|e| anyhow!("provider credential rejected: {e}"))?,
    };
    match rpc.models(request).await {
        Ok(catalog) => {
            let rows = super::context::plugin_catalog_rows(&catalog);
            super::variants::register_rows(
                &super::catalog::plugin_models_key(&installed.provider_id()),
                &rows,
            );
            let _ = progress.send(PluginLoginProgress::Models(rows));
        }
        Err(_) => {
            let _ = progress.send(PluginLoginProgress::ModelsUnavailable(
                "provider model discovery unavailable".into(),
            ));
        }
    }
    Ok(())
}

pub fn activate_plugin_connection(
    config: &mut Config,
    installed: &InstalledProvider,
    model: &str,
) -> anyhow::Result<()> {
    let path = saved_config_path()?;
    activate_plugin_connection_at(config, installed, model, &path)
}

fn activate_plugin_connection_at(
    config: &mut Config,
    installed: &InstalledProvider,
    model: &str,
    path: &Path,
) -> anyhow::Result<()> {
    let _lock = lock_saved_config_at(path)?;
    let mut saved = load_saved_config_at(path);
    config.base_url = installed.provider.transport.base_url.to_string();
    config.api_key = None;
    config.provider_id = installed.provider_id();
    config.credential_source = "plugin".to_string();
    config.auth_ref = installed.auth_ref();
    config.model = (!model.trim().is_empty()).then(|| model.to_string());
    saved.base_url = Some(config.base_url.clone());
    saved.api_key = None;
    saved.auth_mode = Some(installed.auth_method.kind.clone());
    saved.provider_id = config.provider_id.clone();
    saved.credential_source = config.credential_source.clone();
    saved.auth_ref = config.auth_ref.clone();
    saved.model = config.model.clone();

    apply_connection_effort(config, &mut saved);
    config.fast_mode = saved.fast_for(&crate::setup::context::limits_key(config));
    crate::setup::context::apply_model_limits(config, &saved);
    crate::config::export_provider_env(config);
    save_saved_config_at(path, &saved)
}

pub(crate) fn save_provider(config: &Config, saved: &mut SavedConfig) {
    let plugin = config.credential_source == "plugin";
    let same = match plugin {
        true => saved.auth_ref == config.auth_ref,
        false => {
            saved.credential_source != "plugin"
                && saved
                    .base_url
                    .as_deref()
                    .unwrap_or(crate::config::DEFAULT_BASE_URL)
                    == config.base_url
        }
    };
    if saved.provider_id == config.provider_id && same || crate::config::is_borrowed(config) {
        return;
    }
    saved.base_url = Some(config.base_url.clone());
    saved.api_key = config.api_key.clone().filter(|_| !plugin);
    saved.auth_mode = saved.api_key.is_some().then(|| AUTH_MODE_API_KEY.into());
    saved.provider_id = config.provider_id.clone();
    saved.credential_source = config.credential_source.clone();
    saved.auth_ref = config.auth_ref.clone();
}

fn clear_plugin_identity(config: &mut Config, saved: &mut SavedConfig) {
    config.provider_id.clear();
    config.credential_source.clear();
    config.auth_ref.clear();
    saved.provider_id.clear();
    saved.credential_source.clear();
    saved.auth_ref.clear();
}

fn api_key_selection_at(config: &mut Config, path: &Path) -> anyhow::Result<()> {
    let _lock = lock_saved_config_at(path)?;
    let mut saved = load_saved_config_at(path);
    clear_plugin_identity(config, &mut saved);
    crate::config::export_provider_env(config);
    save_saved_config_at(path, &saved)
}

pub fn select_api_key_connection(config: &mut Config) -> anyhow::Result<()> {
    let path = saved_config_path()?;
    api_key_selection_at(config, &path)
}

pub(crate) fn connect_saved_key_at(
    config: &mut Config,
    base_url: &str,
    key: &str,
    path: &Path,
    first_model: impl FnOnce() -> Option<String>,
) -> anyhow::Result<()> {
    let _cfg_lock = lock_saved_config_at(path)?;
    let mut saved = load_saved_config_at(path);

    let is_switching =
        saved.base_url.as_deref() != Some(base_url) || saved.credential_source == "plugin";
    config.base_url = base_url.to_string();
    config.api_key = Some(key.to_string());
    saved.base_url = Some(config.base_url.clone());
    saved.api_key = config.api_key.clone();
    saved.auth_mode = Some(AUTH_MODE_API_KEY.into());
    clear_plugin_identity(config, &mut saved);
    if is_switching {
        saved.model = first_model();
        config.model = saved.model.clone();
    } else if saved.model.is_none() {
        if let Some(m) = &config.model {
            saved.model = Some(m.clone());
        } else {
            saved.model = first_model();
            config.model = saved.model.clone();
        }
    } else {
        config.model = saved.model.clone();
    }
    save_saved_config_at(path, &saved)
}

pub fn connect_saved_key(config: &mut Config, base_url: &str, key: &str) -> anyhow::Result<()> {
    connect_saved_key_at(config, base_url, key, &saved_config_path()?, || {
        super::model_modal::cached_models_for(base_url, Some(key))
            .first()
            .map(|(id, _)| id.clone())
    })
}

pub(crate) fn apply_connection_effort(config: &mut Config, saved: &mut SavedConfig) {
    if std::env::var_os("GRAY_THINKING_EFFORT").is_some() {
        return;
    }
    let key = crate::setup::catalog::effort_memory_key(
        &config.provider_id,
        &config.base_url,
        config.model.as_deref().unwrap_or_default(),
    );
    config.thinking_effort = Some(
        saved
            .remembered_effort(&key)
            .unwrap_or_else(|| "high".to_string()),
    );
    saved.thinking_effort = config.thinking_effort.clone();
}

pub(crate) fn adopt_connection_effort(config: &mut Config) {
    let Ok(path) = saved_config_path() else {
        return;
    };
    let _cfg_lock = lock_saved_config_at(&path)
        .inspect_err(|e| log::warn!("cannot lock {} ({e:#})", path.display()))
        .ok();
    let mut saved = load_saved_config_at(&path);
    apply_connection_effort(config, &mut saved);
    config.fast_mode = saved.fast_for(&crate::setup::context::limits_key(config));
    crate::setup::context::apply_model_limits(config, &saved);
    if let Err(e) = save_saved_config_at(&path, &saved) {
        log::warn!("cannot save {} ({e:#})", path.display());
    }
}

pub fn settle_connect_config(
    config: &mut Config,
    before: Config,
    outcome: &anyhow::Result<crate::setup::ConnectOutcome>,
) {
    match outcome {
        Ok(crate::setup::ConnectOutcome::Dismissed) | Err(_) => *config = before,
        Ok(crate::setup::ConnectOutcome::Connected) => {
            let old_key = crate::setup::catalog::effort_memory_key(
                &before.provider_id,
                &before.base_url,
                before.model.as_deref().unwrap_or_default(),
            );
            let new_key = crate::setup::catalog::effort_memory_key(
                &config.provider_id,
                &config.base_url,
                config.model.as_deref().unwrap_or_default(),
            );
            if old_key != new_key {
                adopt_connection_effort(config);
            }
        }
        Ok(crate::setup::ConnectOutcome::Removed(_)) => {}
    }
}

pub fn saved_key_update(config: &Config, saved: &SavedConfig) -> Option<String> {
    if config.uses_plugin_credentials() || saved.credential_source == "plugin" {
        return None;
    }
    let same_endpoint = saved.base_url.as_deref().is_some_and(|url| {
        normalize_custom_base_url(url) == normalize_custom_base_url(&config.base_url)
    });
    let key = saved
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())?;
    (same_endpoint && config.api_key.as_deref() != Some(key)).then(|| key.to_string())
}

pub fn adopt_saved_key(config: &mut Config) -> bool {
    let Ok(path) = saved_config_path() else {
        return false;
    };
    match saved_key_update(config, &load_saved_config_at(&path)) {
        Some(key) => {
            config.api_key = Some(key);
            true
        }
        None => false,
    }
}
