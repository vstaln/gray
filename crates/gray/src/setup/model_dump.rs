use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::config::Config;

use super::catalog::{ConnectAuth, load_saved_config_at, saved_config_path};
use super::model_modal::{
    RowOrder, fetch_models_live, is_composite_id, picker_row_order, recent_head_for, row_levels,
};
use super::model_panes::{
    PaneProvider, Place, SavedLists, build_rail, cached_models, has_fast, place,
    provider_is_active, scoped_config,
};
use super::variants::Parts;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum DumpModels {
    Cached,
    Live,
}

const LIVE_BUDGET: Duration = Duration::from_secs(15);

const DUMP_BUDGET: Duration = Duration::from_secs(20);

fn bounded<T: Send + 'static>(d: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(d).ok()
}

pub(super) type Detected = std::collections::BTreeMap<String, super::catalog::Detected>;

pub(super) fn rail_ctx(
    config: &Config,
) -> (
    Vec<PaneProvider>,
    std::collections::BTreeMap<String, String>,
    Detected,
) {
    let ollama = super::context::ollama_last_seen().unwrap_or(false);
    let (rail, keys) = build_rail(config, ollama, None);
    let detected = super::presets::detect_connect_candidates(ollama, |k| std::env::var(k).ok());
    (rail, keys, detected)
}

fn usable(
    p: &PaneProvider,
    keys: &std::collections::BTreeMap<String, String>,
    detected: &Detected,
) -> bool {
    p.install.is_none()
        && p.item.id != "custom"
        && (p.adoptable(keys) || detected.contains_key(&p.item.id))
}

fn env_key(
    p: &PaneProvider,
    keys: &std::collections::BTreeMap<String, String>,
    config: &Config,
    detected: &Detected,
) -> Option<String> {
    p.key(keys, config).or_else(|| {
        detected
            .get(&p.item.id)
            .and_then(|d| d.env.clone().map(|(_, v)| v))
    })
}

fn ordered_rows(p: &PaneProvider, config: &Config, models: &[(String, String)]) -> Vec<Value> {
    let (mut current_id, recent_ids) = recent_head_for(&p.item.base_url);
    if !provider_is_active(p, config) {
        current_id = None;
    }
    let matched: Vec<&(String, String)> = models.iter().collect();
    let curated = super::context::curated_recommended(&p.item.id);
    let RowOrder {
        ordered,
        lead,
        sep,
        div_at,
        all_head,
    } = picker_row_order(
        &p.list_key,
        &matched,
        models,
        current_id.as_deref(),
        &recent_ids,
        curated.as_deref(),
        true,
    );
    ordered
        .iter()
        .enumerate()
        .map(|(i, (id, name))| {
            let group = if i < lead {
                "composite"
            } else if i < lead + sep {
                "recent"
            } else if all_head && i < lead + div_at {
                "recommended"
            } else {
                "other"
            };
            let efforts = row_levels(&p.list_key, id, false, &Parts::new());
            let shared = super::variants::row_shape(&p.list_key, id).is_some_and(|s| s.shared);
            json!({
                "id": id,
                "name": name,
                "fast": has_fast(&p.list_key, id, &efforts, models),
                "efforts": efforts,
                "group": group,
                "shared": shared,
                "current": Some(id.as_str()) == current_id.as_deref(),
            })
        })
        .collect()
}

pub fn dump_model_catalog_json(config: &Config, mode: DumpModels) -> Value {
    model_catalog(config, mode, None)
}

pub(crate) fn model_catalog(config: &Config, mode: DumpModels, provider: Option<String>) -> Value {
    let config = config.clone();
    bounded(DUMP_BUDGET, move || build_model_catalog(&config, mode, provider.as_deref())).unwrap_or_else(|| {
        json!({"version": 1, "active": null, "providers": [], "error": "model catalog timed out"})
    })
}

