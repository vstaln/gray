mod providers;

pub(crate) use providers::{
    EndpointProbe, LocalEndpointSuggestion, active_model, active_models_scope, ensure_disk_loaded,
    fetch_plugin_provider_models, load_provider_model_list, ollama_last_seen, ollama_running,
    plugin_catalog_rows, probe_custom_endpoint_detached, probe_local_endpoints,
    provider_model_list_in, provider_model_lists, request_cost, save_provider_model_rows,
    set_active_model, warm_plugin_model_context, warm_rates_from_disk_cache,
};
pub use providers::{
    KeyCheck, ModelMeta, ModelRate, ProviderMeta, cache_model_context,
    cache_model_context_if_absent, cache_model_meta, cache_model_reasoning, cached_model_ids,
    clamp_thinking_level, context_source, curated_recommended, fetch_live_provider_models,
    fetch_openrouter_catalog, fetch_provider_metadata, fetch_recommended_models, format_cost,
    friendly_model_name, get_cached_model_context, get_model_rate, load_models_cache_to_memory,
    model_meta, model_supports_reasoning, provider_meta, save_models_cache_to_disk,
    set_active_model_provider, supported_efforts, supported_thinking_levels, turn_cost,
    uncached_cost, verify_api_key,
};

static USER_CONTEXT_WINDOW: std::sync::OnceLock<std::sync::RwLock<Option<usize>>> =
    std::sync::OnceLock::new();

fn user_context_window_cell() -> &'static std::sync::RwLock<Option<usize>> {
    USER_CONTEXT_WINDOW.get_or_init(|| std::sync::RwLock::new(None))
}

pub fn set_user_context_window(v: Option<usize>) {
    if let Ok(mut g) = user_context_window_cell().write() {
        *g = v.filter(|&n| n > 0);
    }
}

pub fn get_user_context_window() -> Option<usize> {
    user_context_window_cell().read().ok().and_then(|g| *g)
}

static WINDOW_GIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static COMPACT_AT_GIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn hold_limits(window: bool, compact_at: bool) {
    WINDOW_GIVEN.store(window, std::sync::atomic::Ordering::Relaxed);
    COMPACT_AT_GIVEN.store(compact_at, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn apply_model_limits(
    config: &mut crate::Config,
    saved: &crate::setup::catalog::SavedConfig,
) {
    use std::sync::atomic::Ordering::Relaxed;
    if config.bare {
        return;
    }
    let key = limits_key(config);
    if !WINDOW_GIVEN.load(Relaxed) && std::env::var_os("GRAY_CONTEXT_WINDOW").is_none() {
        config.context_window = saved.window_for(&key);
        set_user_context_window(config.context_window);
    }
    if !COMPACT_AT_GIVEN.load(Relaxed) && std::env::var_os("GRAY_COMPACT_AT").is_none() {
        config.compact_at = saved.compact_at_for(&key);
    }
}

pub(crate) fn limits_key(config: &crate::Config) -> String {
    crate::setup::effort_memory_key(
        &config.provider_id,
        &config.base_url,
        config.model.as_deref().unwrap_or_default(),
    )
}

pub const DEFAULT_KEEP_RECENT_TOKENS: usize = 20_000;

static USER_RESERVE_TOKENS: std::sync::OnceLock<std::sync::RwLock<Option<usize>>> =
    std::sync::OnceLock::new();
static USER_KEEP_TOKENS: std::sync::OnceLock<std::sync::RwLock<Option<usize>>> =
    std::sync::OnceLock::new();

fn user_reserve_cell() -> &'static std::sync::RwLock<Option<usize>> {
    USER_RESERVE_TOKENS.get_or_init(|| std::sync::RwLock::new(None))
}
fn user_keep_cell() -> &'static std::sync::RwLock<Option<usize>> {
    USER_KEEP_TOKENS.get_or_init(|| std::sync::RwLock::new(None))
}

pub fn set_user_reserve_tokens(v: Option<usize>) {
    if let Ok(mut g) = user_reserve_cell().write() {
        *g = v.filter(|&n| n > 0);
    }
}

