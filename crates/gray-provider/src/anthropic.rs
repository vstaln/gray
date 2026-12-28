use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::stream::{self, BoxStream, StreamExt};
use gray_core::agent::{Provider, ProviderError, current_isolated_stream};
use gray_core::credential::{API_KEY_SECRET, CredentialError, CredentialLease, CredentialSource};
use gray_core::event::{StopReason, StreamEvent, Usage};
use gray_core::message::{
    ChatRequest, ContentBlock, IMAGE_OMITTED, IMAGE_TOO_LARGE, Role, resolve_media,
};
use reqwest::Url;
use serde_json::{Value, json};

use crate::openai::{
    CONNECT_TIMEOUT, INITIAL_BACKOFF, backoff_delay, classify_http_error, credential_failure,
    filter_valid_tools, parse_retry_after, wire_tool_output,
};

pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const API_VERSION: &str = "2023-06-01";
const MAX_ATTEMPTS: usize = 4;

pub const THINKING_ITEM_ID: &str = "anthropic";

pub fn is_anthropic_base_url(base_url: &str) -> bool {
    Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h == "api.anthropic.com"))
        .unwrap_or(false)
}

#[derive(Clone)]
pub struct AnthropicProvider {
    base_url: Url,
    api_key: String,
    model: String,
    http: reqwest::Client,
    reasoning_effort: Option<String>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    credential_source: Option<Arc<dyn CredentialSource>>,
    drop_stale_thinking: Arc<AtomicBool>,
}

impl std::fmt::Debug for AnthropicProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicProvider")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl AnthropicProvider {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        base_url: impl Into<String>,
        reasoning_effort: Option<String>,
    ) -> Result<Self, String> {
        let raw = base_url.into();
        let raw = if raw.is_empty() {
            DEFAULT_BASE_URL.to_string()
        } else {
            raw
        };
        let base_url = Url::parse(&raw).map_err(|e| format!("invalid base_url '{raw}': {e}"))?;
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(Duration::from_secs(300))
            .build()
            .expect("reqwest client with timeouts");
        Ok(Self {
            base_url,
            api_key: api_key.into(),
            model: model.into(),
            http,
            reasoning_effort,
            temperature: None,
            top_p: None,
            credential_source: None,
            drop_stale_thinking: Arc::default(),
        })
    }

    pub fn with_sampling(mut self, temperature: Option<f32>, top_p: Option<f32>) -> Self {
        self.temperature = temperature;
        self.top_p = top_p;
        self
    }

    pub fn with_credential_source(mut self, source: Arc<dyn CredentialSource>) -> Self {
        self.credential_source = Some(source);
        self
    }

    fn messages_url(&self) -> Result<Url, ProviderError> {
        let base = self.base_url.as_str().trim_end_matches('/');
        Url::parse(&format!("{base}/messages"))
            .map_err(|e| ProviderError::BadRequest(format!("invalid messages url: {e}")))
    }
}

const DEFAULT_MAX_TOKENS: u32 = 32_000;
const ADAPTIVE_MAX_TOKENS: u32 = 64_000;

fn default_max_tokens(model: &str) -> u32 {
    if adaptive_thinking(model) {
        ADAPTIVE_MAX_TOKENS
    } else {
        DEFAULT_MAX_TOKENS
    }
}

fn thinking_budget(effort: Option<&str>) -> Option<u32> {
    match effort? {
        "off" => None,
        "low" => Some(1024),
        "medium" => Some(4096),
        "max" => Some(32768),
        _ => Some(16384),
    }
}

fn derived_budget(effort: Option<&str>, max_tokens: u32) -> Option<u32> {
    thinking_budget(effort)
        .map(|b| b.min(max_tokens.saturating_sub(1024)))
        .filter(|b| *b >= 1024)
}

fn adaptive_thinking(model: &str) -> bool {
    let id = model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .to_ascii_lowercase();
    let id = id.strip_prefix("claude-").unwrap_or(&id);
    let Some(rest) = ["opus-", "sonnet-", "haiku-", "fable-"]
        .iter()
        .find_map(|p| id.strip_prefix(p))
    else {
        return false;
    };
    let mut nums = rest.split(['-', '.', '[']).map(|s| s.parse::<u32>().ok());
    match (nums.next().flatten(), nums.next().flatten()) {
        (Some(major), _) if major >= 5 => true,
        (Some(4), Some(minor)) => (6..100).contains(&minor),
        _ => false,
    }
}