fn build_model_catalog(config: &Config, mode: DumpModels, provider: Option<&str>) -> Value {
    let (rail, keys, detected) = rail_ctx(config);
    let path = saved_config_path().ok();
    let saved = path
        .as_deref()
        .map(load_saved_config_at)
        .unwrap_or_default();
    let lists = SavedLists::load();

    let usable: Vec<&PaneProvider> = rail
        .iter()
        .filter(|p| usable(p, &keys, &detected))
        .collect();

    let mut models_of: HashMap<String, Vec<(String, String)>> = usable
        .iter()
        .map(|p| {
            (
                p.item.id.clone(),
                cached_models(lists.as_ref(), &saved, &p.list_key, &p.item.base_url),
            )
        })
        .collect();

    if mode == DumpModels::Live && !usable.is_empty() {
        let (tx, rx) = mpsc::channel();
        let mut groups: HashMap<_, (_, Vec<String>)> = HashMap::new();
        for p in &usable {
            if provider.is_some_and(|id| id != p.item.id) {
                continue;
            }
            let api_key = env_key(p, &keys, config, &detected);
            let key = (
                p.list_key.clone(),
                p.installed.as_ref().map(|i| {
                    (
                        i.plugin.clone(),
                        i.provider.id.clone(),
                        i.auth_method.id.clone(),
                    )
                }),
                p.item.base_url.clone(),
                api_key,
            );
            groups
                .entry(key)
                .or_insert_with(|| (p.installed.clone(), Vec::new()))
                .1
                .push(p.item.id.clone());
        }
        let pending = groups.len();
        for ((list_key, _, base, api_key), (installed, ids)) in groups {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let live = fetch_models_live(&list_key, installed, &base, api_key.as_deref());
                let _ = tx.send((ids, live));
            });
        }
        drop(tx);
        let deadline = Instant::now() + LIVE_BUDGET;
        let sort_base: HashMap<String, (String, String)> = usable
            .iter()
            .map(|p| {
                (
                    p.item.id.clone(),
                    (p.list_key.clone(), p.item.base_url.clone()),
                )
            })
            .collect();
        for _ in 0..pending {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok((ids, merged)) => {
                    if !merged.is_empty() {
                        for id in ids {
                            let mut rows = merged.clone();
                            if let Some((scope, base)) = sort_base.get(&id) {
                                saved.sort_models(scope, base, &mut rows);
                            }
                            models_of.insert(id, rows);
                        }
                    }
                }
                Err(_) => break,
            }
        }
    }

    let providers: Vec<Value> = usable
        .iter()
        .map(|p| {
            let (kind, group) = match &p.item.auth {
                ConnectAuth::Plugin { .. } => (
                    "plugin",
                    match place(p) {
                        Place::Group(g) => match g.label() {
                            "OAuth" => "oauth",
                            _ => "logins",
                        },
                        _ => "flat",
                    },
                ),
                ConnectAuth::ApiKey => (
                    "key",
                    match place(p) {
                        Place::Group(_) => "apikey",
                        _ => "flat",
                    },
                ),
                ConnectAuth::None => ("free", "flat"),
            };
            let rows = ordered_rows(
                p,
                config,
                models_of.get(&p.item.id).map(Vec::as_slice).unwrap_or(&[]),
            );
            let mut row = json!({
                "id": p.item.id,
                "name": p.item.name,
                "sublabel": p.item.sublabel,
                "kind": kind,
                "group": group,
                "active": provider_is_active(p, config),
                "connected": p.connected,
                "detected": p.detected,
                "removable": p.removable,
                "models": rows,
            });
            if mode == DumpModels::Cached && row["models"].as_array().is_none_or(Vec::is_empty) {
                row["models_note"] =
                    json!("no cached model list — run `gray --dump-models live` to fetch it");
            }
            row
        })
        .collect();

    let cached_mode = mode == DumpModels::Cached;
    let missing: Vec<String> = usable
        .iter()
        .filter(|p| models_of.get(&p.item.id).is_none_or(Vec::is_empty))
        .map(|p| p.item.id.clone())
        .collect();
    let mut doc = json!({
        "version": 1,
        "mode": if cached_mode { "cached" } else { "live" },
        "active": rail
            .iter()
            .find(|p| provider_is_active(p, config))
            .map(|p| p.item.id.clone()),
        "providers": providers,
        "offers": super::offers::list(&rail),
    });
    if cached_mode && !missing.is_empty() {
        doc["note"] = json!(
            "cached mode lists only the model ids Gray has already fetched; a provider with an empty \"models\" list has none cached yet — run `gray --dump-models live` to fetch them"
        );
    }
    doc
}