pub fn set_user_keep_recent_tokens(v: Option<usize>) {
    if let Ok(mut g) = user_keep_cell().write() {
        *g = v;
    }
}

pub fn user_keep_recent_tokens() -> usize {
    user_keep_cell()
        .read()
        .ok()
        .and_then(|g| *g)
        .unwrap_or(DEFAULT_KEEP_RECENT_TOKENS)
}

pub fn default_reserve_for_window(window: usize) -> usize {
    (window / 16).clamp(4096, 65_536)
}
pub fn default_keep_for_window(window: usize) -> usize {
    (window / 13).clamp(4096, 65_536)
}

pub fn user_reserve_tokens_for(window: usize) -> usize {
    user_reserve_cell()
        .read()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_else(|| default_reserve_for_window(window))
}

pub fn user_keep_for(window: usize) -> usize {
    user_keep_cell()
        .read()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_else(|| default_keep_for_window(window))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactAt {
    Auto,

    Tokens(usize),
}

pub fn parse_compact_at(s: &str) -> Option<CompactAt> {
    if s.trim().eq_ignore_ascii_case("auto") {
        return Some(CompactAt::Auto);
    }
    parse_context_window(s).map(CompactAt::Tokens)
}

impl serde::Serialize for CompactAt {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => ser.serialize_str("auto"),
            Self::Tokens(n) => ser.serialize_u64(*n as u64),
        }
    }
}

impl<'de> serde::Deserialize<'de> for CompactAt {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = CompactAt;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a token count or \"auto\"")
            }
            fn visit_u64<E>(self, n: u64) -> Result<CompactAt, E> {
                Ok(CompactAt::Tokens(n as usize))
            }
            fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<CompactAt, E> {
                u64::try_from(n)
                    .map(|n| CompactAt::Tokens(n as usize))
                    .map_err(|_| E::custom("compact_at must be positive"))
            }
            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<CompactAt, E> {
                parse_compact_at(s).ok_or_else(|| E::custom("expected \"auto\" or a token count"))
            }
        }
        d.deserialize_any(V)
    }
}

pub fn parse_context_window(s: &str) -> Option<usize> {
    let t = s.trim().to_lowercase().replace([',', '_', ' '], "");
    if t.is_empty() {
        return None;
    }

    let (num, mult) = if let Some(n) = t.strip_suffix('k') {
        (n, 1_000.0)
    } else if let Some(n) = t.strip_suffix('m') {
        (n, 1_000_000.0)
    } else {
        (t.as_str(), 1.0)
    };
    let num = num.trim();
    if num.is_empty() {
        return None;
    }
    let dots = num.bytes().filter(|&b| b == b'.').count();
    let plain = if dots > 1 {
        num.replace('.', "")
    } else {
        num.to_string()
    };
    if mult == 1.0 {
        if dots == 1 && !is_grouped_thousands(num) {
            return None;
        }
        if let Ok(n) = plain.parse::<usize>()
            && n > 0
        {
            return Some(n);
        }
        return None;
    }
    if let Ok(f) = plain.parse::<f64>() {
        let v = (f * mult).round() as usize;
        if v > 0 {
            return Some(v);
        }
    }
    None
}

fn is_grouped_thousands(num: &str) -> bool {
    let mut parts = num.split('.');
    match parts.next() {
        Some(first)
            if (1..=3).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_digit()) => {}
        _ => return false,
    }
    let mut groups = 0;
    for p in parts {
        if p.len() != 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        groups += 1;
    }
    groups > 0
}

pub fn extract_context_length_from_json(val: &serde_json::Value) -> Option<usize> {
    const KEYS: &[&str] = &[
        "context_length",
        "context_window",
        "max_context_length",
        "max_context_window",
        "max_position_embeddings",
        "max_model_len",
        "max_input_tokens",
        "max_sequence_length",
        "max_seq_len",
        "n_ctx_train",
        "n_ctx",
        "ctx_size",
    ];
    for key in KEYS {
        if let Some(v) = val.get(*key) {
            if let Some(n) = v.as_u64() {
                if n > 0 {
                    return Some(n as usize);
                }
            } else if let Some(s) = v.as_str()
                && let Ok(n) = s.parse::<usize>()
                && n > 0
            {
                return Some(n);
            }
        }
    }
    None
}