fn adaptive_effort(effort: Option<&str>) -> Option<&'static str> {
    match effort? {
        "off" => None,
        "minimal" | "low" => Some("low"),
        "medium" => Some("medium"),
        "max" => Some("max"),
        _ => Some("high"),
    }
}

fn ephemeral() -> Value {
    json!({"type": "ephemeral"})
}

fn push_image_block(blocks: &mut Vec<Value>, media_type: String, data: String) {
    let fitted = match crate::image_fit::fit_image(&media_type, &data) {
        crate::image_fit::ImageFit::Refit(mt, d) => Some((mt, d)),
        crate::image_fit::ImageFit::Fits => Some((media_type, data)),
        crate::image_fit::ImageFit::TooLarge => None,
    };
    match fitted {
        Some((media_type, data)) => blocks.push(json!({
            "type": "image",
            "source": {"type": "base64", "media_type": media_type, "data": data},
        })),
        None => blocks.push(json!({"type": "text", "text": IMAGE_TOO_LARGE})),
    }
}

pub(crate) fn map_request(
    req: ChatRequest,
    model: &str,
    reasoning_effort: Option<&str>,
    temperature: Option<f32>,
    top_p: Option<f32>,
) -> Result<Value, ProviderError> {
    let cache_off = current_isolated_stream().is_some_and(|i| i.cache_off);
    let max_tokens = req.max_tokens.unwrap_or_else(|| default_max_tokens(model));

    let budget = derived_budget(reasoning_effort, max_tokens);

    let mut messages: Vec<(Role, Vec<Value>)> = Vec::new();
    for msg in req.messages {
        let mut blocks = Vec::new();

        let content = resolve_media(
            msg.content,
            |mt| mt == "application/pdf" || mt.starts_with("image/"),
            IMAGE_OMITTED,
        );
        for block in content {
            match block {
                ContentBlock::Text { text } => {
                    if !text.is_empty() {
                        blocks.push(json!({"type": "text", "text": text}));
                    }
                }
                block @ ContentBlock::StructuredInput { .. } => {
                    if let Some(text) = block.provider_text() {
                        blocks.push(json!({"type": "text", "text": text}));
                    }
                }
                ContentBlock::Image { media_type, data } => {
                    push_image_block(&mut blocks, media_type, data);
                }
                ContentBlock::Media {
                    media_type, data, ..
                } if media_type.starts_with("image/") => {
                    push_image_block(&mut blocks, media_type, data);
                }
                ContentBlock::Media {
                    media_type, data, ..
                } => blocks.push(json!({
                    "type": "document",
                    "source": {"type": "base64", "media_type": media_type, "data": data},
                })),
                ContentBlock::ToolUse { id, name, args, .. } => {
                    let input = if args.is_object() { args } else { json!({}) };
                    blocks
                        .push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
                }
                ContentBlock::ToolResult {
                    id,
                    content,
                    is_error,
                    ..
                } => {
                    let text = wire_tool_output(content, is_error);
                    let text = if text.is_empty() {
                        "(no output)".to_string()
                    } else {
                        text
                    };
                    let mut block = json!({
                        "type": "tool_result",
                        "tool_use_id": id,
                        "is_error": is_error,
                    });
                    block["content"] = Value::String(text);
                    blocks.push(block);
                }

                ContentBlock::Thinking {
                    item_id,
                    encrypted_content,
                    model: from,
                    ..
                } => {
                    if item_id.as_deref() == Some(THINKING_ITEM_ID)
                        && from.as_deref() == Some(model)
                        && let Some(Ok(Value::Array(saved))) = encrypted_content
                            .as_deref()
                            .map(serde_json::from_str::<Value>)
                    {
                        blocks.extend(saved);
                    }
                }
            }
        }

        let role = match msg.role {
            Role::Assistant => Role::Assistant,
            Role::User | Role::System => Role::User,
        };
        if !blocks.is_empty() {
            if let Some((prev_role, prev_blocks)) = messages.last_mut()
                && *prev_role == role
            {
                prev_blocks.extend(blocks);
            } else {
                messages.push((role, blocks));
            }
        }
    }
    pair_tool_results(&mut messages);
    if messages.first().is_some_and(|(r, _)| *r == Role::Assistant) {
        messages.insert(
            0,
            (
                Role::User,
                vec![json!({"type": "text", "text": "(continue)"})],
            ),
        );
    }

    if !cache_off
        && let Some((_, blocks)) = messages.last_mut()
        && let Some(block) = blocks.iter_mut().rev().find(|b| {
            !matches!(
                b.get("type").and_then(Value::as_str),
                Some("thinking" | "redacted_thinking")
            )
        })
    {
        block["cache_control"] = ephemeral();
    }

    let mut tools: Vec<Value> = filter_valid_tools(req.tools)
        .into_iter()
        .map(
            |t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}),
        )
        .collect();
    if !cache_off && let Some(last) = tools.last_mut() {
        last["cache_control"] = ephemeral();
    }

    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "stream": true,
    });
    body["messages"] = Value::Array(
        messages
            .into_iter()
            .map(|(role, content)| {
                let mut item =
                    json!({"role": if role == Role::Assistant { "assistant" } else { "user" }});
                item["content"] = Value::Array(content);
                item
            })
            .collect(),
    );
    if let Some(system) = req.system.filter(|s| !s.is_empty()) {
        body["system"] = if cache_off {
            json!([{"type": "text", "text": system}])
        } else {
            json!([{"type": "text", "text": system, "cache_control": ephemeral()}])
        };
    }
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    if adaptive_thinking(model)
        && let Some(effort) = adaptive_effort(reasoning_effort)
    {
        body["thinking"] = json!({"type": "adaptive", "display": "summarized"});
        body["output_config"] = json!({"effort": effort});
    } else {
        match budget {
            Some(b) => body["thinking"] = json!({"type": "enabled", "budget_tokens": b}),

            None => {
                if let Some(t) = temperature {
                    body["temperature"] = json!(t.min(1.0));
                }
                if let Some(p) = top_p {
                    body["top_p"] = json!(p);
                }
            }
        }
    }
    Ok(body)
}

