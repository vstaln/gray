#[derive(Debug, Clone, Default)]
pub struct ModelRate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,

    pub cache_write_hour: Option<f64>,

    pub has_cache_prices: bool,

    pub tiers: Vec<RateTier>,
}

#[derive(Debug, Clone)]
pub struct RateTier {
    pub above: usize,
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_hour: Option<f64>,
}

impl ModelRate {
    fn kept_for(mut self, life: std::time::Duration) -> Self {
        if life >= LONG_CACHE
            && let Some(hour) = self.cache_write_hour
        {
            self.cache_write = hour;
        }
        self
    }

    fn at_prompt(mut self, tokens: usize) -> Self {
        let tiers = self.tiers.iter().filter(|tier| tokens >= tier.above);
        if let Some(tier) = tiers.max_by_key(|tier| tier.above).cloned() {
            self.input = tier.input;
            self.output = tier.output;
            self.cache_read = tier.cache_read.unwrap_or(self.cache_read);
            self.cache_write = tier.cache_write.unwrap_or(self.cache_write);
            self.cache_write_hour = tier.cache_write_hour.or(self.cache_write_hour);
        }
        self
    }
}

const LONG_CACHE: std::time::Duration = std::time::Duration::from_secs(3600);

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
    listed_rate(model_id).map(|rate| rate.kept_for(crate::cache::cache_ttl()))
}

fn listed_rate(model_id: &str) -> Option<ModelRate> {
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
    Some(cost_at(usage, &get_model_rate(model)?))
}

pub(crate) fn request_cost(
    usage: &gray_core::event::Usage,
    model: &str,
    life: std::time::Duration,
    one_request: bool,
) -> Option<f64> {
    let mut rate = listed_rate(model)?;
    if one_request {
        rate = rate.at_prompt(usage.input_tokens);
    }
    Some(cost_at(usage, &rate.kept_for(life)))
}

fn cost_at(usage: &gray_core::event::Usage, r: &ModelRate) -> f64 {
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
    input_cost + usage.output_tokens as f64 * output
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
