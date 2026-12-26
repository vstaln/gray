use std::collections::{BTreeMap, HashSet, VecDeque};
use std::error::Error as _;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use eventsource_stream::Eventsource;
use futures::stream::{self, BoxStream, Stream, StreamExt};
use gray_core::agent::{Provider, ProviderError, ProviderTelemetry, current_isolated_stream};
use gray_core::credential::{CredentialLease, CredentialSource};
use gray_core::event::{StopReason, StreamEvent, Usage};
use gray_core::message::{
    ChatRequest, ContentBlock, IMAGE_OMITTED, IMAGE_TOO_LARGE, Role, TOOL_IMAGE_OMITTED,
    resolve_media,
};
use reqwest::Url;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use crate::openai_profile::{
    OpenAiAuthorization, OpenAiHeaderSource, OpenAiProviderProfile, OpenAiRequestPolicy,
};

pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";

const MAX_ATTEMPTS: usize = 5;

const MAX_SEND_ATTEMPTS: usize = 3;

pub(crate) const INITIAL_BACKOFF: Duration = Duration::from_secs(1);

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const MAX_BACKOFF: Duration = Duration::from_secs(30);

const DEFAULT_STREAM_STALL: Duration = Duration::from_secs(120);

const RETRY_STREAM_STALL: Duration = Duration::from_secs(75);

const STREAM_STALL_READ_MARGIN: Duration = Duration::from_secs(30);

const STREAM_STALL_MEMORY_SECS: i64 = 15 * 60;

static LAST_STREAM_STALL_SECS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[derive(Clone)]
pub struct OpenAiProvider {
    base_url: Url,
    api_key: String,
    model: String,
    http: reqwest::Client,
    reasoning_effort: Option<String>,

    temperature: Option<f32>,
    top_p: Option<f32>,

    session_id: Option<String>,

    profile: Option<OpenAiProviderProfile>,

    credential_source: Option<Arc<dyn CredentialSource>>,
    telemetry: Arc<std::sync::Mutex<ProviderTelemetry>>,
}

impl std::fmt::Debug for OpenAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiProvider")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl OpenAiProvider {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        base_url: impl Into<String>,
        reasoning_effort: Option<String>,
        session_id: Option<String>,
    ) -> Result<Self, String> {
        let base_url_str = base_url.into();
        let base_url_str = if base_url_str.is_empty() {
            DEFAULT_BASE_URL.to_string()
        } else {
            base_url_str
        };
        let base_url = Url::parse(&base_url_str)
            .map_err(|e| format!("invalid base_url '{base_url_str}': {e}"))?;

        let http = Self::http_client(true);
        let model = model.into();

        Ok(Self {
            base_url,
            api_key: api_key.into(),
            model,
            http,
            telemetry: Arc::new(std::sync::Mutex::new(ProviderTelemetry {
                requested_effort: reasoning_effort.clone(),
                ..ProviderTelemetry::default()
            })),
            reasoning_effort,
            temperature: None,
            top_p: None,
            session_id,
            profile: None,
            credential_source: None,
        })
    }

    fn http_client(follow_redirects: bool) -> reqwest::Client {
        let read_timeout = DEFAULT_STREAM_STALL + STREAM_STALL_READ_MARGIN;
        reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(read_timeout)
            .redirect(if follow_redirects {
                Policy::default()
            } else {
                Policy::none()
            })
            .build()
            .expect("reqwest client with timeouts")
    }

    pub fn new_with_profile(
        model: impl Into<String>,
        reasoning_effort: Option<String>,
        session_id: Option<String>,
        profile: OpenAiProviderProfile,
        credential_source: Arc<dyn CredentialSource>,
    ) -> Result<Self, String> {
        let base_url = profile.base_url.clone();
        let http = Self::http_client(profile.follow_redirects);
        let model = model.into();
        Ok(Self {
            base_url,
            api_key: String::new(),
            model,
            http,
            telemetry: Arc::new(std::sync::Mutex::new(ProviderTelemetry {
                requested_effort: reasoning_effort.clone(),
                ..ProviderTelemetry::default()
            })),
            reasoning_effort,
            temperature: None,
            top_p: None,
            session_id,
            profile: Some(profile),
            credential_source: Some(credential_source),
        })
    }

    pub fn with_sampling(mut self, temperature: Option<f32>, top_p: Option<f32>) -> Self {
        self.temperature = temperature;
        self.top_p = top_p;
        self
    }

    pub fn with_credential_source(mut self, source: Arc<dyn CredentialSource>) -> Self {
        if self.profile.is_none() {
            self.credential_source = Some(source);
        }
        self
    }

    fn pooled(&self) -> Option<Arc<dyn CredentialSource>> {
        match (&self.profile, &self.credential_source) {
            (None, Some(source)) => Some(source.clone()),
            _ => None,
        }
    }

    pub(crate) fn chat_stream_with_key(
        &self,
        req: ChatRequest,
        caps: ModelCaps,
        session_id: Option<String>,
        cache_off: bool,
        api_key: &str,
    ) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        let mut keyed = self.clone();
        keyed.api_key = api_key.to_string();
        keyed.credential_source = None;
        keyed.chat_stream(req, caps, session_id, cache_off, true)
    }

    fn pool_stream(
        &self,
        req: ChatRequest,
        source: Arc<dyn CredentialSource>,
        session_id: Option<String>,
        cache_off: bool,
    ) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        let caps = ModelCaps::for_host(&self.base_url);
        let mut provider = self.clone();
        provider.credential_source = None;
        stream::unfold(
            PoolDrive {
                provider,
                request: req,
                caps,
                session_id,
                cache_off,
                source,
                inner: None,
                lease: None,
                tried: Vec::new(),
                failed: None,
                emitted: false,
                done: false,
            },
            pool_step,
        )
        .boxed()
    }
}