fn pair_tool_results(messages: &mut Vec<(Role, Vec<Value>)>) {
    let ids = |blocks: &[Value], kind: &str, key: &str| -> Vec<String> {
        blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some(kind))
            .filter_map(|b| b.get(key).and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    let mut i = 0;
    while i < messages.len() {
        if messages[i].0 == Role::User {
            let open: HashSet<String> = match i.checked_sub(1).map(|p| &messages[p]) {
                Some((Role::Assistant, prev)) => ids(prev, "tool_use", "id").into_iter().collect(),
                _ => HashSet::new(),
            };
            let blocks = std::mem::take(&mut messages[i].1);
            let (mut results, rest): (Vec<Value>, Vec<Value>) = blocks
                .into_iter()
                .partition(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"));
            let mut text = Vec::new();
            results.retain(|r| {
                let known = r
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| open.contains(id));
                if !known {
                    let body = r.get("content").and_then(Value::as_str).unwrap_or("");
                    text.push(json!({"type": "text", "text": format!("[tool result] {body}")}));
                }
                known
            });
            results.extend(text);
            results.extend(rest);
            messages[i].1 = results;
        }
        if messages[i].0 == Role::Assistant {
            let calls = ids(&messages[i].1, "tool_use", "id");
            if !calls.is_empty() {
                let next_is_user = messages.get(i + 1).is_some_and(|(r, _)| *r == Role::User);
                if !next_is_user {
                    messages.insert(i + 1, (Role::User, Vec::new()));
                }
                let answered: HashSet<String> =
                    ids(&messages[i + 1].1, "tool_result", "tool_use_id")
                        .into_iter()
                        .collect();
                let stubs: Vec<Value> = calls
                    .iter()
                    .filter(|id| !answered.contains(*id))
                    .map(|id| {
                        log::warn!(target: "gray_provider", "synthesizing missing tool output for orphaned call {id}");
                        json!({"type": "tool_result", "tool_use_id": id, "content": "(no output: the call was interrupted)", "is_error": true})
                    })
                    .collect();
                messages[i + 1].1.splice(0..0, stubs);
            }
        }
        i += 1;
    }
}

fn map_usage(u: &Value, into: &mut Usage) {
    let get = |k: &str| u.get(k).and_then(Value::as_u64).map(|n| n as usize);
    if let Some(n) = get("input_tokens") {
        into.non_cached_input_tokens = n;
    }
    if let Some(n) = get("cache_read_input_tokens") {
        into.cache_reported = true;
        into.cache_read_input_tokens = n;
        into.cached_tokens = n;
    }
    if let Some(n) = get("cache_creation_input_tokens") {
        into.cache_reported = true;
        into.cache_write_input_tokens = n;
    }
    if let Some(n) = get("output_tokens") {
        into.output_tokens = n;
    }
    into.input_tokens =
        into.non_cached_input_tokens + into.cache_read_input_tokens + into.cache_write_input_tokens;
    into.total_tokens = into.input_tokens + into.output_tokens;
}

fn map_stop_reason(reason: &str) -> StopReason {
    match reason {
        "tool_use" => StopReason::ToolUse,
        "max_tokens" | "model_context_window_exceeded" => StopReason::MaxTokens,
        _ => StopReason::EndTurn,
    }
}

#[derive(Default)]
struct Block {
    kind: String,
    thinking: String,
    signature: String,
    data: String,
}

#[derive(Default)]
pub(crate) struct Decoder {
    usage: Usage,
    stop: Option<StopReason>,
    blocks: BTreeMap<usize, Block>,

    last_text: Option<usize>,
    pub(crate) finished: bool,
}

impl Decoder {
    pub(crate) fn feed(
        &mut self,
        data: &str,
        out: &mut VecDeque<Result<StreamEvent, ProviderError>>,
    ) {
        let trimmed = data.trim();
        if trimmed.is_empty() || trimmed == "[DONE]" {
            return;
        }
        let ev: Value = match serde_json::from_str(data) {
            Ok(ev) => ev,
            Err(e) => {
                self.finished = true;
                out.push_back(Err(ProviderError::Stream(format!(
                    "failed to parse Anthropic SSE event: {e}: {data}"
                ))));
                return;
            }
        };
        let index = ev.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        match ev.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                if let Some(u) = ev.pointer("/message/usage") {
                    map_usage(u, &mut self.usage);
                }
            }
            "content_block_start" => {
                let cb = ev.get("content_block").cloned().unwrap_or(Value::Null);
                let kind = cb
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if kind == "tool_use" {
                    out.push_back(Ok(StreamEvent::ToolCallDelta {
                        index,
                        id: cb.get("id").and_then(Value::as_str).map(str::to_string),
                        name: cb.get("name").and_then(Value::as_str).map(str::to_string),
                        arguments_delta: String::new(),
                        thought_signature: None,
                    }));
                }
                let data = cb
                    .get("data")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.blocks.insert(
                    index,
                    Block {
                        kind,
                        data,
                        ..Block::default()
                    },
                );
            }
            "content_block_delta" => {
                let delta = ev.get("delta").cloned().unwrap_or(Value::Null);
                let text = |k: &str| {
                    delta
                        .get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => {
                        let mut t = text("text");
                        if !t.is_empty() {
                            if self.last_text.is_some_and(|prev| prev != index) {
                                t.insert_str(0, "\n\n");
                            }
                            self.last_text = Some(index);
                        }
                        out.push_back(Ok(StreamEvent::TextDelta { delta: t }));
                    }
                    "thinking_delta" => {
                        let t = text("thinking");
                        if let Some(b) = self.blocks.get_mut(&index) {
                            b.thinking.push_str(&t);
                        }
                        out.push_back(Ok(StreamEvent::ThinkingDelta { delta: t }));
                    }
                    "signature_delta" => {
                        if let Some(b) = self.blocks.get_mut(&index) {
                            b.signature.push_str(&text("signature"));
                        }
                    }
                    "input_json_delta" => out.push_back(Ok(StreamEvent::ToolCallDelta {
                        index,
                        id: None,
                        name: None,
                        arguments_delta: text("partial_json"),
                        thought_signature: None,
                    })),
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(r) = ev.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop = Some(map_stop_reason(r));
                }
                if let Some(u) = ev.get("usage") {
                    map_usage(u, &mut self.usage);
                }
            }
            "message_stop" => {
                let saved: Vec<Value> = self
                    .blocks
                    .values()
                    .filter_map(|b| match b.kind.as_str() {
                        "thinking" if !b.signature.is_empty() => Some(json!({
                            "type": "thinking", "thinking": b.thinking, "signature": b.signature,
                        })),
                        "redacted_thinking" => {
                            Some(json!({"type": "redacted_thinking", "data": b.data}))
                        }
                        _ => None,
                    })
                    .collect();
                if !saved.is_empty() {
                    out.push_back(Ok(StreamEvent::ReasoningItem {
                        item_id: THINKING_ITEM_ID.to_string(),
                        encrypted_content: Value::Array(saved).to_string(),
                    }));
                }
                out.push_back(Ok(StreamEvent::MessageComplete {
                    stop_reason: self.stop.or(Some(StopReason::EndTurn)),
                    usage: Some(self.usage),
                }));
                self.finished = true;
            }
            "error" => {
                let kind = ev
                    .pointer("/error/type")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let msg = ev
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("stream error")
                    .to_string();
                out.push_back(Err(match kind {
                    "overloaded_error" | "api_error" => ProviderError::ServerError(msg),
                    "rate_limit_error" => ProviderError::RateLimited(msg),
                    _ => classify_http_error(reqwest::StatusCode::BAD_REQUEST, &msg, None, None),
                }));
                self.finished = true;
            }
            _ => {}
        }
    }
}