pub fn select_cli_provider(
    config: &mut Config,
    want: &str,
    cli_model: Option<&str>,
    explicit_parts: bool,
) -> anyhow::Result<()> {
    let cfg = config.clone();
    let Some((rail, keys, detected)) = bounded(DUMP_BUDGET, move || rail_ctx(&cfg)) else {
        anyhow::bail!("provider lookup timed out — the model catalog is busy, try again");
    };
    let want_l = want.to_lowercase();
    let Some(p) = rail
        .iter()
        .find(|p| p.item.id == want)
        .or_else(|| rail.iter().find(|p| p.item.id.to_lowercase() == want_l))
        .or_else(|| rail.iter().find(|p| p.item.name.to_lowercase() == want_l))
        .or_else(|| {
            rail.iter()
                .find(|p| p.installed.is_none() && p.item.base_url == want)
        })
        .or_else(|| {
            (want_l == crate::providers::registry::LEGACY_CHATGPT_PROVIDER)
                .then(|| {
                    rail.iter().find(|p| {
                        p.installed.as_ref().is_some_and(
                            crate::providers::InstalledProvider::is_bundled_chatgpt_plan,
                        )
                    })
                })
                .flatten()
        })
    else {
        let mut ids: Vec<&str> = rail
            .iter()
            .filter(|p| p.install.is_none() && p.item.id != "custom")
            .map(|p| p.item.id.as_str())
            .collect();
        ids.sort();
        anyhow::bail!("unknown provider '{want}' — known ids: {}", ids.join(", "));
    };
    if p.install.is_some() || p.item.id == "custom" {
        anyhow::bail!(
            "provider '{}' isn't installed — run `gray` and use /models to set it up",
            p.item.id
        );
    }
    let detected_env = detected.get(&p.item.id).and_then(|d| d.env.clone());
    if !p.adoptable(&keys) && detected_env.is_none() {
        anyhow::bail!(
            "provider '{}' has no credentials — run `gray` and use /models to connect or sign in",
            p.item.id
        );
    }

    let kept_model = config.model.clone();
    let before = super::context::limits_key(config);
    let explicit_model = cli_model.is_some() || std::env::var_os("GRAY_MODEL").is_some();
    *config = scoped_config(config, p, &keys);
    if config.api_key.is_none()
        && let Some((_, v)) = detected_env
    {
        config.api_key = Some(v);
    }
    if explicit_model {
        config.model = kept_model;
    }

    let path = saved_config_path().ok();
    let mut saved = path
        .as_deref()
        .map(load_saved_config_at)
        .unwrap_or_default();
    let lists = SavedLists::load();
    let models = cached_models(lists.as_ref(), &saved, &p.list_key, &p.item.base_url);

    if config.model.is_none() {
        config.model = models
            .iter()
            .find(|(id, _)| !is_composite_id(&p.list_key, id))
            .map(|(id, _)| id.clone());
    }
    let mut id_fast = false;
    if let Some(raw) = config.model.clone()
        && let Ok(canonical) = super::model_modal::validate_direct_model_id(&raw, &models)
    {
        match super::model_modal::decompose_model_variant(&canonical, &models) {
            Some((base, tier, fast)) => {
                config.model = Some(base);
                if let Some(tier) = tier
                    && std::env::var_os("GRAY_THINKING_EFFORT").is_none()
                {
                    config.thinking_effort = Some(tier);
                }
                id_fast = fast;
            }
            None => config.model = Some(canonical),
        }
    }
    let key = super::context::limits_key(config);
    if id_fast {
        config.fast_mode = Some(true);
    } else if key != before {
        config.fast_mode = saved.fast_for(&key);
    }
    super::context::apply_model_limits(config, &saved);

    if std::env::var_os("GRAY_THINKING_EFFORT").is_none() {
        super::provider_auth::apply_connection_effort(config, &mut saved);
    }
    if !explicit_parts && let Some(m) = config.model.clone() {
        config.model_parts = saved
            .parts_memory
            .get(&super::catalog::effort_memory_key(
                &config.provider_id,
                &config.base_url,
                &m,
            ))
            .cloned()
            .unwrap_or_default();
    }
    crate::config::export_provider_env(config);
    Ok(())
}
