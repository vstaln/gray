use super::*;

#[derive(serde::Deserialize)]
pub struct OpenRouter {
    pub(super) data: Vec<OpenRouterModel>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct OpenRouterModel {
    id: serde_json::Value,
    supported_parameters: serde_json::Value,
    pricing: serde_json::Value,
    architecture: serde_json::Value,
    created: serde_json::Value,
    context_length: serde_json::Value,
}

pub(super) fn apply_openrouter(list: OpenRouter) -> usize {
    fn num(v: Option<&serde_json::Value>) -> Option<f64> {
        let v = v?;
        v.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| v.as_f64())
            .filter(|f| f.is_finite() && *f >= 0.0)
    }
    let mut n = 0;
    for m in &list.data {
        let Some(id) = m.id.as_str() else {
            continue;
        };
        let suffix = id.rsplit_once('/').map_or(id, |(_, s)| s);
        let mut keys = vec![id.to_string(), suffix.to_string(), suffix.replace('.', "-")];
        keys.dedup();
        let params = m.supported_parameters.as_array();
        let has = |p: &str| params.map(|a| a.iter().any(|x| x.as_str() == Some(p)));
        let price = |k: &str| num(m.pricing.get(k));
        let rate = match (price("prompt"), price("completion")) {
            (Some(input), Some(output)) if input > 0.0 || output > 0.0 => {
                let (read, write) = (price("input_cache_read"), price("input_cache_write"));
                let tiers = m.pricing["overrides"].as_array().into_iter().flatten();
                let tiers = tiers
                    .filter_map(|tier| {
                        let price = |k: &str| num(tier.get(k));
                        Some(RateTier {
                            above: tier["min_prompt_tokens"].as_u64()? as usize,
                            input: price("prompt")?,
                            output: price("completion")?,
                            cache_read: price("input_cache_read"),
                            cache_write: price("input_cache_write"),
                            cache_write_hour: price("input_cache_write_1h"),
                        })
                    })
                    .collect();
                Some(ModelRate {
                    input,
                    output,
                    cache_read: read.unwrap_or(0.0),
                    cache_write: write.unwrap_or(0.0),
                    cache_write_hour: price("input_cache_write_1h"),
                    has_cache_prices: read.is_some() || write.is_some(),
                    tiers,
                })
            }
            _ => None,
        };
        let meta = ModelMeta {
            tool_call: has("tools"),
            text_only: m
                .architecture
                .get("output_modalities")
                .and_then(|v| v.as_array())
                .map(|o| o.len() == 1 && o[0].as_str() == Some("text")),
            release_date: m
                .created
                .as_i64()
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|d| d.format("%Y-%m-%d").to_string()),
            family: None,
        };
        let context = json_usize(&m.context_length).filter(|&v| v >= 1024);
        for key in &keys {
            if let Some(len) = context {
                cache_model_context_with_source(key, len, "openrouter", false);
            }
            if let Some(r) = has("reasoning") {
                cache_model_reasoning(key, r);
            }
            cache_model_meta(key, meta.clone());
            if let Some(rate) = &rate {
                cache_model_rate_if_absent(key, rate.clone());
            }
        }
        n += 1;
    }
    n
}

pub async fn fetch_openrouter_catalog() -> usize {
    const URL: &str = "https://openrouter.ai/api/v1/models";
    let n = load_catalog("openrouter.json", URL, apply_openrouter).await;
    if n > 0 {
        save_models_cache_to_disk();
    }
    n
}

#[derive(serde::Deserialize)]
pub(super) struct RecommendedModels {
    pub(super) providers: Option<std::collections::BTreeMap<String, Vec<String>>>,
}

pub(super) static RECOMMENDED_MODELS: std::sync::OnceLock<
    std::sync::RwLock<std::collections::BTreeMap<String, Vec<String>>>,
> = std::sync::OnceLock::new();

pub(super) fn recommended_cell()
-> &'static std::sync::RwLock<std::collections::BTreeMap<String, Vec<String>>> {
    RECOMMENDED_MODELS.get_or_init(|| std::sync::RwLock::new(std::collections::BTreeMap::new()))
}

pub fn curated_recommended(connect_id: &str) -> Option<Vec<String>> {
    recommended_cell()
        .read()
        .ok()?
        .get(connect_id)
        .cloned()
        .or_else(|| (connect_id == "fireworks-ai").then(|| vec!["auto".into()]))
}

pub(super) fn apply_recommended(list: RecommendedModels) -> usize {
    let providers = list.providers.unwrap_or_default();
    let n = providers.values().map(Vec::len).sum();
    if let Ok(mut g) = recommended_cell().write() {
        *g = providers;
    }
    n
}

pub async fn fetch_recommended_models() -> usize {
    load_catalog(
        "recommended.json",
        "https://gray.alignment.id/models/recommended.json",
        apply_recommended,
    )
    .await
}
