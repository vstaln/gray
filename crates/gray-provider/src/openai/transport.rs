use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::*;

const SESSION_ID_HEADER: &str = "session_id";
const TURN_STATE_HEADER: &str = "x-codex-turn-state";
const MAX_TURN_STATES: usize = 64;

fn turn_states() -> &'static Mutex<HashMap<String, String>> {
    static STATES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn attach_sticky_routing_headers(headers: &mut HeaderMap, key: Option<&str>) {
    let Some(key) = key.filter(|s| !s.is_empty()) else {
        return;
    };
    if !headers.contains_key(SESSION_ID_HEADER)
        && let Ok(val) = HeaderValue::from_str(key)
    {
        headers.insert(HeaderName::from_static(SESSION_ID_HEADER), val);
    }
    if !headers.contains_key(TURN_STATE_HEADER)
        && let Ok(states) = turn_states().lock()
        && let Some(state) = states.get(key)
        && let Ok(val) = HeaderValue::from_str(state)
    {
        headers.insert(HeaderName::from_static(TURN_STATE_HEADER), val);
    }
}

pub(super) fn record_turn_state(key: Option<&str>, response_headers: &HeaderMap) {
    let Some(key) = key.filter(|s| !s.is_empty()) else {
        return;
    };
    let Some(val) = response_headers
        .get(TURN_STATE_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
    else {
        return;
    };
    if let Ok(mut states) = turn_states().lock() {
        if states.len() >= MAX_TURN_STATES && !states.contains_key(key) {
            states.clear();
        }
        states.insert(key.to_string(), val.to_string());
    }
}

pub(super) fn send_stage_retryable(err: &reqwest::Error) -> bool {
    err.is_connect() || (err.is_request() && !err.is_timeout())
}

pub(super) async fn send_with_retries(
    label: &str,
    mut send: impl FnMut() -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, reqwest::Error> {
    for send_attempt in 1..=MAX_SEND_ATTEMPTS {
        match send().send().await {
            Err(err) if send_attempt < MAX_SEND_ATTEMPTS && send_stage_retryable(&err) => {
                log::warn!(target: "gray_provider", "{label} failed before a response ({err}); retrying on a fresh connection {send_attempt}/{MAX_SEND_ATTEMPTS}");
            }
            result => return result,
        }
    }
    unreachable!("send loop always yields a result")
}

#[allow(clippy::result_large_err)]
pub(super) async fn send_json_once(
    client: &reqwest::Client,
    url: &Url,
    api_key: &str,
    body: &impl Serialize,
    attempt: usize,
    sticky_key: Option<&str>,
) -> Result<reqwest::Response, (ProviderError, Option<Duration>, u16)> {
    let mut sticky_headers = HeaderMap::new();
    attach_sticky_routing_headers(&mut sticky_headers, sticky_key);
    let res_result = send_with_retries("send", || {
        let request = client
            .post(url.clone())
            .headers(sticky_headers.clone())
            .header(CONTENT_TYPE, "application/json");
        let request = if api_key.is_empty() {
            request
        } else {
            request.header(AUTHORIZATION, format!("Bearer {api_key}"))
        };
        request.json(body)
    })
    .await;
    log::debug!(target: "gray_provider", "request sent to {url} (attempt {attempt})");
    match res_result {
        Ok(res) => {
            let status = res.status();
            if status.is_success() {
                record_turn_state(sticky_key, res.headers());
                let json = res
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with("application/json"));
                if !json {
                    return Ok(res);
                }
                let text = res.text().await.unwrap_or_default();
                let said = match serde_json::from_str::<serde_json::Value>(&text) {
                    Ok(body) if !body["error"].is_null() => super::dynamic::stream_failure(
                        &body,
                        error_body_message(&text).unwrap_or(text),
                    ),
                    _ => ProviderError::Stream("the reply was not a stream".into()),
                };
                return Err((said, None, 0));
            }
            let retry_after = parse_retry_after(res.headers());
            let cf_ray = res
                .headers()
                .get("cf-ray")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let req_id = res
                .headers()
                .get("x-request-id")
                .or_else(|| res.headers().get("request-id"))
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let text = res
                .text()
                .await
                .unwrap_or_else(|e| format!("(failed to read the error body: {e})"));
            Err((
                classify_http_error(status, &text, cf_ray.as_deref(), req_id.as_deref()),
                retry_after,
                status.as_u16(),
            ))
        }
        Err(e) => Err((map_send_error(e), None, 0)),
    }
}

pub(super) type BoxedEventStream =
    BoxStream<'static, Result<eventsource_stream::Event, SseReadError>>;

#[derive(Debug)]
pub(super) enum SseReadError {
    Upstream(eventsource_stream::EventStreamError<reqwest::Error>),
    Stalled(Duration),
}

impl std::fmt::Display for SseReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Upstream(e) => write!(f, "{e}"),
            Self::Stalled(cap) => {
                write!(f, "stream stalled: no output for {}s", cap.as_secs())
            }
        }
    }
}

