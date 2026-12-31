use futures::StreamExt as _;

use crate::agent::{
    Agent, InputSubmit, LateContext, ProviderError, ToolBefore, ToolContext, ToolOutput,
    salvage_partial_text, thinking_blocks,
};
use crate::agent_compact::needs_pre_turn_compact;
use crate::agent_tools::{PendingToolCall, answer_pending_tools};
use crate::error::CoreError;
use crate::event::{AgentEvent, CompactReason, StopReason, StreamEvent, Usage};
use crate::message::{ChatRequest, ContentBlock, Message, Role, ThoughtSignature};

const STEERS_PER_STEP: usize = 32;

const MAX_CUTOFFS: u8 = 3;

const PROJECT_CONTEXT: &str = "project-context";

const CONTEXT_WAIT: std::time::Duration = std::time::Duration::from_millis(150);

const CUTOFF_NUDGE: &str = "Your last response hit the output token limit. Do not apologize, recap, or repeat yourself. Break the remaining work into smaller pieces.";

const OUTPUT_ROOM_CAP: usize = 64_000;

fn repair_args(schema: &serde_json::Value, args: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    let Value::Object(mut map) = args else {
        return args;
    };
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    map.retain(|key, value| !value.is_null() || required.contains(&key.as_str()));
    let props = schema.get("properties").and_then(Value::as_object);
    for (key, value) in map.iter_mut() {
        let Some(ty) = props
            .and_then(|p| p.get(key))
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Value::String(text) = value else {
            continue;
        };
        let parsed = match ty {
            "integer" => text.trim().parse::<i64>().ok().map(Value::from),
            "number" => serde_json::from_str::<serde_json::Number>(text.trim())
                .ok()
                .map(Value::Number),
            "boolean" => match text.trim() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            "object" => serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_object),
            "array" => serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_array),
            _ => None,
        };
        if let Some(parsed) = parsed {
            *value = parsed;
        }
    }
    Value::Object(map)
}

const MAX_TURN_RETRIES: u8 = 8;

const MAX_STREAM_STALL_RETRIES: u8 = 2;

const STALL_HINTS: [&str; 3] = ["stream stalled", "request idle", "sent nothing"];

fn retries_allowed(e: &ProviderError) -> u8 {
    match silent_stall(e) {
        true => MAX_STREAM_STALL_RETRIES,
        false => MAX_TURN_RETRIES,
    }
}

fn silent_stall(e: &ProviderError) -> bool {
    matches!(e.class(), ProviderError::Stream(m) if STALL_HINTS.iter().any(|h| m.contains(h)))
}

const MAX_TURN_RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

fn retry_budget() -> std::time::Duration {
    std::time::Duration::from_secs(60)
}

fn waits_out_rate_limit(detail: &str) -> bool {
    detail.starts_with("rate limited")
        && !crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
}

fn retry_give_up(detail: &str, retries: u8, waited: Option<std::time::Duration>) -> CoreError {
    let span = waited
        .map(|d| format!(" over ~{}s", d.as_secs()))
        .unwrap_or_default();
    CoreError::Provider(format!(
        "still failing after {retries} retries{span}: {detail} — try again, check the endpoint, or /models to switch provider"
    ))
}

const QUOTA_WINDOW_HINTS: [&str; 8] = [
    "quota",
    "usage limit",
    "session limit",
    "resets in ~",
    "insufficient balance",
    "insufficient credits",
    "5-hour limit",
    "hour limit",
];

fn quota_flavored(e: &ProviderError) -> bool {
    let msg = match e.class() {
        ProviderError::Auth(msg) | ProviderError::Quota { message: msg, .. } => msg,
        _ => return false,
    };
    if e.detail().is_some_and(|d| d.status == Some(429)) {
        return true;
    }
    let lower = msg.to_lowercase();
    QUOTA_WINDOW_HINTS.iter().any(|h| lower.contains(h))
}

const HOPELESS_HINTS: [&str; 8] = [
    "weekly usage",
    "weekly quota",
    "monthly usage",
    "monthly quota",
    "subscription sharing usage limit",
    "content policy",
    "provider refusal",
    "usage polic",
];

fn hopeless(e: &ProviderError) -> bool {
    let lower = e.to_string().to_lowercase();
    HOPELESS_HINTS.iter().any(|h| lower.contains(h))
}

const ACTION_LIMIT_HINTS: [&str; 6] = [
    "connect a provider",
    "subscribe",
    "switch models",
    "upgrade your plan",
    "add credits",
    "top up",
];

fn action_limit(e: &ProviderError) -> bool {
    let lower = e.to_string().to_lowercase();
    ACTION_LIMIT_HINTS.iter().any(|h| lower.contains(h))
}

const ROUTING_FLAVOR_HINTS: [&str; 5] = [
    "not a chat model",
    "does not exist",
    "no such model",
    "model not found",
    "unsupported model",
];

fn routing_flavored(e: &ProviderError) -> bool {
    let ProviderError::BadRequest(msg) = e.class() else {
        return false;
    };
    let lower = msg.to_lowercase();
    ROUTING_FLAVOR_HINTS.iter().any(|h| lower.contains(h))
}

fn reset_hint_from_text(msg: &str) -> Option<std::time::Duration> {
    let lower = msg.to_lowercase();
    let Some(rest) = lower.split_once("resets in ~").map(|(_, rest)| rest) else {
        return reset_clock_wait(&lower);
    };
    let mut rest = rest;
    let mut total = None;
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(n) = rest[..digits].parse::<u64>() else {
            break;
        };
        rest = &rest[digits..];
        let each = match rest.as_bytes().first() {
            Some(b'd') => 86400,
            Some(b'h') => 3600,
            Some(b's') => 1,
            _ => 60,
        };
        total = Some(total.unwrap_or(0) + n * each);
        rest = rest
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .trim_start();
    }
    total.map(std::time::Duration::from_secs)
}

const QUOTA_CLOCK_FALLBACK: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn parse_clock_reset(text: &str) -> Option<(u64, Option<String>)> {
    let rest = text.get(text.find("resets ")? + "resets ".len()..)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let hour: u64 = rest.get(..digits)?.parse().ok()?;
    let mut rest = rest.get(digits..)?;
    let mut minute = 0;
    if let Some(after) = rest.strip_prefix(':') {
        minute = after.get(..2)?.parse().ok()?;
        rest = after.get(2..)?;
    }
    let hour = if let Some(after) = rest.strip_prefix("am") {
        rest = after;
        hour % 12
    } else {
        rest = rest.strip_prefix("pm")?;
        hour % 12 + 12
    };
    if minute > 59 {
        return None;
    }
    let tz = rest
        .trim_start()
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .map(|(tz, _)| tz.trim().to_string())
        .filter(|tz| !tz.is_empty());
    Some((hour * 60 + minute, tz))
}

fn machine_zone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':').trim();
        if !tz.is_empty() {
            return Some(tz.to_string());
        }
    }
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let path = link.to_string_lossy().into_owned();
    Some(path.split("zoneinfo/").nth(1).unwrap_or(&path).to_string())
}

fn local_clock_minutes(tz: Option<&str>) -> Option<u64> {
    let mut date = std::process::Command::new("date");
    date.arg("+%H:%M");
    if let Some(tz) = tz
        && !machine_zone().is_some_and(|zone| zone.eq_ignore_ascii_case(tz))
    {
        if tz.contains("..")
            || !std::path::Path::new("/usr/share/zoneinfo")
                .join(tz)
                .is_file()
        {
            return None;
        }
        date.env("TZ", tz);
    }
    let out = date.output().ok()?;
    let clock = String::from_utf8(out.stdout).ok()?;
    let (hour, minute) = clock.trim().split_once(':')?;
    Some(hour.parse::<u64>().ok()? % 24 * 60 + minute.parse::<u64>().ok()? % 60)
}

fn reset_clock_wait(text: &str) -> Option<std::time::Duration> {
    let lower = text.to_lowercase();
    let (target, tz) = parse_clock_reset(&lower)?;
    let Some(now) = local_clock_minutes(tz.as_deref()) else {
        return Some(QUOTA_CLOCK_FALLBACK);
    };
    Some(std::time::Duration::from_secs(
        (target + 1440 - now) % 1440 * 60,
    ))
}

fn terminal_error(e: ProviderError, retries: u8) -> CoreError {
    if matches!(
        e.class(),
        ProviderError::Quota {
            resets_in: Some(_),
            ..
        }
    ) {
        return e;
    }
    if retries >= MAX_TURN_RETRIES {
        return retry_give_up(&e.to_string(), retries, None);
    }
    match reset_clock_wait(&e.to_string()) {
        Some(resets_in) => CoreError::Quota {
            message: e.to_string(),
            resets_in: Some(resets_in),
        },
        None => e,
    }
}

