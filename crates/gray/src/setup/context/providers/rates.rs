#[derive(Debug, Clone, Default)]
pub struct ModelRate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,

    pub has_cache_prices: bool,
}

pub(super) static MODEL_RATES: std::sync::OnceLock<
    std::sync::RwLock<std::collections::HashMap<String, ModelRate>>,
> = std::sync::OnceLock::new();

pub(super) fn model_rates_cell()
-> &'static std::sync::RwLock<std::collections::HashMap<String, ModelRate>> {
    MODEL_RATES.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}

pub(super) fn cache_model_rate_if_absent(model_id: &str, rate: ModelRate) {
    if let Ok(mut g) = model_rates_cell().write() {
        g.entry(model_id.to_string())
            .or_insert_with(|| rate.clone());
        g.entry(model_id.to_lowercase()).or_insert(rate);
    }
}

pub fn get_model_rate(model_id: &str) -> Option<ModelRate> {
    if let Ok(g) = model_rates_cell().read() {
        if let Some(r) = g.get(model_id).cloned() {
            return Some(r);
        }
        let lower = model_id.to_lowercase();
        if let Some(r) = g.get(&lower).cloned() {
            return Some(r);
        }
        if let Some((_, suffix)) = model_id.rsplit_once('/')
            && let Some(r) = g.get(suffix).cloned()
        {
            return Some(r);
        }
    }
    None
}

pub fn turn_cost(usage: &gray_core::event::Usage, model: &str) -> Option<f64> {
    let r = get_model_rate(model)?;
    let (input, output, cache_read, cache_write, has_cache) = (
        r.input,
        r.output,
        r.cache_read,
        r.cache_write,
        r.has_cache_prices,
    );
    let read = usage.cache_read_input_tokens as f64;
    let write = usage.cache_write_input_tokens as f64;
    let mut fresh = usage.non_cached_input_tokens as f64;
    if fresh == 0.0 {
        fresh = (usage.input_tokens as f64 - read - write).max(0.0);
    }
    let input_cost = if has_cache {
        fresh * input + read * cache_read + write * cache_write
    } else {
        (fresh + read + write) * input
    };
    Some(input_cost + usage.output_tokens as f64 * output)
}

pub fn uncached_cost(usage: &gray_core::event::Usage, model: &str) -> Option<f64> {
    let r = get_model_rate(model)?;
    Some(usage.input_tokens as f64 * r.input + usage.output_tokens as f64 * r.output)
}

pub fn format_cost(usd: f64) -> String {
    if usd >= 1.0 {
        return format!("${:.2}", usd);
    }
    let trimmed = format!("{:.4}", usd)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string();
    if trimmed == "0" {
        return if usd > 0.0 {
            "<$0.0001".to_string()
        } else {
            "$0".to_string()
        };
    }
    format!("${trimmed}")
}
