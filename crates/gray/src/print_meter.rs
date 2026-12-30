use futures::StreamExt;
use gray_core::{
    ChatRequest, Provider, ProviderError, ProviderStream, ProviderTelemetry, StreamEvent, Usage,
};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, Default)]
pub struct PrintLimits {
    pub max_requests: Option<u32>,
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct ExplicitRates {
    input: f64,
    output: f64,
}

#[derive(Debug, Clone)]
enum Pricing {
    None,
    Explicit(ExplicitRates),
    Catalog(String),
}

impl Pricing {
    fn cost_micros(&self, usage: &Usage) -> Option<u64> {
        let mut norm = *usage;
        norm.normalize();
        match self {
            Self::None => None,
            Self::Explicit(r) => {
                let read = norm.cache_read_input_tokens as f64;
                let write = norm.cache_write_input_tokens as f64;
                let mut fresh = norm.non_cached_input_tokens as f64;
                if fresh == 0.0 {
                    fresh = (norm.input_tokens as f64 - read - write).max(0.0);
                }
                let cost = ((fresh + read + write) * r.input + norm.output_tokens as f64 * r.output)
                    .ceil() as u64;
                Some(cost)
            }
            Self::Catalog(model) => {
                crate::setup::turn_cost(&norm, model).map(|usd| (usd * 1_000_000.0).ceil() as u64)
            }
        }
    }
}

pub(crate) fn explicit_cost_usd(usage: &Usage, input: f64, output: f64) -> f64 {
    Pricing::Explicit(ExplicitRates { input, output })
        .cost_micros(usage)
        .map_or(0.0, |micros| micros as f64 / 1_000_000.0)
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Snapshot {
    pub requests: u32,
    pub usage: Usage,
    pub cost_micros: Option<u64>,
    pub usage_complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderTelemetry>,
}

#[derive(Clone)]
pub struct Meter {
    state: Arc<Mutex<Snapshot>>,
    limit: Option<u32>,
    pricing: Pricing,
    budget: Option<u64>,
    max_wall_secs: Option<u64>,
}

impl Meter {
    pub fn new(
        limits: PrintLimits,
        model: Option<&str>,
        budget: Option<u64>,
        max_wall_secs: Option<u64>,
    ) -> anyhow::Result<Self> {
        let limit = limits.max_requests.filter(|&l| l > 0);
        let pricing = match (limits.input_price, limits.output_price) {
            (Some(i), Some(o)) if i.is_finite() && o.is_finite() && i >= 0.0 && o >= 0.0 => {
                Pricing::Explicit(ExplicitRates {
                    input: i,
                    output: o,
                })
            }
            (None, None) => {
                crate::setup::context::warm_rates_from_disk_cache();
                let catalog_model = model
                    .filter(|m| !m.is_empty())
                    .filter(|m| crate::setup::get_model_rate(m).is_some())
                    .map(str::to_string);
                match catalog_model {
                    Some(m) => Pricing::Catalog(m),
                    None if budget.is_some() => {
                        anyhow::bail!(
                            "--max-cost-usd requires known model pricing or explicit --input-price and --output-price"
                        )
                    }
                    None => Pricing::None,
                }
            }
            _ => {
                anyhow::bail!("budgeted execution requires finite nonnegative input/output prices")
            }
        };
        let track_cost = !matches!(pricing, Pricing::None);
        Ok(Self {
            state: Arc::new(Mutex::new(Snapshot {
                usage_complete: true,
                cost_micros: track_cost.then_some(0),
                ..Snapshot::default()
            })),
            limit,
            pricing,
            budget,
            max_wall_secs,
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }

    pub(crate) fn carry_spend(&self, before: &Meter) {
        let spent = before.snapshot().cost_micros;
        let mut state = self.state.lock().unwrap();
        state.cost_micros = state.cost_micros.map(|cost| cost + spent.unwrap_or(0));
    }

    fn spent(&self, state: &Snapshot) -> Option<String> {
        if let Some(max) = self.max_wall_secs
            && crate::turn_caps::process_start().elapsed().as_secs() >= max
        {
            return Some(format!(
                "max wall time {max}s reached — stopping (raise with --max-wall-secs SECS)"
            ));
        }
        if let Some(limit) = self.limit
            && state.requests >= limit
        {
            return Some(format!(
                "max requests {limit} reached — stopping (raise with --max-requests N)"
            ));
        }
        if let Some(cap) = self.budget
            && state.cost_micros.unwrap_or(u64::MAX) >= cap
        {
            return Some(format!(
                "max spend {} reached — stopping (raise with --max-cost-usd USD)",
                crate::setup::format_cost(cap as f64 / 1_000_000.0)
            ));
        }
        None
    }

    fn count(&self, state: &mut Snapshot, usage: &Usage) {
        state.usage.accumulate(usage);
        if let Some(cost) = self.pricing.cost_micros(usage) {
            state.cost_micros = Some(state.cost_micros.unwrap_or(0).saturating_add(cost));
        }
    }

    pub fn wrap(&self, inner: Box<dyn Provider>) -> Box<dyn Provider> {
        let initial = inner.telemetry();
        if let Ok(mut state) = self.state.lock() {
            state.provider = Some(initial);
        }
        Box::new(Metered {
            inner: Arc::from(inner),
            meter: self.clone(),
        })
    }
}

struct Metered {
    inner: Arc<dyn Provider>,
    meter: Meter,
}

impl Provider for Metered {
    fn model_id(&self) -> &str {
        self.inner.model_id()
    }

    fn warm_output_cap(&self, req: &ChatRequest) -> u32 {
        self.inner.warm_output_cap(req)
    }

    fn telemetry(&self) -> ProviderTelemetry {
        self.inner.telemetry()
    }

    fn stream(&self, request: ChatRequest) -> ProviderStream {
        let mut state = self.meter.state.lock().unwrap();
        state.provider = Some(self.inner.telemetry());
        if let Some(reason) = self.meter.spent(&state) {
            return futures::stream::once(
                async move { Err(ProviderError::BudgetExhausted(reason)) },
            )
            .boxed();
        }
        if self.meter.budget.is_some() && !state.usage_complete {
            return futures::stream::once(async {
                Err(ProviderError::BudgetExhausted(
                    "max spend cannot be enforced because previous request omitted token usage"
                        .into(),
                ))
            })
            .boxed();
        }
        let previous_complete = state.usage_complete;
        state.requests += 1;
        state.usage_complete = false;
        drop(state);
        let meter = self.meter.clone();
        let inner = self.inner.clone();
        self.inner
            .stream(request)
            .flat_map(move |event| {
                let mut stop = None;
                if let Ok(StreamEvent::MessageComplete {
                    usage: Some(usage), ..
                }) = &event
                {
                    let mut norm = *usage;
                    norm.normalize();
                    let mut state = meter.state.lock().unwrap();
                    meter.count(&mut state, &norm);
                    state.usage_complete =
                        previous_complete && (norm.input_tokens > 0 || norm.output_tokens > 0);
                    state.provider = Some(inner.telemetry());
                } else if let Ok(StreamEvent::ToolRan {
                    usage: Some(usage), ..
                }) = &event
                {
                    let mut norm = *usage;
                    norm.normalize();
                    let mut state = meter.state.lock().unwrap();
                    meter.count(&mut state, &norm);
                    stop = meter.spent(&state);
                    if stop.is_none() {
                        state.requests += 1;
                    }
                } else if matches!(&event, Ok(StreamEvent::MessageComplete { .. }) | Err(_)) {
                    let mut state = meter.state.lock().unwrap();
                    state.provider = Some(inner.telemetry());
                }
                let stop = stop.map(|reason| Err(ProviderError::BudgetExhausted(reason)));
                futures::stream::iter(std::iter::once(event).chain(stop))
            })
            .boxed()
    }
}