#[async_trait]
impl Provider for OpenAiProvider {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn warm_output_cap(&self, _req: &ChatRequest) -> u32 {
        1
    }

    fn telemetry(&self) -> ProviderTelemetry {
        self.telemetry.lock().map(|t| t.clone()).unwrap_or_default()
    }

    fn stream(&self, req: ChatRequest) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        let isolated = current_isolated_stream().is_some();
        let iso = current_isolated_stream().unwrap_or_default();
        let session_id = iso.session_id.or_else(|| self.session_id.clone());
        let cache_off = iso.cache_off;
        if let (Some(profile), Some(credential_source)) =
            (self.profile.clone(), self.credential_source.clone())
        {
            return self.dynamic_stream(
                req,
                profile,
                credential_source,
                session_id,
                cache_off,
                isolated,
            );
        }
        if let Some(source) = self.pooled() {
            return self.pool_stream(req, source, session_id, cache_off);
        }
        let caps = ModelCaps::for_host(&self.base_url);
        let wire_key = (self.base_url.to_string(), self.model.clone());
        if caps.prefer_responses
            && !chat_only(&self.base_url, &self.model)
            && !chat_wire_models().contains(&wire_key)
        {
            let fallback = self.clone();
            let url = match responses_url(&self.base_url) {
                Ok(u) => u,
                Err(e) => return stream::once(async move { Err(e) }).boxed(),
            };
            let mut body = map_chat_to_responses(
                req.clone(),
                &self.model,
                session_id.as_deref(),
                self.reasoning_effort.as_deref(),
            );
            body.temperature = self.temperature;
            body.top_p = self.top_p;
            if cache_off {
                body.prompt_cache_key = None;
            }
            if let Ok(mut t) = self.telemetry.lock() {
                if responses_has_reasoning(&body) {
                    t.reasoning_sent_requests = t.reasoning_sent_requests.saturating_add(1);
                }
                let replayed = body
                    .input
                    .iter()
                    .filter(|i| i.get("type").and_then(Value::as_str) == Some("reasoning"))
                    .count() as u32;
                t.reasoning_replayed_messages =
                    t.reasoning_replayed_messages.saturating_add(replayed);
            }
            log::debug!(target: "gray_provider", "using Responses API for model {}", self.model);
            let init_state = StreamState::ResponsesInit {
                client: self.http.clone(),
                url,
                api_key: self.api_key.clone(),
                body,
                attempt: 1,
                retry_after: None,
                stream_attempt: 1,
                tools_by_call_id: BTreeMap::new(),
            };
            let telemetry = self.telemetry.clone();
            let responses = stream::unfold(init_state, move |state| {
                stream_unfold_step(state, false, telemetry.clone())
            })
            .boxed();
            return stream::once(async move {
                let (first, rest) = responses.into_future().await;
                match first {
                    Some(Err(e)) if names_chat_wire(&e) => {
                        log::info!(
                            target: "gray_provider",
                            "{} serves {} on chat/completions only; switching wire",
                            wire_key.0,
                            wire_key.1
                        );
                        chat_wire_models().insert(wire_key);
                        fallback.chat_stream(req, caps, session_id, cache_off, false)
                    }
                    Some(item) => stream::once(async move { item }).chain(rest).boxed(),
                    None => stream::empty().boxed(),
                }
            })
            .flatten()
            .boxed();
        }
        self.chat_stream(req, caps, session_id, cache_off, false)
    }
}

