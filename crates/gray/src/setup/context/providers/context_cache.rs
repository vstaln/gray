use super::*;

#[derive(Clone, Copy)]
pub(super) struct KnownContext {
    pub(super) length: usize,
    pub(super) source: &'static str,
}

pub(super) static MODEL_CONTEXT_CACHE: std::sync::OnceLock<
    std::sync::RwLock<std::collections::HashMap<String, KnownContext>>,
> = std::sync::OnceLock::new();

pub(super) fn model_context_cache()
-> &'static std::sync::RwLock<std::collections::HashMap<String, KnownContext>> {
    MODEL_CONTEXT_CACHE.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}

pub fn cache_model_context(model_id: &str, length: usize) {
    cache_model_context_with_source(model_id, length, "live", true);
}

fn cached_context(model_id: &str) -> Option<KnownContext> {
    let known = model_context_cache().read().ok()?;
    known
        .get(model_id)
        .or_else(|| known.get(&model_id.to_lowercase()))
        .copied()
}

pub fn get_cached_model_context(model_id: &str) -> Option<usize> {
    cached_context(model_id).map(|known| known.length)
}

pub(super) fn known_context(model_name: &str) -> Option<KnownContext> {
    ensure_disk_loaded();
    cached_context(model_name).or_else(|| cached_context(model_name.rsplit_once('/')?.1))
}

pub(crate) fn known_model_context(model_name: &str) -> Option<usize> {
    known_context(model_name).map(|known| known.length)
}

pub fn cache_model_context_if_absent(model_id: &str, length: usize) {
    cache_model_context_with_source(model_id, length, "plugin", false);
}

pub(super) fn cache_model_context_with_source(
    model_id: &str,
    length: usize,
    source: &'static str,
    overwrite: bool,
) {
    if length == 0 {
        return;
    }
    if let Ok(mut known) = model_context_cache().write()
        && (overwrite || !known.contains_key(model_id))
    {
        let fact = KnownContext { length, source };
        known.insert(model_id.to_string(), fact);
        let lower = model_id.to_lowercase();
        if overwrite {
            known.insert(lower, fact);
        } else {
            known.entry(lower).or_insert(fact);
        }
    }
}

pub fn context_source(model: &str) -> &'static str {
    if get_user_context_window().is_some() {
        return "override";
    }
    known_context(model).map_or("guess", |known| known.source)
}

pub(super) fn json_usize(v: &serde_json::Value) -> Option<usize> {
    v.as_u64()
        .map(|n| n as usize)
        .or_else(|| v.as_f64().map(|f| f as usize))
}
