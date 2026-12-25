use std::time::Duration;

use serde_json::{Value, json};

use super::catalog::{self, ConnectAuth};
use super::context::{self, EndpointProbe, KeyCheck};
use super::model_modal::fetch_models_live;
use super::model_panes::PaneProvider;
use super::provider_auth::{PluginLoginProgress, run_plugin_login};
use crate::config::Config;

const APPROVAL: Duration = Duration::from_secs(300);

pub(crate) fn list(rail: &[PaneProvider]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    rail.iter()
        .filter(|p| !p.connected && p.item.id != "custom" && !reads_env_only(p))
        .filter(|p| seen.insert(p.item.id.as_str()))
        .map(|p| {
            json!({
                "id": p.item.id,
                "name": p.item.name,
                "needs": match &p.item.auth {
                    ConnectAuth::Plugin { .. } => "sign_in",
                    ConnectAuth::ApiKey if p.detected => "nothing",
                    ConnectAuth::ApiKey => "key",
                    ConnectAuth::None => "nothing",
                },
                "key_url": super::presets::key_url(&p.item.id),
            })
        })
        .collect()
}

fn reads_env_only(p: &PaneProvider) -> bool {
    p.installed.as_ref().is_some_and(|i| {
        i.auth_method.kind == "api_key"
            && (i.auth_method.id.ends_with("-api-key") || i.auth_method.id == "local")
    })
}

fn found(rail: &[PaneProvider], id: &str) -> Result<usize, String> {
    rail.iter()
        .position(|p| p.item.id == id)
        .ok_or_else(|| format!("There is no provider called {id}"))
}

fn check_key(name: &str, base: &str, key: &str) -> Result<(), String> {
    match context::verify_api_key(base, key) {
        KeyCheck::Rejected(status) => Err(format!("{name} rejected this key (HTTP {status})")),
        KeyCheck::Valid | KeyCheck::Unknown => Ok(()),
    }
}

fn custom(address: &str, key: Option<&str>) -> Result<Value, String> {
    let base = catalog::normalize_custom_base_url(address);
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("The address must start with http:// or https://".into());
    }
    let id = catalog::custom_key_id(&base);
    let plain = |e: anyhow::Error| format!("{e:#}");
    if let Some(key) = key {
        check_key("The server", &base, key)?;
        catalog::save_auth_key(&id, key).map_err(plain)?;
    } else {
        let probe = context::probe_custom_endpoint_detached(&base);
        match probe.recv_timeout(Duration::from_secs(20)) {
            Ok(EndpointProbe::Up { .. }) => {}
            Ok(EndpointProbe::Auth) => return Ok(json!({"needs": "key", "base_url": base})),
            _ => return Err(format!("{base} did not answer")),
        }
    }
    let path = catalog::custom_endpoints_path().map_err(plain)?;
    catalog::upsert_custom_endpoint_at(&path, &base, key.is_none()).map_err(plain)?;
    Ok(json!({"provider": id}))
}

async fn sign_in(p: &PaneProvider) -> Result<Value, String> {
    let installed = p.installed.clone().ok_or("This plugin is not installed")?;
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let cancel = tokio_util::sync::CancellationToken::new();
    let stop = cancel.clone();
    let run = tokio::spawn(async move { run_plugin_login(installed, stop, tell).await });
    let mut saved = false;
    let read = async {
        while let Some(step) = told.recv().await {
            match step {
                PluginLoginProgress::CredentialSaved => saved = true,
                PluginLoginProgress::Models(rows) => {
                    context::save_provider_model_rows(&catalog::plugin_models_key(&p.item.id), rows)
                }
                PluginLoginProgress::SignInNeeded(login) => {
                    let mut line = login.argv;
                    line.extend(["account".into(), "add".into(), login.label]);
                    return Err(Ok(json!({"needs": "terminal", "run": line})));
                }
                PluginLoginProgress::Failed(why) => return Err(Err(why)),
                PluginLoginProgress::Cancelled => return Err(Err("Sign-in was cancelled".into())),
                PluginLoginProgress::Started { .. }
                | PluginLoginProgress::Pending
                | PluginLoginProgress::ModelsUnavailable(_) => {}
            }
        }
        Ok(())
    };
    match tokio::time::timeout(APPROVAL, read).await {
        Ok(Err(ended)) => return ended,
        Ok(Ok(())) => {}
        Err(_) => {
            cancel.cancel();
            return Err("The sign-in was not approved in time".into());
        }
    }
    match run.await {
        Ok(Err(e)) => Err(format!("{e:#}")),
        _ if saved => Ok(json!({"provider": p.item.id})),
        _ => Err("The sign-in did not finish".into()),
    }
}

pub(crate) async fn connect(config: &Config, asked: &Value) -> Result<Value, String> {
    let key = asked["key"].as_str().map(str::trim);
    let key = key.filter(|k| !k.is_empty()).map(str::to_string);
    if let Some(address) = asked["base_url"].as_str().map(str::to_string) {
        return blocking(move || custom(&address, key.as_deref())).await;
    }
    let id = asked["provider"].as_str().unwrap_or_default().to_string();
    let config = config.clone();
    let (mut rail, _, seen) = blocking(move || Ok(super::model_dump::rail_ctx(&config))).await?;
    let p = rail.swap_remove(found(&rail, &id)?);
    match &p.item.auth {
        ConnectAuth::Plugin { .. } => sign_in(&p).await,
        ConnectAuth::ApiKey => {
            let known = seen.get(&id).and_then(|d| d.env.clone()).map(|(_, v)| v);
            let Some(key) = key.or(known) else {
                return Ok(json!({"needs": "key"}));
            };
            blocking(move || {
                check_key(&p.item.name, &p.item.base_url, &key)?;
                catalog::save_auth_key(&p.item.id, &key).map_err(|e| format!("{e:#}"))?;
                Ok(json!({"provider": p.item.id}))
            })
            .await
        }
        ConnectAuth::None => {
            blocking(move || {
                match fetch_models_live(&p.list_key, None, &p.item.base_url, None).is_empty() {
                    true => Err(format!("{} did not answer", p.item.name)),
                    false => Ok(json!({"provider": p.item.id})),
                }
            })
            .await
        }
    }
}

pub(crate) async fn disconnect(config: &mut Config, id: &str) -> Result<Value, String> {
    let now = config.clone();
    let (rail, ..) = blocking(move || Ok(super::model_dump::rail_ctx(&now))).await?;
    let item = &rail[found(&rail, id)?].item;
    super::connect::forget_provider(item, config).map_err(|e| format!("{e:#}"))?;
    Ok(json!({"provider": id}))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}