pub(super) struct StallGuard {
    pub(super) inner: BoxedEventStream,
    pub(super) cap: Duration,
    pub(super) timer: Pin<Box<tokio::time::Sleep>>,
    pub(super) fired: bool,
}

impl Stream for StallGuard {
    type Item = Result<eventsource_stream::Event, SseReadError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.fired {
            return self.inner.as_mut().poll_next(cx);
        }
        match self.inner.as_mut().poll_next(cx) {
            Poll::Ready(item) => {
                if !matches!(&item, Some(Ok(ev)) if ev.event == "ping" || ev.data.trim().is_empty())
                {
                    let deadline = tokio::time::Instant::now() + self.cap;
                    self.timer.as_mut().reset(deadline);
                }
                Poll::Ready(item)
            }
            Poll::Pending => {
                if self.timer.as_mut().poll(cx).is_ready() {
                    self.fired = true;
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    LAST_STREAM_STALL_SECS.store(now, std::sync::atomic::Ordering::Relaxed);
                    return Poll::Ready(Some(Err(SseReadError::Stalled(self.cap))));
                }
                Poll::Pending
            }
        }
    }
}

pub(super) fn stream_stall_cap() -> Duration {
    let base = DEFAULT_STREAM_STALL;
    let last = LAST_STREAM_STALL_SECS.load(std::sync::atomic::Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if last > 0 && now.saturating_sub(last) < STREAM_STALL_MEMORY_SECS {
        base.min(RETRY_STREAM_STALL)
    } else {
        base
    }
}

pub(super) fn stall_guard(inner: BoxedEventStream, cap: Duration) -> BoxedEventStream {
    StallGuard {
        inner,
        cap,
        timer: Box::pin(tokio::time::sleep(cap)),
        fired: false,
    }
    .boxed()
}

const LAST_BYTES_WAIT: Duration = Duration::from_secs(2);

fn is_last_event(event: &eventsource_stream::Event) -> bool {
    let data = event.data.trim();
    data == "[DONE]"
        || matches!(event.event.as_str(), "response.completed" | "message_stop")
        || data.starts_with(r#"{"type":"response.completed""#)
}

type RawEventStream = BoxStream<
    'static,
    Result<eventsource_stream::Event, eventsource_stream::EventStreamError<reqwest::Error>>,
>;

struct FinishedBody {
    body: Option<RawEventStream>,
    last_event_seen: bool,
}

impl Stream for FinishedBody {
    type Item =
        Result<eventsource_stream::Event, eventsource_stream::EventStreamError<reqwest::Error>>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(body) = self.body.as_mut() else {
            return Poll::Ready(None);
        };
        let item = std::task::ready!(body.as_mut().poll_next(cx));
        match &item {
            Some(Ok(event)) => self.last_event_seen |= is_last_event(event),
            _ => self.body = None,
        }
        Poll::Ready(item)
    }
}

impl Drop for FinishedBody {
    fn drop(&mut self) {
        if self.last_event_seen
            && let Some(mut body) = self.body.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(tokio::time::timeout(LAST_BYTES_WAIT, async move {
                while let Some(Ok(_)) = body.next().await {}
            }));
        }
    }
}

pub(crate) fn response_events(response: reqwest::Response) -> RawEventStream {
    let mut at_start = true;
    let body = response.bytes_stream().map(move |chunk| {
        let mut chunk = chunk?;
        while at_start && chunk.starts_with(b"\xEF\xBB\xBF") {
            chunk = chunk.slice(3..);
        }
        at_start &= chunk.is_empty();
        Ok(chunk)
    });
    FinishedBody {
        body: Some(body.eventsource().boxed()),
        last_event_seen: false,
    }
    .boxed()
}

pub(super) fn sse_event_stream(response: reqwest::Response) -> BoxedEventStream {
    response_events(response)
        .map(|item| item.map_err(SseReadError::Upstream))
        .boxed()
}

pub(super) fn guarded_sse_event_stream(response: reqwest::Response) -> BoxedEventStream {
    stall_guard(sse_event_stream(response), stream_stall_cap())
}