pub fn format_context_length(tokens: usize) -> String {
    if tokens >= 1_000_000 {
        let val = tokens as f64 / 1_000_000.0;
        let rounded = val.round();
        if (val - rounded).abs() < 0.05 {
            format!("{:.0}M", rounded)
        } else {
            format!("{:.1}M", val)
        }
    } else if tokens >= 1_000 {
        let val = tokens as f64 / 1000.0;
        let rounded = val.round();
        if (val - rounded).abs() < 0.05 {
            format!("{:.0}k", rounded)
        } else {
            let val_kibi = tokens as f64 / 1024.0;
            let rounded_kibi = val_kibi.round();
            if (val_kibi - rounded_kibi).abs() < 0.05 {
                format!("{:.0}k", rounded_kibi)
            } else {
                format!("{:.1}k", val)
            }
        }
    } else {
        tokens.to_string()
    }
}

pub fn resolve_model_context_length(model_name: &str) -> usize {
    if let Some(user) = get_user_context_window() {
        return user;
    }
    model_max_context(model_name)
}

pub fn model_price_cliff(config: &crate::Config) -> Option<u32> {
    let scope = crate::setup::variants::models_scope(config);
    crate::setup::variants::model_facts(&scope, config.model.as_deref()?)?.price_cliff
}

pub fn model_max_context(model_name: &str) -> usize {
    known_model_context(model_name).unwrap_or(256_000)
}

pub(crate) fn known_context_window(model_name: &str) -> Option<usize> {
    get_user_context_window().or_else(|| known_model_context(model_name))
}

pub(crate) fn known_model_context(model_name: &str) -> Option<usize> {
    ensure_disk_loaded();
    get_cached_model_context(model_name)
        .or_else(|| get_cached_model_context(&model_name.to_lowercase()))
        .or_else(|| {
            model_name
                .rsplit_once('/')
                .and_then(|(_, suffix)| get_cached_model_context(suffix))
        })
}

pub fn model_context_info(model_name: &str) -> (usize, String) {
    let tokens = resolve_model_context_length(model_name);
    let label = format_context_length(tokens);
    (tokens, label)
}

pub fn estimate_str_tokens(s: &str) -> usize {
    (s.len() as f64 / 4.0).ceil() as usize
}

#[derive(Debug, Clone, Default)]
pub struct ContextParts {
    pub system_prompt: usize,
    pub project_context: usize,
    pub tools: usize,
    pub messages: usize,
}

impl ContextParts {
    pub fn used(&self) -> usize {
        self.system_prompt
            .saturating_add(self.project_context)
            .saturating_add(self.tools)
            .saturating_add(self.messages)
    }

    pub fn free(&self, window: usize, reserve: usize) -> usize {
        window.saturating_sub(self.used().saturating_add(reserve))
    }

    pub fn grid_cells(&self, window: usize, reserve: usize) -> [usize; 6] {
        if window == 0 {
            return [0; 6];
        }
        let mut cells = [
            ((self.system_prompt as f64 / window as f64) * 100.0).round() as usize,
            ((self.project_context as f64 / window as f64) * 100.0).round() as usize,
            ((self.tools as f64 / window as f64) * 100.0).round() as usize,
            ((self.messages as f64 / window as f64) * 100.0).round() as usize,
            0,
            ((reserve as f64 / window as f64) * 100.0).round() as usize,
        ];
        let used: usize = cells[0] + cells[1] + cells[2] + cells[3] + cells[5];
        cells[4] = 100usize.saturating_sub(used.min(100));

        let total: usize = cells.iter().sum();
        if total > 100 {
            let mut over = total - 100;
            let mut idx: Vec<usize> = (0..6).collect();
            idx.sort_by_key(|&i| std::cmp::Reverse(cells[i]));
            for i in idx {
                if over == 0 {
                    break;
                }
                let cut = cells[i].min(over);
                cells[i] -= cut;
                over -= cut;
            }
        }
        cells
    }
}