type Sse = BoxStream<
    'static,
    Result<eventsource_stream::Event, eventsource_stream::EventStreamError<reqwest::Error>>,
>;

struct State {
    http: reqwest::Client,
    url: Url,
    api_key: String,
    body: Value,
    sse: Option<Sse>,
    out: VecDeque<Result<StreamEvent, ProviderError>>,
    decoder: Decoder,
    done: bool,
    source: Option<Arc<dyn CredentialSource>>,
    lease: CredentialLease,
    tried: Vec<String>,
    drop_stale_thinking: Arc<AtomicBool>,
}

const THINKING_BETA: &str = "thinking-binding-controls-2026-08-01";
const STALE_THINKING: &str = "bound to a different conversation";

const IMAGE_REFUSED: &str = "(image omitted: the provider refused it)";

fn strip_anthropic_images(body: &mut Value) -> bool {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut stripped = false;
    for msg in messages {
        let Some(parts) = msg.get_mut("content").and_then(Value::as_array_mut) else {
            continue;
        };
        for part in parts.iter_mut() {
            if matches!(
                part.get("type").and_then(Value::as_str),
                Some("image" | "document")
            ) {
                *part = json!({"type": "text", "text": IMAGE_REFUSED});
                stripped = true;
            }
        }
    }
    stripped
}