fn chat_wire_models() -> std::sync::MutexGuard<'static, HashSet<(String, String)>> {
    static MODELS: std::sync::LazyLock<std::sync::Mutex<HashSet<(String, String)>>> =
        std::sync::LazyLock::new(Default::default);
    MODELS.lock().unwrap_or_else(|e| e.into_inner())
}

fn names_chat_wire(err: &ProviderError) -> bool {
    matches!(err.class(), ProviderError::BadRequest(msg) if msg.contains("/chat/completions") || msg.contains("not available on the openai_responses endpoint"))
}

impl OpenAiProvider {
    fn chat_stream(
        &self,
        req: ChatRequest,
        caps: ModelCaps,
        session_id: Option<String>,
        cache_off: bool,
        pooled: bool,
    ) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        let url = match chat_completions_url(&self.base_url) {
            Ok(u) => u,
            Err(e) => return stream::once(async move { Err(e) }).boxed(),
        };

        let mut body = match map_chat_request(req, &self.model, self.reasoning_effort.as_deref()) {
            Ok(b) => b,
            Err(e) => return stream::once(async move { Err(e) }).boxed(),
        };

        body.prompt_cache_key = if cache_off {
            None
        } else {
            session_id.clone().filter(|s| !s.is_empty())
        };
        if !cache_off && takes_cache_markers(&self.base_url, &self.model) {
            mark_cache_breakpoints(&mut body.messages);
        }
        drop_refused_fields(&url, &mut body);
        body.temperature = self.temperature;
        body.top_p = self.top_p;
        if caps.cap_field == CapField::MaxCompletionTokens {
            body.max_completion_tokens = body.max_tokens.take();
        }
        if let Ok(mut t) = self.telemetry.lock() {
            if chat_has_reasoning_params(&body) {
                t.reasoning_sent_requests = t.reasoning_sent_requests.saturating_add(1);
            }
            let replayed = body
                .messages
                .iter()
                .filter(|m| m.reasoning_content.is_some())
                .count() as u32;
            t.reasoning_replayed_messages = t.reasoning_replayed_messages.saturating_add(replayed);
        }
        let init_state = StreamState::Init {
            client: self.http.clone(),
            url,
            api_key: self.api_key.clone(),
            body,
            session_id: session_id.clone(),
            attempt: 1,
            retry_after: None,
        };

        let telemetry = self.telemetry.clone();
        stream::unfold(init_state, move |state| {
            stream_unfold_step(state, pooled, telemetry.clone())
        })
        .boxed()
    }
}

mod wire;
pub(crate) use wire::*;
mod request;
pub(crate) use request::*;
mod errors;
pub use errors::*;
mod transport;
pub(crate) use transport::response_events;
use transport::*;
mod pool;
pub(crate) use pool::credential_failure;
use pool::*;
mod dynamic;
pub(crate) use dynamic::*;
mod streaming;
use streaming::*;