fn provider_reset_hint(e: &ProviderError) -> Option<std::time::Duration> {
    if let ProviderError::Quota {
        resets_in: Some(wait),
        ..
    } = e.class()
    {
        return Some(*wait);
    }
    if let Some(d) = e.detail() {
        if let Some(hint) = d.retry_after() {
            return Some(hint);
        }
        if let Some(hint) = d.vendor_message.as_deref().and_then(reset_hint_from_text) {
            return Some(hint);
        }
    }
    reset_hint_from_text(&e.to_string())
}

fn turn_retry_detail(e: &ProviderError, attempt: u8, already_shown: bool) -> String {
    let what = if already_shown {
        "same error".to_string()
    } else {
        e.to_string()
    };
    let mut detail = format!("{what} · retry {attempt}/{}", retries_allowed(e));
    if attempt >= MAX_STREAM_STALL_RETRIES && silent_stall(e) {
        detail
            .push_str(" — the provider accepted the request but sends nothing; try another model");
    }
    detail.chars().take(300).collect()
}

fn turn_retry_wait(
    e: &ProviderError,
    attempt: u8,
    retry_quota: bool,
) -> Option<std::time::Duration> {
    if !retry_quota && (matches!(e.class(), ProviderError::Quota { .. }) || quota_flavored(e)) {
        return None;
    }
    if attempt >= MAX_TURN_RETRIES {
        return None;
    }
    if silent_stall(e) && attempt >= MAX_STREAM_STALL_RETRIES {
        return None;
    }
    if matches!(e.class(), ProviderError::Quota { .. })
        && crate::agent::FALLBACK_READY.load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    let long_quota = matches!(
        e.class(),
        ProviderError::Quota { resets_in: Some(wait), .. } if *wait > retry_budget()
    );
    if long_quota && crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    if reset_clock_wait(&e.to_string()).is_some_and(|wait| wait > retry_budget()) {
        return None;
    }
    let hint = provider_reset_hint(e);
    if hint.is_none()
        && quota_flavored(e)
        && action_limit(e)
        && crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    if hint.is_none() && hopeless(e) {
        return None;
    }
    if hint.is_some_and(|h| h > MAX_TURN_RETRY_WAIT) {
        return None;
    }
    if !e.retryable() && !quota_flavored(e) && !routing_flavored(e) {
        return None;
    }
    let backoff = std::time::Duration::from_secs(3).saturating_mul(1u32 << attempt.min(10));
    Some(hint.map_or(backoff, |h| h.max(backoff)))
}

pub(crate) const CONTAMINATED_SCRUB_MARKER: &str =
    "(previous attempt was cut off by a stream error; partial output omitted — start fresh)";

const MASK_STALE_ROUNDS: usize = 10;

const MASK_MIN_BYTES: usize = 2_048;

const MASK_MIN_SAVED_TOKENS: usize = 4_096;

impl Agent {
    pub(crate) fn scrubbed_messages(&self) -> Vec<Message> {
        if self.masked_prefix == 0 && self.contaminated.is_empty() {
            return self.messages.clone();
        }
        self.messages
            .iter()
            .enumerate()
            .map(|(idx, message)| {
                if self.contaminated.contains(&idx) {
                    return Message::assistant(CONTAMINATED_SCRUB_MARKER);
                }
                if idx >= self.masked_prefix {
                    return message.clone();
                }
                self.masked(message)
            })
            .collect()
    }

    fn masked(&self, message: &Message) -> Message {
        let content = message
            .content
            .iter()
            .map(|block| match block {
                ContentBlock::ToolResult {
                    id,
                    content,
                    is_error,
                    ..
                } if content.len() >= MASK_MIN_BYTES => ContentBlock::ToolResult {
                    id: id.clone(),
                    content: crate::compact::tool_result_stub(
                        id,
                        content,
                        self.session_id.as_deref(),
                    ),
                    is_error: *is_error,
                    elapsed_ms: None,
                },
                _ => block.clone(),
            })
            .collect();
        Message {
            role: message.role,
            injected: message.injected,
            content,
        }
    }

    pub(crate) fn restore_mask(&mut self) {
        use crate::prefix_guard::message_digest;
        let Some(sent) = self.prefix_guard.last() else {
            return;
        };
        let masked = self.messages.iter().enumerate().rposition(|(i, message)| {
            sent.message_digest_at(i).is_some_and(|was| {
                was != message_digest(message) && was == message_digest(&self.masked(message))
            })
        });
        self.masked_prefix = masked.map_or(0, |i| i + 1);
    }

    fn stale_boundary(&self) -> usize {
        let groups = crate::compact::atomic_groups(&self.messages);
        if groups.len() <= MASK_STALE_ROUNDS {
            return 0;
        }
        groups[..groups.len() - MASK_STALE_ROUNDS]
            .iter()
            .map(|g| g.len())
            .sum()
    }

    pub fn mask_stale_tool_output(&mut self) -> usize {
        let boundary = self.stale_boundary();
        if boundary <= self.masked_prefix {
            return 0;
        }
        let stale = &self.messages[self.masked_prefix..boundary];
        let kept: Vec<Message> = stale.iter().map(|m| self.masked(m)).collect();
        let saved = crate::agent_compact::est_tokens(stale)
            .saturating_sub(crate::agent_compact::est_tokens(&kept));
        if saved < MASK_MIN_SAVED_TOKENS {
            return 0;
        }
        let measured = self.estimate_tokens();
        self.prefix_guard.expect_change("stale output mask");
        self.masked_prefix = boundary;
        self.context_usage = Some((measured.saturating_sub(saved), self.messages.len()));
        self.warm_run = None;
        saved
    }
}

fn is_blank_input(msg: &Message) -> bool {
    msg.content.iter().all(|b| match b {
        ContentBlock::Text { text } => text.trim().is_empty(),
        _ => false,
    })
}

fn context_prefix(source: &str) -> String {
    if source == PROJECT_CONTEXT {
        "[Context update]\n[project-context: replaces earlier project rules]\n".to_owned()
    } else {
        format!("[Context update]\n[{source}]\n")
    }
}