async fn connect(
    http: &reqwest::Client,
    url: &Url,
    api_key: &str,
    body: &Value,
    pooled: bool,
    drop_stale_thinking: &AtomicBool,
) -> Result<Sse, ProviderError> {
    let mut body = body.clone();
    let mut attempt = 1;
    loop {
        let mut request = http
            .post(url.clone())
            .header("x-api-key", api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        let dropping = drop_stale_thinking.load(Ordering::Relaxed) && body["thinking"].is_object();
        if dropping {
            body["thinking"]["block_binding"] = json!({"prefix_mismatch_behavior": "drop_block"});
            request = request.header("anthropic-beta", THINKING_BETA);
        }
        let sent = request.json(&body).send().await;
        let (err, retry_after) = match sent {
            Ok(resp) if resp.status().is_success() => {
                return Ok(crate::openai::response_events(resp));
            }
            Ok(resp) => {
                let status = resp.status();
                let retry_after = parse_retry_after(resp.headers());
                let req_id = resp
                    .headers()
                    .get("request-id")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let text = resp.text().await.unwrap_or_default();

                let err = if status.as_u16() == 529 {
                    let snippet: String = text.chars().take(800).collect();
                    ProviderError::ServerError(format!("status 529 overloaded: {snippet}"))
                } else {
                    classify_http_error(status, &text, None, req_id.as_deref())
                };
                (err, retry_after)
            }
            Err(e) if e.is_timeout() => (
                ProviderError::Timeout(crate::openai::friendly_send_error(&e)),
                None,
            ),
            Err(e) => (
                ProviderError::Connection(crate::openai::friendly_send_error(&e)),
                None,
            ),
        };
        if !dropping && body["thinking"].is_object() && err.to_string().contains(STALE_THINKING) {
            log::warn!(target: "gray_provider", "anthropic history changed under saved thinking; dropping the stale blocks: {err}");
            drop_stale_thinking.store(true, Ordering::Relaxed);
            continue;
        }
        if matches!(err.class(), ProviderError::BadRequest(_)) && strip_anthropic_images(&mut body)
        {
            log::warn!(target: "gray_provider", "anthropic retrying without images after refusal: {err}");
            continue;
        }
        if !err.retryable()
            || attempt >= MAX_ATTEMPTS
            || (pooled
                && matches!(
                    err.class(),
                    ProviderError::RateLimited(_) | ProviderError::Auth(_)
                ))
        {
            return Err(err);
        }
        log::warn!(target: "gray_provider", "anthropic retrying ({attempt}/{MAX_ATTEMPTS}): {err}");
        tokio::time::sleep(backoff_delay(INITIAL_BACKOFF, attempt, retry_after)).await;
        attempt += 1;
    }
}

async fn rotate_key(st: &mut State, err: &ProviderError) -> Option<String> {
    let source = st.source.clone()?;
    let failure = credential_failure(err, err.detail().and_then(|d| d.retry_after()))?;
    source.report(&st.lease, failure).await;
    let previous = st.api_key.clone();
    st.tried.push(previous);
    let lease = source.acquire().await.ok()?;
    let next = lease.secrets.get(API_KEY_SECRET)?.to_string();
    if st.tried.contains(&next) {
        return None;
    }
    log::info!(target: "gray_provider", "anthropic key failed ({failure:?}); retrying on another pool key");
    st.lease = lease;
    Some(next)
}

async fn step(mut st: State) -> Option<(Result<StreamEvent, ProviderError>, State)> {
    loop {
        if let Some(ev) = st.out.pop_front() {
            return Some((ev, st));
        }
        if st.done {
            return None;
        }
        let Some(sse) = st.sse.as_mut() else {
            let pooled = st.source.is_some();
            match connect(
                &st.http,
                &st.url,
                &st.api_key,
                &st.body,
                pooled,
                &st.drop_stale_thinking,
            )
            .await
            {
                Ok(sse) => st.sse = Some(sse),
                Err(e) => match rotate_key(&mut st, &e).await {
                    Some(next) => st.api_key = next,
                    None => {
                        st.done = true;
                        st.out.push_back(Err(e));
                    }
                },
            }
            continue;
        };
        match sse.next().await {
            Some(Ok(event)) => {
                st.decoder.feed(&event.data, &mut st.out);
                st.done = st.decoder.finished;
            }
            Some(Err(e)) => {
                st.done = true;
                st.out.push_back(Err(ProviderError::Stream(e.to_string())));
            }
            None => {
                st.done = true;
                st.out.push_back(Err(ProviderError::Stream(
                    "stream ended before message_stop".into(),
                )));
            }
        }
    }
}

impl Provider for AnthropicProvider {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn warm_output_cap(&self, req: &ChatRequest) -> u32 {
        let max = req
            .max_tokens
            .unwrap_or_else(|| default_max_tokens(&self.model));
        derived_budget(self.reasoning_effort.as_deref(), max)
            .map(|b| b + 1024)
            .unwrap_or(1)
    }

    fn stream(&self, req: ChatRequest) -> BoxStream<'static, Result<StreamEvent, ProviderError>> {
        let prepared = self.messages_url().and_then(|url| {
            map_request(
                req,
                &self.model,
                self.reasoning_effort.as_deref(),
                self.temperature,
                self.top_p,
            )
            .map(|body| (url, body))
        });
        let (url, body) = match prepared {
            Ok(p) => p,
            Err(e) => return stream::once(async move { Err(e) }).boxed(),
        };
        let source = self.credential_source.clone();
        let fixed_key = self.api_key.clone();
        let http = self.http.clone();
        let drop_stale_thinking = self.drop_stale_thinking.clone();
        let started = stream::once(async move {
            let (api_key, lease) = match &source {
                Some(source) => {
                    let lease = source.acquire().await.map_err(|e| match e {
                        CredentialError::Unavailable(_) => {
                            ProviderError::Connection(format!("{e}"))
                        }
                        CredentialError::Cooling { message, resets_in } => ProviderError::Quota {
                            message,
                            resets_in: Some(resets_in),
                        },
                        _ => ProviderError::Auth(format!("provider credential unavailable: {e}")),
                    })?;
                    let key = lease
                        .secrets
                        .get(API_KEY_SECRET)
                        .map(str::to_string)
                        .ok_or_else(|| {
                            ProviderError::Auth("provider credential has no API key".into())
                        })?;
                    (key, lease)
                }
                None => (fixed_key, CredentialLease::default()),
            };
            Ok(State {
                http,
                url,
                api_key,
                body,
                sse: None,
                out: VecDeque::new(),
                decoder: Decoder::default(),
                done: false,
                source,
                lease,
                tried: Vec::new(),
                drop_stale_thinking,
            })
        });
        started
            .flat_map(|result| match result {
                Ok(state) => stream::unfold(state, step).boxed(),
                Err(error) => stream::once(async move { Err(error) }).boxed(),
            })
            .boxed()
    }
}