impl Agent {
    async fn switch_during(&mut self, wait: std::time::Duration, ctx: &ToolContext) -> bool {
        let Some(hook) = self.switch.clone() else {
            if !wait.is_zero() {
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = ctx.cancel.cancelled() => {}
                }
            }
            return false;
        };
        let until = tokio::time::Instant::now() + wait;
        loop {
            if let Some(swap) = hook().await {
                self.adopt_model(swap);
                return true;
            }
            let now = tokio::time::Instant::now();
            if now >= until {
                return false;
            }
            let step = (until - now).min(std::time::Duration::from_millis(100));
            tokio::select! {
                _ = tokio::time::sleep(step) => {}
                _ = ctx.cancel.cancelled() => return false,
            }
        }
    }

    async fn gather_context(&mut self) {
        self.place_late_context().await;
        let deadline = tokio::time::Instant::now() + CONTEXT_WAIT;
        let asked: Vec<_> = self
            .hooks
            .iter()
            .filter(|h| h.is_global())
            .filter(|h| {
                !self
                    .late_context
                    .iter()
                    .any(|late| late.source == h.context_source())
            })
            .map(|h| {
                let source = h.context_source().to_owned();
                let may_be_late =
                    h.claims("prompt/context") && self.last_context(&source).is_some();
                let hook = h.clone();
                let answer = tokio::spawn(async move { hook.prompt_context().await });
                (source, may_be_late, answer)
            })
            .collect();
        for (source, may_be_late, mut answer) in asked {
            let note = if may_be_late {
                match tokio::time::timeout_at(deadline, &mut answer).await {
                    Ok(note) => note,
                    Err(_) => {
                        self.late_context.push(LateContext {
                            source,
                            session: self.session_id.clone(),
                            answer,
                        });
                        continue;
                    }
                }
            } else {
                answer.await
            };
            self.place_context(&source, note.ok().flatten());
        }
    }

    async fn place_late_context(&mut self) {
        for late in std::mem::take(&mut self.late_context) {
            if late.session != self.session_id {
                continue;
            }
            if late.answer.is_finished() {
                let note = late.answer.await.ok().flatten();
                self.place_context(&late.source, note);
            } else {
                self.late_context.push(late);
            }
        }
    }

    fn last_context(&self, source: &str) -> Option<&str> {
        let prefix = context_prefix(source);
        self.messages
            .iter()
            .rev()
            .filter(|m| m.injected)
            .flat_map(|m| m.content.iter().rev())
            .find_map(|b| {
                let ContentBlock::Text { text } = b else {
                    return None;
                };
                text.strip_prefix(&prefix).or_else(|| {
                    text.strip_prefix("[Context update]\n").filter(|old| {
                        source == PROJECT_CONTEXT
                            && old.starts_with("Project rules, outermost directory first")
                    })
                })
            })
    }

    fn place_context(&mut self, source: &str, note: Option<String>) {
        let project = source == PROJECT_CONTEXT;
        let body = note.as_deref().unwrap_or_default().trim_end();
        if !project && body.is_empty() {
            return;
        }
        let previous = self.last_context(source);
        if previous.is_none() && body.is_empty() {
            return;
        }
        let body = if body.is_empty() {
            "No project rules remain."
        } else {
            body
        };
        if previous != Some(body) {
            let text = format!("{}{body}", context_prefix(source));
            self.messages.push(Message::user_injected(text));
        }
    }

    fn collect_background_notifications(&mut self, ctx: &ToolContext) -> bool {
        let notices = self.executor.drain_notifications(ctx);
        let any = !notices.is_empty();
        for notice in notices {
            self.messages.push(Message::user_injected(format!(
                "[Background task notification]\n{notice}"
            )));
        }
        any
    }

    fn surface_running_jobs(&mut self, ctx: &ToolContext) {
        if let Some(note) = self.executor.running_jobs_note(ctx) {
            self.messages.push(Message::user_injected(format!(
                "[Background jobs still running]\n{note}\nEnd your turn to be woken when one finishes; `tail` a log to peek."
            )));
        }
    }

    async fn emit_turn_end(&self, usage: &Usage) {
        if let Some(warm) = &self.warm_run {
            warm.settle();
        }
        *self.turn_billed.lock().unwrap_or_else(|e| e.into_inner()) = *usage;
    }

    async fn notify_post_tool(&self, name: &str, output: &ToolOutput) {
        let mut notices = Vec::with_capacity(self.hooks.len());
        for hook in &self.hooks {
            notices.push(hook.post_tool(name, output));
        }
        futures::future::join_all(notices).await;
    }

    async fn preflight(
        &self,
        ctx: &ToolContext,
        name: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, ToolOutput> {
        if self.toolbox && crate::kit::is_kit_name(name) {
            return Err(crate::kit::answer(&self.tools, args));
        }
        if !self.tools.iter().any(|t| t.name == name) {
            let names: Vec<String> = self.tools.iter().map(|t| t.name.clone()).collect();
            return Err(ToolOutput::error(crate::tool_out::unknown_tool(
                name, &names,
            )));
        }
        if !args.is_object() {
            let got = match args {
                serde_json::Value::Null => {
                    "nothing (empty arguments — output may have been truncated)".to_string()
                }
                serde_json::Value::String(s) => {
                    let head: String = s.chars().take(200).collect();
                    format!("unparseable text: {head:?}")
                }
                other => other.to_string(),
            };
            return Err(ToolOutput::error(format!(
                "Invalid arguments for tool '{name}': expected a JSON object, got {got}. Please provide a valid JSON object."
            )));
        }
        let mut effective_args = args.clone();
        for hook in &self.hooks {
            match hook.tool_before(name, &effective_args).await {
                ToolBefore::Allow => {}
                ToolBefore::Modify(rewritten) => effective_args = rewritten,
                ToolBefore::Deny(reason) => return Err(ToolOutput::error(reason)),
                ToolBefore::Cancel(reason) => {
                    ctx.cancel.cancel();
                    return Err(ToolOutput::error(reason));
                }
            }
        }
        for hook in &self.hooks {
            hook.pre_tool(name, &effective_args).await;
        }
        Ok(effective_args)
    }

    pub async fn run(
        &mut self,
        input: Message,
        ctx: ToolContext,
    ) -> Result<Vec<AgentEvent>, CoreError> {
        if is_blank_input(&input) {
            return Ok(vec![]);
        }
        let Some(input) = self.apply_input_hooks(input).await else {
            return Ok(vec![]);
        };
        self.messages.push(input);
        self.run_inner(ctx, None).await
    }

    pub async fn run_streaming(
        &mut self,
        input: Message,
        ctx: ToolContext,
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> Result<Vec<AgentEvent>, CoreError> {
        if is_blank_input(&input) {
            return Ok(vec![]);
        }
        let Some(input) = self.apply_input_hooks(input).await else {
            return Ok(vec![]);
        };
        self.messages.push(input);
        self.run_inner(ctx, Some(on_event)).await
    }

    fn bill_tool_usage(
        billed: &mut Usage,
        name: &str,
        output: &ToolOutput,
        model: &str,
        session: Option<&str>,
    ) {
        if let Some(u) = output.usage.as_deref().filter(|u| u.any()) {
            billed.accumulate(u);
            u.log_request(&format!("tool:{name}"), model, session);
        }
    }

    async fn apply_tool_after(&self, name: &str, output: &ToolOutput) -> ToolOutput {
        let mut output = output.clone();
        if name == "bash"
            && let Some(bridge) = &self.kit_bridge
        {
            bridge.attach_carried(&mut output);
        }
        for hook in &self.hooks {
            if let Some(replacement) = hook.tool_after(name, &output).await {
                output = ToolOutput {
                    elapsed_ms: replacement.elapsed_ms.or(output.elapsed_ms),
                    ..replacement
                };
            }
        }
        output
    }

    async fn apply_input_hooks(&self, input: Message) -> Option<Message> {
        if input.role != Role::User
            || !input
                .content
                .iter()
                .all(|b| matches!(b, ContentBlock::Text { .. }))
        {
            return Some(input);
        }
        let mut text = input.text_content();
        for hook in &self.hooks {
            match hook.input_submit(&text).await {
                InputSubmit::Pass => {}
                InputSubmit::Handled => return None,
                InputSubmit::Rewrite(t) => text = t,
            }
        }

        if text.trim().is_empty() {
            return None;
        }
        Some(Message::user(text))
    }

    async fn run_inner(
        &mut self,
        ctx: ToolContext,
        sink: Option<&mut dyn FnMut(&AgentEvent)>,
    ) -> Result<Vec<AgentEvent>, CoreError> {
        let started = std::time::Instant::now();
        let session_id = ctx.session_id.clone();
        *self.turn_billed.lock().unwrap_or_else(|e| e.into_inner()) = Usage::default();
        let out = Box::pin(self.run_turn_body(ctx, sink)).await;
        if let Some(ref bridge) = self.kit_bridge {
            bridge.set_turn(None);
        }
        let usage = *self.turn_billed.lock().unwrap_or_else(|e| e.into_inner());
        let info = crate::agent::TurnEndInfo {
            session_id,
            interactive: crate::agent::INTERACTIVE_SESSION
                .load(std::sync::atomic::Ordering::Relaxed),
            focused: crate::agent::TERMINAL_FOCUSED.load(std::sync::atomic::Ordering::Relaxed),
            took_ms: started.elapsed().as_millis() as u64,
            error: out.as_ref().err().map(crate::agent::TurnEndInfo::error_for),
        };
        if self.turn_end_deferred {
            self.stash_turn_end(usage, info);
        } else {
            let mut notices = Vec::with_capacity(self.hooks.len());
            for hook in &self.hooks {
                notices.push(hook.turn_end(&usage, &info));
            }
            futures::future::join_all(notices).await;
        }
        out
    }

    async fn run_turn_body(
        &mut self,
        ctx: ToolContext,
        mut sink: Option<&mut dyn FnMut(&AgentEvent)>,
    ) -> Result<Vec<AgentEvent>, CoreError> {
        self.session_id = ctx.session_id.clone();
        self.compact_failed_at = None;

        self.refresh_tools();
        self.ensure_kit_bridge();
        if let Some(ref bridge) = self.kit_bridge {
            bridge.set_turn(Some(ctx.clone()));
        }
        log::info!(target: "gray_agent", "agent run start ({} messages)", self.messages.len());
        let mut events = Vec::new();

        let mut cutoffs: u8 = 0;

        let mut jobs_note_due = true;

        macro_rules! emit {
            ($ev:expr) => {{
                let ev = $ev;
                if let Some(cb) = sink.as_deref_mut() {
                    cb(&ev);
                }
                events.push(ev);
            }};
        }
        emit!(AgentEvent::Start);
        let mut total_usage = Usage::default();

        let mut billed = Usage::default();

        let mut turn_retries: u8 = 0;

        let mut retry_clock: Option<tokio::time::Instant> = None;
        let mut stream_output: Option<tokio::time::Instant> = None;
        let mut last_output: Option<tokio::time::Instant> = None;
        let mut last_retry_err: Option<String> = None;

        let mut overflow_recovery_attempted = false;

        if let Some(hook) = self.checkpoint.clone() {
            hook(
                &self.messages,
                self.history_revision(),
                self.measured_context_tokens(),
                self.replayed_len(),
            )
            .await;
        }
        self.gather_context().await;

        for hook in &self.hooks {
            if let Some(text) = hook.agent_before_start().await {
                self.messages.push(Message::user_injected(text));
            }
        }

        self.turn_system = Some(self.system.clone());

        'turn: loop {
            if ctx.cancel.is_cancelled() {
                self.emit_turn_end(&billed).await;
                return Err(CoreError::Cancelled);
            }
            if let Some(max) = self.max_steps
                && self.steps_completed >= max
            {
                self.emit_turn_end(&billed).await;
                return Err(CoreError::BudgetExhausted(format!(
                    "max turns {max} reached — stopping (raise with --max-turns N)"
                )));
            }

            self.place_late_context().await;
            self.collect_background_notifications(&ctx);
            if std::mem::take(&mut jobs_note_due) {
                self.surface_running_jobs(&ctx);
            }

            self.switch_during(std::time::Duration::ZERO, &ctx).await;

            if let Some(steer) = self.steer.clone() {
                for _ in 0..STEERS_PER_STEP {
                    let Some(steer) = steer() else {
                        break;
                    };
                    emit!(AgentEvent::Steered {
                        text: steer.text.clone(),
                        attachments: steer.attachments,
                    });
                    self.messages.push(steer.message);
                }
            }

            if let Some(hook) = self.checkpoint.clone() {
                hook(
                    &self.messages,
                    self.history_revision(),
                    self.measured_context_tokens(),
                    self.replayed_len(),
                )
                .await;
            }

            let media_pressure = self.media_pressure();
            if media_pressure == crate::agent_compact::MediaPressure::Stub {
                let media_elided = self.elide_media_over_budget();
                if media_elided > 0 {
                    log::info!(
                        target: "gray_agent",
                        "media payload budget: {media_elided} older images stubbed (cold cache)"
                    );
                }
            }

            if media_pressure != crate::agent_compact::MediaPressure::Clear
                || needs_pre_turn_compact(
                    self.estimate_tokens(),
                    self.context_window,
                    self.compact_reserve,
                    self.compact_ceiling,
                )
            {
                while crate::compact::media_over_budget(&self.messages)
                    || needs_pre_turn_compact(
                        self.estimate_tokens(),
                        self.context_window,
                        self.compact_reserve,
                        self.compact_ceiling,
                    )
                {
                    if self.compaction_backed_off() {
                        break;
                    }
                    let before = (self.estimate_tokens(), self.messages.len());
                    emit!(AgentEvent::Compacting);
                    match self.try_compact_pre_turn().await {
                        Ok(true) => {
                            let after = self.estimate_tokens();
                            self.compact_failed_at =
                                (!crate::compact::media_over_budget(&self.messages)
                                    && needs_pre_turn_compact(
                                        after,
                                        self.context_window,
                                        self.compact_reserve,
                                        self.compact_ceiling,
                                    ))
                                .then_some(after);
                            let reason = self.ceiling_reason(before.0);
                            emit!(AgentEvent::compacted(
                                before.0,
                                self.estimate_tokens(),
                                before.1,
                                self.messages.len(),
                                reason,
                                crate::agent_compact::last_summary(&self.messages)
                            ));
                            jobs_note_due = true;
                            continue;
                        }
                        Ok(false) => {
                            self.compact_failed_at = Some(self.estimate_tokens());
                            break;
                        }
                        Err(e) => {
                            if matches!(e.class(), CoreError::Cancelled | CoreError::Auth(_)) {
                                self.emit_turn_end(&billed).await;
                                return Err(e);
                            }
                            let estimate = self.estimate_tokens();
                            if self.context_window.is_none_or(|w| estimate < w) {
                                log::warn!(
                                    target: "gray_agent",
                                    "compaction summary failed; continuing with the full history: {e}"
                                );
                                let why: String = e.to_string().chars().take(160).collect();
                                emit!(AgentEvent::Notice {
                                    message: format!(
                                        "Could not summarize the earlier conversation ({why}); continuing with the full history."
                                    ),
                                });
                                self.compact_failed_at = Some(estimate);
                                break;
                            }
                            let window = self.context_window.unwrap_or_default();
                            let err = CoreError::ContextOverflow(format!(
                                "the request no longer fits the {window}-token context window and the summary failed ({e})"
                            ));
                            self.emit_turn_end(&billed).await;
                            return Err(err);
                        }
                    }
                }
                if crate::compact::media_over_budget(&self.messages) {
                    let media_elided = self.elide_media_over_budget();
                    if media_elided > 0 {
                        log::info!(
                            target: "gray_agent",
                            "media payload budget: {media_elided} older images stubbed (compaction could not shed)"
                        );
                    }
                }
            }

            if std::mem::take(&mut jobs_note_due) {
                self.surface_running_jobs(&ctx);
            }

            self.toolbox_prepare();

            let mut request_messages = self.scrubbed_messages();
            if request_messages
                .last()
                .is_some_and(|message| message.role == Role::Assistant)
            {
                request_messages.push(Message::user_injected(crate::compact::CONTINUE_TAIL));
            }

            for hook in &self.hooks {
                if let Some(msgs) = hook.context_build(&request_messages).await {
                    request_messages = msgs;
                }
            }

            let estimated_tokens = self.estimate_tokens();
            let req = ChatRequest {
                system: (!self.system_text().is_empty()).then(|| self.system_text().to_string()),
                messages: request_messages,
                tools: self.request_tools(),
                max_tokens: self.context_window.and_then(|window| {
                    let room = window.saturating_sub(estimated_tokens + 4096);
                    (room < OUTPUT_ROOM_CAP).then(|| room.max(1024) as u32)
                }),
            };
            if log::log_enabled!(target: "gray_agent", log::Level::Debug) {
                log::debug!(target: "gray_agent", "request tools: {} defs, {} bytes json", req.tools.len(), serde_json::to_vec(&req.tools).map_or(0, |v| v.len()));
            }
            let prev_len = self.prefix_guard.last().map_or(0, |fp| fp.message_count());
            if let Some((change, announced)) =
                self.prefix_guard.observe(self.provider.model_id(), &req)
                && let Some(cause) = crate::prefix_guard::describe(change, announced, prev_len)
            {
                log::info!(target: "gray_agent", "prefix changed: {change} ({cause})");
                emit!(AgentEvent::PrefixChanged { cause });
            }
            if let Some(sink) = &self.prefix_fp_sink
                && let Some(fp) = self.prefix_guard.last()
            {
                sink(fp);
            }

            let request_sent = tokio::time::Instant::now();
            self.last_request_at = Some(std::time::Instant::now());

            if let Ok(mut hint) = self.warm_hint.lock() {
                hint.prompt_tokens = estimated_tokens;
                hint.cache_reported = self.warm_cache_reported == Some(true);
            }
            let warm_off = self
                .warm_hint
                .lock()
                .map(|hint| hint.warm_off)
                .unwrap_or(false);
            if let Some(prev) = self.warm_run.take()
                && let Ok(spent) = prev.spent.lock()
            {
                billed.accumulate(&spent);
            }
            if self.cache_warm.is_some() && !warm_off {
                let warm_spent = std::sync::Arc::new(std::sync::Mutex::new(Usage::default()));
                let phase = crate::cache_warm::warm_phase();
                self.warm_run = Some(crate::cache_warm::ActiveWarm {
                    guard: crate::cache_warm::WarmGuard(tokio::spawn(
                        crate::cache_warm::keep_warm(
                            self.provider.clone(),
                            req.clone(),
                            self.cache_warm.clone().unwrap(),
                            self.warm_hint.clone(),
                            request_sent,
                            warm_spent.clone(),
                            phase.clone(),
                            self.warm_refreshed.clone(),
                        ),
                    )),
                    phase,
                    spent: warm_spent,
                });
            }

            let mut text_parts: Vec<String> = Vec::new();
            let mut thinking_text = String::new();

            let mut pending_reasoning: Vec<(String, String)> = Vec::new();
            let mut pending: Vec<PendingToolCall> = Vec::new();
            let mut drafts: std::collections::HashMap<String, AgentEvent> = Default::default();
            let mut last_progress_index = None;
            let mut provider_ran_tools = false;
            let (stop_reason, usage) = {
                let mut stream = self.provider.stream(req);
                loop {
                    let next_event = tokio::select! {
                        ev = stream.next() => ev,
                        _ = ctx.cancel.cancelled() => {
                            if !text_parts.is_empty() {
                                salvage_partial_text(
                                    &mut self.messages,
                                    thinking_text.clone(),
                                    text_parts.concat(),
                                    &pending_reasoning,
                                    self.provider.model_id(),
                                );
                            }
                            self.emit_turn_end(&billed).await;
                            return Err(CoreError::Cancelled);
                        }
                        _ = async {
                            match retry_clock {
                                Some(start) => {
                                    let since = last_output.map_or(start, |at| at.max(start));
                                    tokio::time::sleep_until(since + retry_budget()).await
                                }
                                None => std::future::pending::<()>().await,
                            }
                        } => {
                            if !text_parts.is_empty() {
                                salvage_partial_text(
                                    &mut self.messages,
                                    thinking_text.clone(),
                                    text_parts.concat(),
                                    &pending_reasoning,
                                    self.provider.model_id(),
                                );
                                self.contaminated.insert(self.messages.len() - 1);
                            }
                            self.emit_turn_end(&billed).await;
                            return Err(retry_give_up(
                                last_retry_err.as_deref().unwrap_or("provider unreachable"),
                                turn_retries,
                                Some(retry_budget()),
                            ));
                        }
                    };

                    if matches!(next_event, Some(Ok(StreamEvent::MessageComplete { .. }))) {
                        retry_clock = None;
                        stream_output = None;
                        last_output = None;
                    } else if matches!(
                        next_event,
                        Some(Ok(StreamEvent::TextDelta { .. }
                            | StreamEvent::ThinkingDelta { .. }
                            | StreamEvent::ToolCallDelta { .. }
                            | StreamEvent::ToolCallDraft { .. }
                            | StreamEvent::ToolRan { .. }
                            | StreamEvent::ReasoningItem { .. }))
                    ) {
                        let now = tokio::time::Instant::now();
                        stream_output.get_or_insert(now);
                        last_output = Some(now);
                    }

                    const MAX_EVENTS: usize = 500_000;
                    if events.len() >= MAX_EVENTS {
                        self.emit_turn_end(&billed).await;
                        return Err(CoreError::Provider("turn event limit exceeded".into()));
                    }
                    match next_event.unwrap_or_else(|| {
                        Err(ProviderError::Stream(
                            "provider stream ended without completion".into(),
                        ))
                    }) {
                        Ok(StreamEvent::TextDelta { delta }) => {
                            if !delta.is_empty() {
                                emit!(AgentEvent::text_delta(delta.clone()));
                                text_parts.push(delta);
                            }
                        }
                        Ok(StreamEvent::ThinkingDelta { delta }) => {
                            if !delta.is_empty() {
                                emit!(AgentEvent::thinking_delta(delta.clone()));
                                thinking_text.push_str(&delta);
                            }
                        }
                        Ok(StreamEvent::ReasoningItem {
                            item_id,
                            encrypted_content,
                        }) => {
                            pending_reasoning.push((item_id, encrypted_content));
                        }
                        Ok(StreamEvent::ToolCallDraft {
                            id,
                            name,
                            arguments_delta,
                        }) => {
                            if let Some(cb) = sink.as_deref_mut()
                                && !(self.toolbox && crate::kit::is_kit_name(&name))
                            {
                                let call = id.clone();
                                let draft = drafts.entry(id).or_insert_with_key(|id| {
                                    cb(&AgentEvent::tool_call_start(id.as_str(), name.as_str()));
                                    AgentEvent::tool_call_progress(id.as_str(), name.as_str(), "")
                                });
                                if let AgentEvent::ToolCallProgress { args_so_far, .. } = draft {
                                    args_so_far.push_str(&arguments_delta);
                                    if name == "bash"
                                        && let Some(bridge) = &self.kit_bridge
                                    {
                                        bridge.note_draft(&call, args_so_far);
                                    }
                                }
                                cb(draft);
                            }
                        }
                        Ok(StreamEvent::ToolRan {
                            id,
                            name,
                            args,
                            output,
                            is_error,
                            images,
                            usage,
                        }) => {
                            provider_ran_tools = true;
                            turn_retries = 0;
                            last_retry_err = None;
                            if drafts.remove(&id).is_some() {
                                events.push(AgentEvent::tool_call_start(id.clone(), name.clone()));
                            } else {
                                emit!(AgentEvent::tool_call_start(id.clone(), name.clone()));
                            }
                            emit!(AgentEvent::tool_call_end(id.clone(), args.clone()));
                            let output = ToolOutput {
                                is_error,
                                images,
                                ..ToolOutput::ok(output)
                            };
                            self.notify_post_tool(&name, &output).await;
                            emit!(AgentEvent::tool_output(id.clone(), &output));

                            let mut content = thinking_blocks(
                                std::mem::take(&mut thinking_text),
                                &std::mem::take(&mut pending_reasoning),
                                self.provider.model_id(),
                            );
                            let text = std::mem::take(&mut text_parts).concat();
                            if !text.is_empty() {
                                content.push(ContentBlock::Text { text });
                            }
                            content.push(ContentBlock::ToolUse {
                                id: id.clone(),
                                name,
                                args,
                                thought_signature: None,
                            });
                            self.messages.push(Message {
                                role: Role::Assistant,
                                injected: false,
                                content,
                            });
                            self.messages.push(Message {
                                role: Role::User,
                                injected: false,
                                content: output.message_blocks(&id),
                            });
                            if let Some(usage) = usage {
                                total_usage = usage;
                                total_usage.normalize();
                                billed.accumulate(&usage);
                                usage.log_request(
                                    "turn",
                                    self.provider.model_id(),
                                    self.session_id.as_deref(),
                                );
                                self.record_context_usage(&usage);
                                emit!(AgentEvent::StepUsage { usage: total_usage });
                            }
                            emit!(AgentEvent::MessageBoundary);
                            self.steps_completed = self.steps_completed.saturating_add(1);
                            if let Some(hook) = self.checkpoint.clone() {
                                hook(
                                    &self.messages,
                                    self.history_revision(),
                                    self.measured_context_tokens(),
                                    self.replayed_len(),
                                )
                                .await;
                            }

                            let steer = self.steer.as_ref().and_then(|steer| steer());
                            let steered = steer.is_some();
                            if let Some(steer) = steer {
                                emit!(AgentEvent::Steered {
                                    text: steer.text.clone(),
                                    attachments: steer.attachments,
                                });
                                self.messages.push(steer.message);
                            }
                            if steered || self.max_steps.is_some_and(|m| self.steps_completed >= m)
                            {
                                continue 'turn;
                            }
                            if drafts.is_empty() {
                                if self.compaction_due() {
                                    log::info!(
                                        target: "gray_agent",
                                        "compaction: due inside the agent's own run at {}",
                                        self.estimate_tokens()
                                    );
                                    continue 'turn;
                                }
                                self.maybe_start_background_compaction();
                            }
                        }
                        Ok(StreamEvent::ToolCallDelta {
                            index,
                            id,
                            name,
                            arguments_delta,
                            thought_signature,
                        }) => {
                            const MAX_TOOL_CALL_INDEX: usize = 4096;
                            if index > MAX_TOOL_CALL_INDEX {
                                self.emit_turn_end(&billed).await;
                                return Err(CoreError::Provider(format!(
                                    "tool-call index {index} exceeds limit ({MAX_TOOL_CALL_INDEX})"
                                )));
                            }
                            while pending.len() <= index {
                                pending.push(PendingToolCall::default());
                            }
                            let slot = &mut pending[index];

                            if let Some(signature) = thought_signature {
                                if slot
                                    .thought_signature
                                    .as_ref()
                                    .is_some_and(|s| s != &signature)
                                {
                                    self.emit_turn_end(&billed).await;
                                    return Err(CoreError::Provider(format!(
                                        "provider changed thought signature for tool-call index {index}"
                                    )));
                                }
                                slot.thought_signature = Some(signature);
                            }

                            if let Some(new_id) = id
                                && !new_id.trim().is_empty()
                            {
                                if let Some(existing) = slot.id.as_ref() {
                                    if existing != &new_id {
                                        self.emit_turn_end(&billed).await;
                                        return Err(CoreError::Provider(format!(
                                            "provider changed tool-call id for index {index}: {existing:?} -> {new_id:?}"
                                        )));
                                    }
                                } else {
                                    slot.id = Some(new_id);
                                }
                            }
                            if let Some(new_name) = name
                                && !new_name.trim().is_empty()
                            {
                                if let Some(existing) = slot.name.as_ref() {
                                    if existing != &new_name {
                                        self.emit_turn_end(&billed).await;
                                        return Err(CoreError::Provider(format!(
                                            "provider changed tool-call name for index {index}: {existing:?} -> {new_name:?}"
                                        )));
                                    }
                                } else {
                                    slot.name = Some(new_name);
                                }
                            }
                            slot.arguments.push_str(&arguments_delta);

                            if !slot.started
                                && slot.id.as_ref().is_some_and(|s| !s.trim().is_empty())
                                && slot.name.as_ref().is_some_and(|s| !s.trim().is_empty())
                            {
                                let live_id = slot.id.clone().unwrap();
                                let live_name = slot.name.clone().unwrap();
                                if drafts.contains_key(&live_id) {
                                    events.push(AgentEvent::tool_call_start(live_id, live_name));
                                } else if !self.toolbox || !crate::kit::is_kit_name(&live_name) {
                                    emit!(AgentEvent::tool_call_start(live_id, live_name));
                                }
                                slot.started = true;
                            }

                            if slot.started
                                && !arguments_delta.is_empty()
                                && !(self.toolbox
                                    && slot.name.as_deref().is_some_and(crate::kit::is_kit_name))
                            {
                                let live_id = slot.id.as_deref().unwrap();
                                let live_name = slot.name.as_ref().unwrap();
                                if let Some(AgentEvent::ToolCallProgress {
                                    id,
                                    name,
                                    args_so_far,
                                }) = events.last_mut()
                                    && id.as_str() == live_id
                                {
                                    if last_progress_index == Some(index) {
                                        args_so_far.push_str(&arguments_delta);
                                    } else {
                                        name.clone_from(live_name);
                                        args_so_far.clone_from(&slot.arguments);
                                    }
                                } else {
                                    events.push(AgentEvent::tool_call_progress(
                                        live_id,
                                        live_name.as_str(),
                                        slot.arguments.as_str(),
                                    ));
                                }
                                last_progress_index = Some(index);
                                if let Some(cb) = sink.as_deref_mut() {
                                    cb(events.last().unwrap());
                                }
                            }
                        }
                        Ok(StreamEvent::MessageComplete { stop_reason, usage }) => {
                            break (
                                stop_reason.unwrap_or(StopReason::EndTurn),
                                usage.unwrap_or_default(),
                            );
                        }

                        Ok(StreamEvent::StreamError { message, details }) => {
                            if !waits_out_rate_limit(&details) {
                                retry_clock.get_or_insert_with(tokio::time::Instant::now);
                            }
                            last_retry_err = Some(if details.is_empty() {
                                message.clone()
                            } else {
                                details.clone()
                            });
                            emit!(AgentEvent::stream_error(message.clone(), details.clone()));
                        }
                        Err(e) => {
                            if !ctx.cancel.is_cancelled()
                                && let Some(delay) =
                                    turn_retry_wait(&e, turn_retries, self.retry_quota)
                            {
                                last_output = None;
                                if let Some(started) = stream_output.take()
                                    && let Some(clock) = retry_clock.as_mut()
                                {
                                    *clock += started.elapsed();
                                }
                                let fresh_clock = provider_reset_hint(&e).is_some()
                                    || silent_stall(&e)
                                    || waits_out_rate_limit(&e.to_string());
                                let allowed = retries_allowed(&e);
                                if fresh_clock {
                                    retry_clock = None;
                                }
                                let waited = if fresh_clock {
                                    std::time::Duration::ZERO
                                } else {
                                    retry_clock
                                        .get_or_insert_with(tokio::time::Instant::now)
                                        .elapsed()
                                };
                                let remaining = retry_budget().saturating_sub(waited);
                                if !fresh_clock && remaining.is_zero() {
                                    if !text_parts.is_empty() {
                                        salvage_partial_text(
                                            &mut self.messages,
                                            thinking_text.clone(),
                                            text_parts.concat(),
                                            &pending_reasoning,
                                            self.provider.model_id(),
                                        );
                                        self.contaminated.insert(self.messages.len() - 1);
                                    }
                                    self.emit_turn_end(&billed).await;
                                    return Err(retry_give_up(
                                        &e.to_string(),
                                        turn_retries,
                                        Some(waited),
                                    ));
                                }
                                turn_retries += 1;
                                last_retry_err = Some(e.to_string());
                                let wait = if fresh_clock {
                                    delay
                                } else {
                                    delay.min(remaining)
                                };
                                log::warn!(
                                    target: "gray_agent",
                                    "turn failed retryably; whole-turn retry {turn_retries}/{allowed} in {wait:?}: {e}"
                                );
                                let already_shown = matches!(
                                    events.last(),
                                    Some(AgentEvent::StreamError { details, .. })
                                        if *details == e.to_string().chars().take(200).collect::<String>()
                                );
                                emit!(AgentEvent::stream_error(
                                    format!("Retrying turn... {turn_retries}/{allowed}"),
                                    turn_retry_detail(&e, turn_retries, already_shown)
                                ));
                                if self.switch_during(wait, &ctx).await {
                                    turn_retries = 0;
                                    retry_clock = None;
                                    last_retry_err = None;
                                    continue 'turn;
                                }
                                if ctx.cancel.is_cancelled() {
                                    self.emit_turn_end(&billed).await;
                                    return Err(CoreError::Cancelled);
                                }
                                continue 'turn;
                            }

                            if !text_parts.is_empty() {
                                salvage_partial_text(
                                    &mut self.messages,
                                    thinking_text.clone(),
                                    text_parts.concat(),
                                    &pending_reasoning,
                                    self.provider.model_id(),
                                );

                                self.contaminated.insert(self.messages.len() - 1);
                            }

                            if e.should_compress() {
                                let before = (self.estimate_tokens(), self.messages.len());
                                emit!(AgentEvent::Compacting);
                                match self.try_compact_budgeted().await {
                                    Ok(true) => {
                                        emit!(AgentEvent::compacted(
                                            before.0,
                                            self.estimate_tokens(),
                                            before.1,
                                            self.messages.len(),
                                            CompactReason::Overflow,
                                            crate::agent_compact::last_summary(&self.messages)
                                        ));
                                        jobs_note_due = true;
                                        continue 'turn;
                                    }
                                    other => {
                                        if let Err(summary_err) = &other {
                                            log::warn!(
                                                target: "gray_agent",
                                                "compaction during overflow recovery failed; history unchanged: {summary_err}"
                                            );
                                        }
                                        let err = terminal_error(e, turn_retries);
                                        self.emit_turn_end(&billed).await;
                                        return Err(err);
                                    }
                                }
                            }
                            let err = terminal_error(e, turn_retries);
                            self.emit_turn_end(&billed).await;
                            return Err(err);
                        }
                    }
                }
            };

            turn_retries = 0;
            retry_clock = None;
            stream_output = None;
            last_retry_err = None;
            if usage.any() {
                total_usage = usage;
                total_usage.normalize();
            }
            if !usage.is_context_only() {
                billed.accumulate(&usage);
                usage.log_request("turn", self.provider.model_id(), self.session_id.as_deref());
            }

            {
                let fallback_base = self.messages.len();
                for (wire_index, slot) in pending.iter_mut().enumerate() {
                    if !slot.name.as_ref().is_some_and(|s| !s.trim().is_empty()) {
                        continue;
                    }
                    if !slot.id.as_ref().is_some_and(|s| !s.trim().is_empty()) {
                        slot.id = Some(format!("gray_call_{fallback_base}_{wire_index}"));
                    }
                    if !slot.started {
                        let id = slot.id.clone().unwrap();
                        let name = slot.name.clone().unwrap();
                        if !self.toolbox || !crate::kit::is_kit_name(&name) {
                            emit!(AgentEvent::tool_call_start(id, name));
                        }
                        slot.started = true;
                    }
                }
            }
            if usage.any() {
                emit!(AgentEvent::StepUsage { usage: total_usage });
            }

            let mut content = thinking_blocks(
                std::mem::take(&mut thinking_text),
                &pending_reasoning,
                self.provider.model_id(),
            );
            let had_thinking = !content.is_empty();
            let text = text_parts.concat();
            let text_is_empty = text.is_empty();
            if !text.is_empty() {
                content.push(ContentBlock::Text { text });
            }
            let mut invalid_args: std::collections::HashMap<String, String> = Default::default();
            for (index, call) in pending.iter().enumerate() {
                let name = match call.name.as_ref() {
                    Some(n) if !n.trim().is_empty() => n.clone(),
                    _ if !call.arguments.trim().is_empty() => "unnamed_tool".to_string(),
                    _ => {
                        log::warn!(target: "gray_agent", "dropping tool call index {index} with empty name (args: {})", call.arguments.chars().take(200).collect::<String>());
                        continue;
                    }
                };

                let Some(id) = call.id.clone().filter(|s| !s.trim().is_empty()) else {
                    log::warn!(target: "gray_agent", "dropping tool call index {index} with empty id after fallback");
                    continue;
                };
                let (args, valid) = call.parsed_args();
                if !valid {
                    log::warn!(target: "gray_agent", "tool call '{name}' has malformed JSON arguments: {}", call.arguments.chars().take(200).collect::<String>());
                    let message = crate::agent_tools::malformed_arguments_message(
                        &self.tools,
                        &name,
                        stop_reason == StopReason::MaxTokens,
                    );
                    invalid_args.insert(id.clone(), message);
                }
                content.push(ContentBlock::ToolUse {
                    id,
                    name,
                    args,
                    thought_signature: call.thought_signature.clone().map(|signature| {
                        ThoughtSignature {
                            signature,
                            model: self.provider.model_id().to_string(),
                        }
                    }),
                });
            }
            let assistant = Message {
                role: Role::Assistant,
                injected: false,
                content,
            };
            self.messages.push(assistant.clone());

            self.record_context_usage(&usage);
            self.maybe_start_background_compaction();
            let caching = usage.cache_read_input_tokens
                + usage.cached_tokens
                + usage.cache_write_input_tokens
                > 0;
            self.warm_cache_reported = Some(self.warm_cache_reported == Some(true) || caching);
            if let (true, Ok(mut hint)) = (usage.input_tokens > 0, self.warm_hint.lock()) {
                hint.prompt_tokens = usage.input_tokens;
                hint.cache_reported = self.warm_cache_reported == Some(true);
            }

            let overflow_retry =
                stop_reason == StopReason::MaxTokens && !overflow_recovery_attempted;
            if (overflow_retry || stop_reason == StopReason::EndTurn)
                && self.context_window.is_some_and(|w| {
                    crate::overflow::is_silent_overflow(&usage, stop_reason, w)
                        && crate::agent_compact::est_tokens(&self.messages).saturating_sub(
                            crate::agent_compact::retained_message_budget(
                                self.compact_keep,
                                self.context_window,
                                self.compact_reserve,
                                self.compact_ceiling,
                            ),
                        ) >= usage.input_tokens.saturating_sub(w)
                })
            {
                if overflow_retry
                    && self
                        .messages
                        .last()
                        .is_some_and(|m| m.role == Role::Assistant)
                {
                    self.messages.pop();
                }
                let before = (self.estimate_tokens(), self.messages.len());
                emit!(AgentEvent::Compacting);
                if let Ok(true) = self.try_compact_pre_turn().await {
                    emit!(AgentEvent::compacted(
                        before.0,
                        self.estimate_tokens(),
                        before.1,
                        self.messages.len(),
                        CompactReason::Overflow,
                        crate::agent_compact::last_summary(&self.messages)
                    ));
                    jobs_note_due = true;
                    if overflow_retry {
                        overflow_recovery_attempted = true;
                        continue 'turn;
                    }
                }
            }

            let tool_uses: Vec<(String, String, serde_json::Value)> = assistant
                .content
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::ToolUse { id, name, args, .. } => {
                        if self.toolbox && crate::kit::is_kit_name(name) {
                            let (name, args) = crate::kit::run_target(&self.tools, args)
                                .unwrap_or_else(|| (name.clone(), args.clone()));
                            emit!(AgentEvent::tool_call_start(id.clone(), name.clone()));
                            Some((id.clone(), name, args))
                        } else {
                            Some((id.clone(), name.clone(), args.clone()))
                        }
                    }
                    _ => None,
                })
                .collect();
            let tool_uses: Vec<(String, String, serde_json::Value)> = tool_uses
                .into_iter()
                .map(
                    |(id, name, args)| match self.tools.iter().find(|t| t.name == name) {
                        Some(def) => (id, name, repair_args(&def.parameters, args)),
                        None => (id, name, args),
                    },
                )
                .collect();

            if stop_reason == StopReason::MaxTokens && !tool_uses.is_empty() {
                for (id, name, args) in &tool_uses {
                    emit!(AgentEvent::tool_call_end(id.clone(), args.clone()));
                    let content = match invalid_args.get(id) {
                        Some(err) => err.clone(),
                        None => format!(
                            "Tool '{name}' was not executed: the response hit the output token limit, so its arguments may be truncated. Re-issue the tool call with complete arguments."
                        ),
                    };
                    emit!(AgentEvent::tool_result(id.clone(), content.clone(), true));
                    self.messages.push(Message {
                        role: Role::User,
                        injected: false,
                        content: vec![ContentBlock::ToolResult {
                            id: id.clone(),
                            content,
                            is_error: true,
                            elapsed_ms: None,
                        }],
                    });
                }
                self.steps_completed = self.steps_completed.saturating_add(1);
                cutoffs += 1;
                if cutoffs < MAX_CUTOFFS {
                    emit!(AgentEvent::MessageBoundary);
                    continue 'turn;
                }
                if let Some(warm) = &self.warm_run
                    && let Ok(spent) = warm.spent.lock()
                {
                    billed.accumulate(&spent);
                }
                billed.accumulate(&std::mem::take(&mut self.unbilled));
                emit!(AgentEvent::turn_end(stop_reason, billed));
                self.emit_turn_end(&billed).await;
                return Ok(events);
            }

            if text_is_empty && tool_uses.is_empty() && stop_reason != StopReason::MaxTokens {
                self.messages.pop();
                if stop_reason == StopReason::EndTurn && (had_thinking || provider_ran_tools) {
                    if self.collect_background_notifications(&ctx) {
                        emit!(AgentEvent::MessageBoundary);
                        continue 'turn;
                    }
                    if let Some(warm) = &self.warm_run
                        && let Ok(spent) = warm.spent.lock()
                    {
                        billed.accumulate(&spent);
                    }
                    billed.accumulate(&std::mem::take(&mut self.unbilled));
                    self.steps_completed = self.steps_completed.saturating_add(1);
                    emit!(AgentEvent::turn_end(stop_reason, billed));
                    self.emit_turn_end(&billed).await;
                    return Ok(events);
                }
                self.emit_turn_end(&billed).await;
                return Err(CoreError::Provider(format!(
                    "{} (stop={stop_reason:?})",
                    crate::error::EMPTY_REPLY
                )));
            }

            if stop_reason == StopReason::MaxTokens && tool_uses.is_empty() {
                cutoffs += 1;
                if cutoffs < MAX_CUTOFFS {
                    self.messages.push(Message::user_injected(CUTOFF_NUDGE));
                    emit!(AgentEvent::MessageBoundary);
                    continue 'turn;
                }
            } else {
                cutoffs = 0;
            }

            if !tool_uses.is_empty()
                && let Some(hook) = self.checkpoint.clone()
            {
                hook(
                    &self.messages,
                    self.history_revision(),
                    self.measured_context_tokens(),
                    self.replayed_len(),
                )
                .await;
            }

            if tool_uses.is_empty() {
                if self.collect_background_notifications(&ctx) {
                    emit!(AgentEvent::MessageBoundary);
                    continue 'turn;
                }

                let hit = if total_usage.input_tokens > 0 {
                    total_usage.cached_tokens as f64 / total_usage.input_tokens as f64 * 100.0
                } else {
                    0.0
                };

                if let Some(warm) = &self.warm_run
                    && let Ok(spent) = warm.spent.lock()
                {
                    billed.accumulate(&spent);
                }
                billed.accumulate(&std::mem::take(&mut self.unbilled));
                self.steps_completed = self.steps_completed.saturating_add(1);
                log::info!(target: "gray_agent", "agent run end: session={} stop={stop_reason:?}, usage in={} out={} cached={} hit={:.0}%, {} messages", ctx.session_id.as_deref().unwrap_or("-"), total_usage.input_tokens, total_usage.output_tokens, total_usage.cached_tokens, hit, self.messages.len());
                emit!(AgentEvent::turn_end(stop_reason, billed));
                self.emit_turn_end(&billed).await;
                return Ok(events);
            }

            self.steps_completed = self.steps_completed.saturating_add(1);

            let known: std::collections::HashSet<String> =
                self.tools.iter().map(|t| t.name.clone()).collect();
            let read_only: std::collections::HashSet<String> = self
                .tools
                .iter()
                .filter(|t| t.read_only)
                .map(|t| t.name.clone())
                .collect();

            let segments = crate::parallel::plan_segments(&tool_uses, &known, &read_only);
            for segment in segments {
                if let crate::parallel::Segment::Parallel(idxs) = segment {
                    let (Some(run_start), Some(run_end)) =
                        (idxs.first().copied(), idxs.last().map(|i| *i + 1))
                    else {
                        continue;
                    };
                    let mut ready: Vec<(usize, String, serde_json::Value)> =
                        Vec::with_capacity(idxs.len());
                    let mut inline_errors: std::collections::HashMap<usize, ToolOutput> =
                        std::collections::HashMap::new();
                    let mut cancelled_at: Option<usize> = None;
                    for &idx in &idxs {
                        let (id, name, args) = &tool_uses[idx];
                        if ctx.cancel.is_cancelled() {
                            cancelled_at = Some(idx);
                            break;
                        }
                        match match invalid_args.get(id) {
                            Some(err) => Err(ToolOutput::error(err.clone())),
                            None => self.preflight(&ctx, name, args).await,
                        } {
                            Ok(effective_args) => ready.push((idx, name.clone(), effective_args)),
                            Err(err) => {
                                inline_errors.insert(idx, err);
                                if ctx.cancel.is_cancelled() {
                                    cancelled_at = Some(idx);
                                    break;
                                }
                            }
                        }
                    }
                    if cancelled_at.is_some() {
                        crate::agent_tools::answer_pending_range(
                            self,
                            &tool_uses,
                            run_start,
                            run_end,
                            "cancelled by user",
                        );
                        answer_pending_tools(self, &tool_uses, run_end, "cancelled by user");
                        self.emit_turn_end(&billed).await;
                        return Err(CoreError::Cancelled);
                    }

                    for (idx, _, _) in &ready {
                        let (id, _, args) = &tool_uses[*idx];
                        emit!(AgentEvent::tool_call_end(id.clone(), args.clone()));
                    }

                    let timeout = self.tool_timeout;
                    let mut futs = Vec::with_capacity(ready.len());
                    for (idx, name, effective_args) in ready {
                        let ex = self.executor.clone();
                        let c = ctx.clone();
                        let sink = self.tool_output_sink(&tool_uses[idx].0);
                        futs.push((
                            idx,
                            Box::pin(async move {
                                let exec = ex.execute(&c, &name, effective_args);
                                let out = match sink {
                                    Some(sink) => {
                                        tokio::time::timeout(
                                            timeout,
                                            crate::agent::scope_tool_output(sink, exec),
                                        )
                                        .await
                                    }
                                    None => tokio::time::timeout(timeout, exec).await,
                                };
                                match out {
                                    Ok(output) => output,
                                    Err(_) => ToolOutput::error(format!(
                                        "Tool '{name}' timed out after {}s",
                                        timeout.as_secs()
                                    )),
                                }
                            })
                                as futures::future::BoxFuture<'static, ToolOutput>,
                        ));
                    }
                    let joined = crate::parallel::join_ordered(futs, &ctx.cancel).await;

                    let by_idx: std::collections::HashMap<usize, Option<ToolOutput>> =
                        joined.into_iter().collect();
                    let mut shortfall = false;
                    for &idx in &idxs {
                        let (id, name, args) = &tool_uses[idx];
                        if let Some(err) = inline_errors.remove(&idx) {
                            emit!(AgentEvent::tool_call_end(id.clone(), args.clone()));
                            emit!(AgentEvent::tool_result(
                                id.clone(),
                                err.content.clone(),
                                err.is_error
                            ));
                            self.messages.push(Message {
                                role: Role::User,
                                injected: false,
                                content: vec![ContentBlock::ToolResult {
                                    id: id.clone(),
                                    content: err.content,
                                    is_error: err.is_error,
                                    elapsed_ms: None,
                                }],
                            });
                            continue;
                        }
                        match by_idx.get(&idx) {
                            Some(Some(output)) => {
                                let output = self.apply_tool_after(name, output).await;
                                Self::bill_tool_usage(
                                    &mut billed,
                                    name,
                                    &output,
                                    self.provider.model_id(),
                                    ctx.session_id.as_deref(),
                                );
                                self.notify_post_tool(name, &output).await;
                                emit!(AgentEvent::tool_output(id.clone(), &output));
                                self.messages.push(Message {
                                    role: Role::User,
                                    injected: false,
                                    content: output.message_blocks(id),
                                });
                            }
                            _ => {
                                shortfall = true;
                                crate::agent_tools::insert_synthetic(
                                    self,
                                    self.messages.len(),
                                    id,
                                    "cancelled by user",
                                );
                            }
                        }
                    }
                    if shortfall {
                        answer_pending_tools(self, &tool_uses, run_end, "cancelled by user");
                        self.emit_turn_end(&billed).await;
                        return Err(CoreError::Cancelled);
                    }
                    continue;
                }
                let crate::parallel::Segment::Single(idx) = segment else {
                    continue;
                };
                let (id, name, args) = &tool_uses[idx];
                if ctx.cancel.is_cancelled() {
                    answer_pending_tools(self, &tool_uses, idx, "cancelled by user");
                    self.emit_turn_end(&billed).await;
                    return Err(CoreError::Cancelled);
                }

                emit!(AgentEvent::tool_call_end(id.clone(), args.clone()));

                let effective_args = match match invalid_args.get(id) {
                    Some(err) => Err(ToolOutput::error(err.clone())),
                    None => self.preflight(&ctx, name, args).await,
                } {
                    Ok(effective_args) => effective_args,
                    Err(err) => {
                        emit!(AgentEvent::tool_result(
                            id.clone(),
                            err.content.clone(),
                            err.is_error
                        ));
                        self.messages.push(Message {
                            role: Role::User,
                            injected: false,
                            content: vec![ContentBlock::ToolResult {
                                id: id.clone(),
                                content: err.content,
                                is_error: err.is_error,
                                elapsed_ms: None,
                            }],
                        });
                        if ctx.cancel.is_cancelled() {
                            answer_pending_tools(self, &tool_uses, idx + 1, "cancelled by user");
                            self.emit_turn_end(&billed).await;
                            return Err(CoreError::Cancelled);
                        }
                        continue;
                    }
                };

                let mut exec_fut: futures::future::BoxFuture<'_, ToolOutput> =
                    match self.tool_output_sink(id) {
                        Some(sink) => Box::pin(crate::agent::scope_tool_output(
                            sink,
                            self.executor.execute(&ctx, name, effective_args),
                        )),
                        None => Box::pin(self.executor.execute(&ctx, name, effective_args)),
                    };
                let deadline = tokio::time::Instant::now() + self.tool_timeout;
                let output = tokio::select! {
                    biased;
                    out = &mut exec_fut => out,
                    _ = tokio::time::sleep_until(deadline) => ToolOutput::error(format!(
                        "Tool '{name}' timed out after {}s",
                        self.tool_timeout.as_secs()
                    )),
                    _ = ctx.cancel.cancelled() => {
                        let report = match tokio::time::timeout(
                            crate::parallel::CANCEL_REPORT_GRACE,
                            &mut exec_fut,
                        )
                        .await
                        {
                            Ok(report) => report,
                            Err(_) => ToolOutput::error("cancelled by user"),
                        };
                        let report = self.apply_tool_after(name, &report).await;
                        Self::bill_tool_usage(&mut billed, name, &report, self.provider.model_id(), ctx.session_id.as_deref());
                        self.notify_post_tool(name, &report).await;
                        emit!(AgentEvent::tool_output(id.clone(), &report));
                        self.messages.push(Message {
                            role: Role::User,
                            injected: false,
                            content: vec![ContentBlock::ToolResult {
                                id: id.clone(),
                                content: report.content,
                                is_error: report.is_error,
                                elapsed_ms: None,
                            }],
                        });

                        answer_pending_tools(self, &tool_uses, idx + 1, "cancelled by user");
                        self.emit_turn_end(&billed).await;
                        return Err(CoreError::Cancelled);
                    }
                };
                let output = self.apply_tool_after(name, &output).await;
                Self::bill_tool_usage(
                    &mut billed,
                    name,
                    &output,
                    self.provider.model_id(),
                    ctx.session_id.as_deref(),
                );
                self.notify_post_tool(name, &output).await;

                emit!(AgentEvent::tool_output(id.clone(), &output));
                self.messages.push(Message {
                    role: Role::User,
                    injected: false,
                    content: output.message_blocks(id),
                });
            }

            emit!(AgentEvent::MessageBoundary);
        }
    }
}
