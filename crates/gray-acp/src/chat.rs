use serde_json::{Value, json};

pub const TOOL_PREFIX: &str = "mcp__gray__";
const MAX_TRANSCRIPT_CHARS: usize = 400_000;
pub const MAX_PROMPT_BYTES: usize = 160_000;

pub struct PreparedTurn {
    pub system: String,
    pub input: Vec<Value>,
    pub tail: Vec<Value>,
    pub outputs: Vec<(String, String)>,
    pub tail_prompt: Vec<Value>,
    pub tools: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    pub overrides: Vec<(String, String)>,
}

pub fn split_model_overrides(model: &str) -> (String, Vec<(String, String)>) {
    let Some(open) = model.find('[') else {
        return (model.to_string(), Vec::new());
    };
    if !model.ends_with(']') {
        return (model.to_string(), Vec::new());
    }
    let base = model[..open].trim().to_string();
    let inner = &model[open + 1..model.len() - 1];
    let mut out = Vec::new();
    for pair in inner.split(',') {
        if let Some((k, v)) = pair.split_once('=') {
            out.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    (base, out)
}

fn item_type(item: &Value) -> &str {
    match item.get("type").and_then(Value::as_str) {
        Some(t) => t,
        None if item.get("role").is_some() => "message",
        None => "",
    }
}

fn text_of_content(content: &Value) -> String {
    let mut out = String::new();
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    if let Some(arr) = content.as_array() {
        for part in arr {
            match part.get("type").and_then(Value::as_str).unwrap_or("") {
                "input_text" | "output_text" | "text" => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        out.push_str(t);
                    }
                }
                "input_image" | "image_url" => out.push_str("[image]"),
                _ => {}
            }
        }
    }
    out
}

fn message_text(item: &Value) -> String {
    item.get("content").map(text_of_content).unwrap_or_default()
}

fn is_slash_command(text: &str) -> bool {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix('/') else {
        return false;
    };
    rest.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
}

pub fn item_to_transcript_pub(item: &Value) -> Option<String> {
    item_to_transcript(item)
}

fn item_to_transcript(item: &Value) -> Option<String> {
    match item_type(item) {
        "message" => {
            let role = item.get("role").and_then(Value::as_str).unwrap_or("user");
            let text = message_text(item);
            if text.trim().is_empty() {
                return None;
            }
            let tag = match role {
                "assistant" => "Assistant",
                "system" | "developer" => "System",
                _ => "User",
            };
            Some(format!("{tag}: {text}"))
        }
        "function_call" => {
            let name = item.get("name").and_then(Value::as_str).unwrap_or("?");
            let args = item
                .get("arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            Some(format!(
                "Assistant called tool {name} with arguments: {args}"
            ))
        }
        "function_call_output" => {
            let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("?");
            let output = item
                .get("output")
                .map(|o| match o {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            Some(format!("Tool result for {call_id}: {output}"))
        }
        _ => None,
    }
}

pub fn prepare_turn(body: &Value, model: &str) -> Result<PreparedTurn, String> {
    let input = body
        .get("input")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut system = body
        .get("instructions")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    for item in &input {
        if item_type(item) == "message" {
            let role = item.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "system" || role == "developer" {
                let text = message_text(item);
                if !text.is_empty() {
                    if !system.is_empty() {
                        system.push_str("\n\n");
                    }
                    system.push_str(&text);
                }
            }
        }
    }

    let tools = body
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let (base, overrides) = split_model_overrides(if model.is_empty() {
        body.get("model").and_then(Value::as_str).unwrap_or("")
    } else {
        model
    });
    let effort = overrides
        .iter()
        .find(|(k, _)| k == "effort")
        .map(|(_, v)| v.clone())
        .or_else(|| {
            body.pointer("/reasoning/effort")
                .and_then(Value::as_str)
                .map(str::to_string)
        });

    Ok(PreparedTurn {
        system,
        input,
        tail: Vec::new(),
        outputs: Vec::new(),
        tail_prompt: Vec::new(),
        tools,
        model: base,
        effort,
        overrides,
    })
}

pub(crate) fn image_only_message(item: &Value) -> bool {
    item_type(item) == "message"
        && item
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|parts| {
                !parts.is_empty()
                    && parts.iter().all(|p| {
                        matches!(
                            p.get("type").and_then(Value::as_str),
                            Some("input_image" | "image_url")
                        )
                    })
            })
}

pub fn assistant_side(item: &Value) -> bool {
    match item_type(item) {
        "function_call" | "reasoning" => true,
        "message" => item.get("role").and_then(Value::as_str) == Some("assistant"),
        _ => false,
    }
}

pub fn continuation<'a>(
    absorbed: &[Value],
    reply_call_ids: &[String],
    reply_text: &str,
    input: &'a [Value],
) -> Result<(&'a [Value], bool), &'static str> {
    if input.len() <= absorbed.len() || !input.starts_with(absorbed) {
        return Err("prefix");
    }
    let rest = &input[absorbed.len()..];
    let mut i = 0;
    let mut call_ids: Vec<String> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    while i < rest.len() && assistant_side(&rest[i]) {
        let item = &rest[i];
        match item_type(item) {
            "function_call" => call_ids.push(
                item.get("call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
            "message" => texts.push(message_text(item)),
            _ => {}
        }
        i += 1;
    }
    let undelivered = i == 0 && (!reply_call_ids.is_empty() || !reply_text.trim().is_empty());
    if !undelivered
        && (call_ids.as_slice() != reply_call_ids || texts.join("\n").trim() != reply_text.trim())
    {
        return Err("echo");
    }
    let tail = &rest[i..];
    if tail.is_empty() || tail.iter().any(assistant_side) {
        return Err("empty_delta");
    }
    Ok((tail, undelivered))
}

pub fn reply_signature(r: &TurnResult) -> (Vec<String>, String) {
    let mut call_ids = Vec::new();
    let mut texts = Vec::new();
    for item in &r.items {
        match item {
            OutItem::FunctionCall { call_id, .. } => call_ids.push(call_id.clone()),
            OutItem::Message { text } => texts.push(text.clone()),
            _ => {}
        }
    }
    (call_ids, texts.join("\n"))
}

pub fn split_tail(turn: &mut PreparedTurn) {
    split_tail_with(turn, false);
}

pub(crate) fn image_blocks(item: &Value) -> Vec<Value> {
    let Some(parts) = item.get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    parts
        .iter()
        .filter(|p| {
            matches!(
                p.get("type").and_then(Value::as_str),
                Some("input_image" | "image_url")
            )
        })
        .filter_map(|p| {
            let url = p
                .get("image_url")
                .and_then(|u| u.as_str().or_else(|| u.get("url").and_then(Value::as_str)))?;
            let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
            let mime = head.strip_suffix(";base64")?;
            if !matches!(
                mime,
                "image/png" | "image/jpeg" | "image/gif" | "image/webp"
            ) {
                return None;
            }
            Some(json!({"type": "image", "mimeType": mime, "data": data}))
        })
        .collect()
}

pub fn split_tail_with(turn: &mut PreparedTurn, images: bool) {
    let mut outputs = Vec::new();
    let mut prompt = Vec::new();
    for item in &turn.tail {
        if item_type(item) == "function_call_output" {
            let call_id = item
                .get("call_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let output = item
                .get("output")
                .map(|o| match o {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            outputs.push((call_id, output));
        } else {
            append_prompt_item(&mut prompt, item, images);
        }
    }
    turn.outputs = outputs;
    turn.tail_prompt = prompt;
}

pub(crate) fn append_prompt_item(prompt: &mut Vec<Value>, item: &Value, images: bool) {
    let is_message = item_type(item) == "message";
    let text = if is_message
        && matches!(
            item.get("role").and_then(Value::as_str),
            None | Some("user")
        ) {
        let raw = message_text(item);
        if is_slash_command(&raw) {
            Some(raw.trim_start().to_string())
        } else {
            item_to_transcript(item)
        }
    } else {
        item_to_transcript(item)
    };
    if let Some(mut text) = text {
        if text.len() > MAX_TRANSCRIPT_CHARS {
            let end = text.floor_char_boundary(MAX_TRANSCRIPT_CHARS);
            text.truncate(end);
            text.push_str("\n[truncated]");
        }
        prompt.push(json!({"type": "text", "text": text}));
    }
    if images && is_message {
        prompt.extend(image_blocks(item));
    }
}

fn block_text(block: &Value) -> Option<&str> {
    (block.get("type").and_then(Value::as_str) == Some("text"))
        .then(|| block.get("text").and_then(Value::as_str))
        .flatten()
}

fn is_real_user_block(text: &str) -> bool {
    let Some(body) = text.strip_prefix("User: ") else {
        return false;
    };
    let head = body.trim_start();
    !head.is_empty()
        && !head.starts_with("[Context update]")
        && !head.starts_with("<kit>")
        && !head.starts_with("[Background task notification]")
}

fn compact_text_block(block: &mut Value, max_body: usize) -> usize {
    let Some(text) = block_text(block) else {
        return 0;
    };
    if text.len() <= max_body + 96 {
        return 0;
    }
    let before = text.len();
    let keep = text.floor_char_boundary(max_body.min(before));
    let omitted = before.saturating_sub(keep);
    let shortened = format!(
        "{}\n[\u{2026} {omitted} bytes omitted to fit prompt limit]",
        &text[..keep]
    );
    let after = shortened.len();
    if after >= before {
        return 0;
    }
    *block = json!({"type": "text", "text": shortened});
    before - after
}

pub fn trim_prompt_blocks(blocks: &mut Vec<Value>, keep_prefix: usize, max_bytes: usize) {
    let text_len = |b: &Value| block_text(b).map_or(0, str::len);
    let mut total: usize = blocks.iter().map(text_len).sum();
    if total <= max_bytes {
        return;
    }
    let keep_prefix = keep_prefix.min(blocks.len());

    let tool_result_indices: Vec<usize> = (keep_prefix..blocks.len())
        .filter(|&i| block_text(&blocks[i]).is_some_and(|t| t.starts_with("Tool result for ")))
        .collect();
    let spare_tail = tool_result_indices.len().saturating_sub(2);
    for &idx in &tool_result_indices[..spare_tail] {
        if total <= max_bytes {
            return;
        }
        total -= compact_text_block(&mut blocks[idx], 320);
    }
    if total <= max_bytes {
        return;
    }

    for block in blocks.iter_mut().skip(keep_prefix) {
        if total <= max_bytes {
            return;
        }
        if block_text(block).is_some_and(|t| t.starts_with("Assistant called tool ")) {
            total -= compact_text_block(block, 320);
        }
    }
    for &idx in &tool_result_indices[spare_tail..] {
        if total <= max_bytes {
            return;
        }
        total -= compact_text_block(&mut blocks[idx], 8_000);
    }
    if total <= max_bytes {
        return;
    }

    let mut pinned: Vec<usize> = Vec::new();
    let first_user = (keep_prefix..blocks.len())
        .find(|&i| block_text(&blocks[i]).is_some_and(is_real_user_block));
    let last_user = (keep_prefix..blocks.len())
        .rev()
        .find(|&i| block_text(&blocks[i]).is_some_and(is_real_user_block));
    if let Some(i) = first_user {
        pinned.push(i);
    }
    if let Some(i) = last_user
        && !pinned.contains(&i)
    {
        pinned.push(i);
    }

    let mut out = blocks[..keep_prefix].to_vec();
    let mut pinned_set = Vec::new();
    for idx in pinned {
        let mut blk = blocks[idx].clone();
        compact_text_block(&mut blk, 8_000);
        out.push(blk);
        pinned_set.push(idx);
    }
    let marker = "[earlier history omitted to fit prompt limit]";
    let prefix_bytes: usize = out.iter().map(text_len).sum();
    let available = max_bytes.saturating_sub(prefix_bytes + marker.len());
    let mut kept_rev: Vec<Value> = Vec::new();
    let mut used = 0usize;
    let mut saw_text = false;
    for (offset, block) in blocks[keep_prefix..].iter().enumerate().rev() {
        let idx = keep_prefix + offset;
        if pinned_set.contains(&idx) {
            continue;
        }
        let len = text_len(block);
        if len == 0 {
            kept_rev.push(block.clone());
            continue;
        }
        if used + len <= available {
            used += len;
            saw_text = true;
            kept_rev.push(block.clone());
        } else if !saw_text {
            let room = available.saturating_sub(used);
            if room > 0
                && let Some(text) = block_text(block)
            {
                let start = text.ceil_char_boundary(text.len().saturating_sub(room));
                kept_rev.push(json!({"type": "text", "text": &text[start..]}));
            }
            break;
        } else {
            break;
        }
    }
    out.push(json!({"type": "text", "text": marker}));
    kept_rev.reverse();
    out.extend(kept_rev);
    *blocks = out;
}

#[derive(Default)]
pub struct TurnResult {
    pub items: Vec<OutItem>,
    pub usage: Option<Usage>,
    pub stop_reason: String,
    pub suspended: bool,
}

#[derive(Clone)]
pub enum OutItem {
    Message {
        text: String,
    },
    Reasoning {
        text: String,
    },
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
    },
}

#[derive(Default, Clone)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub extra: Value,
}

impl Usage {
    pub fn from_acp(v: &Value) -> Option<Usage> {
        let get = |k1: &str, k2: &str| {
            v.get(k1)
                .or_else(|| v.get(k2))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        let used = get("used", "used_tokens");
        let mut input = get("inputTokens", "input_tokens");
        let output = get("outputTokens", "output_tokens");
        let mut total = get("totalTokens", "total_tokens");
        let cached_opt = [
            "cached_tokens",
            "cachedTokens",
            "cachedReadTokens",
            "cached_read_tokens",
            "cacheReadInputTokens",
            "cache_read_input_tokens",
        ]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_u64))
        .or_else(|| {
            v.pointer("/input_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
        });
        let cached = cached_opt.unwrap_or(0);
        if input == 0 && output == 0 && total == 0 {
            if used == 0 {
                return None;
            }
            total = used;
        }
        if cached > 0 && input < cached {
            input = input.saturating_add(cached);
        }
        let mut extra = v.clone();
        if let Some(cached) = cached_opt {
            if let Some(obj) = extra.as_object_mut() {
                obj.insert("cached_tokens".to_string(), json!(cached));
            } else {
                extra = json!({"cached_tokens": cached});
            }
        }
        Some(Usage {
            input_tokens: input,
            output_tokens: output,
            total_tokens: if total != 0 { total } else { input + output },
            extra,
        })
    }

    pub fn cached_tokens(&self) -> u64 {
        self.extra
            .get("cached_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }

    pub fn set_cached_tokens(&mut self, cached: u64) {
        if cached == 0 && self.extra.get("cached_tokens").is_none() {
            return;
        }
        if let Some(obj) = self.extra.as_object_mut() {
            obj.insert("cached_tokens".to_string(), json!(cached));
        } else {
            self.extra = json!({"cached_tokens": cached});
        }
    }

    pub fn normalize_context(&mut self, calls: u64, context_used: Option<u64>) {
        if self.input_tokens == 0 {
            return;
        }
        let cached = self.cached_tokens();
        if let Some(used) = context_used
            && used > 0
            && self.input_tokens > used
        {
            let scaled_cached = ((cached as u128 * used as u128) / self.input_tokens as u128)
                .min(used as u128) as u64;
            self.input_tokens = used;
            self.set_cached_tokens(scaled_cached);
            self.total_tokens = self.input_tokens.saturating_add(self.output_tokens);
            return;
        }
        if calls <= 1 {
            return;
        }
        let per_input = self.input_tokens / calls;
        let per_cached = (cached / calls).min(per_input);
        self.input_tokens = per_input;
        self.set_cached_tokens(per_cached);
        self.total_tokens = self.input_tokens.saturating_add(self.output_tokens);
    }

    pub fn merge_step(&mut self, next: Usage) {
        let next_cached = next.cached_tokens();
        self.input_tokens = next.input_tokens;
        self.output_tokens = self.output_tokens.saturating_add(next.output_tokens);
        self.total_tokens = self.input_tokens.saturating_add(self.output_tokens);
        self.extra = next.extra;
        self.set_cached_tokens(next_cached);
    }
}

pub fn rand_hex(n: usize) -> String {
    let bytes = uuid::Uuid::new_v4();
    let mut s = String::with_capacity(n);
    for b in bytes.as_bytes().iter().cycle().take(n) {
        s.push_str(&format!("{b:02x}"));
    }
    s.truncate(n);
    s
}

fn sse(event: &Value) -> Vec<u8> {
    format!("data: {event}\n\n").into_bytes()
}

pub fn fold_result(r: &TurnResult, model: &str, response_id: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&sse(&json!({
        "type": "response.created",
        "response": {"id": response_id, "object": "response",
            "created_at": now_secs(), "status": "in_progress",
            "model": model, "output": []}
    })));
    for (index, item) in r.items.iter().enumerate() {
        match item {
            OutItem::Message { text } => {
                let item_id = format!("msg_{response_id}_{index}");
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.added", "output_index": index,
                    "item": {"id": item_id, "type": "message", "role": "assistant",
                        "status": "in_progress", "content": [
                            {"type": "output_text", "text": "", "annotations": []}]}
                })));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_text.delta", "item_id": item_id,
                    "output_index": index, "content_index": 0, "delta": text}
                )));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_text.done", "item_id": item_id,
                    "output_index": index, "content_index": 0, "text": text}
                )));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.done", "output_index": index,
                    "item": {"id": item_id, "type": "message", "role": "assistant",
                        "status": "completed", "content": [
                            {"type": "output_text", "text": text, "annotations": []}]}
                })));
            }
            OutItem::Reasoning { text } => {
                let item_id = format!("rs_{response_id}_{index}");
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.added", "output_index": index,
                    "item": {"id": item_id, "type": "reasoning", "summary": []}
                })));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.done", "output_index": index,
                    "item": {"id": item_id, "type": "reasoning",
                        "summary": [{"type": "summary_text", "text": text}]}
                })));
            }
            OutItem::FunctionCall {
                call_id,
                name,
                arguments,
            } => {
                let item_id = format!("fc_{response_id}_{index}");
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.added", "output_index": index,
                    "item": {"id": item_id, "type": "function_call",
                        "call_id": call_id, "name": name, "arguments": "",
                        "status": "in_progress"}
                })));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.function_call_arguments.done", "item_id": item_id,
                    "output_index": index, "arguments": arguments}
                )));
                out.extend_from_slice(&sse(&json!({
                    "type": "response.output_item.done", "output_index": index,
                    "item": {"id": item_id, "type": "function_call",
                        "call_id": call_id, "name": name, "arguments": arguments,
                        "status": "completed"}
                })));
            }
        }
    }
    let usage = r.usage.as_ref().map(|u| {
        let mut usage = json!({"input_tokens": u.input_tokens, "output_tokens": u.output_tokens,
            "total_tokens": u.total_tokens});
        if let Some(cached) = u.extra.get("cached_tokens").and_then(Value::as_u64) {
            usage["input_tokens_details"] = json!({"cached_tokens": cached});
        }
        usage
    });
    let status = if r.suspended {
        "incomplete"
    } else {
        "completed"
    };
    let mut response = json!({
        "id": response_id, "object": "response",
        "created_at": now_secs(), "status": status, "model": model,
        "output": serde_json::Value::Array(items_json(r)),
    });
    if let Some(u) = usage {
        response["usage"] = u;
    }
    out.extend_from_slice(&sse(
        &json!({"type": "response.completed", "response": response}),
    ));
    out.extend_from_slice(b"data: [DONE]\n\n");
    out
}

fn items_json(r: &TurnResult) -> Vec<Value> {
    r.items
        .iter()
        .map(|item| match item {
            OutItem::Message { text } => json!({
                "type": "message", "role": "assistant", "status": "completed",
                "content": [{"type": "output_text", "text": text, "annotations": []}]}),
            OutItem::Reasoning { text } => json!({
                "type": "reasoning",
                "summary": [{"type": "summary_text", "text": text}]}),
            OutItem::FunctionCall {
                call_id,
                name,
                arguments,
            } => json!({
                "type": "function_call", "call_id": call_id, "name": name,
                "arguments": arguments, "status": "completed"}),
        })
        .collect()
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod trim_tests {
    use super::*;

    #[test]
    fn shrinks_old_tool_results_before_dropping_user_prompt() {
        let big = "x".repeat(4_000);
        let mut blocks = vec![
            json!({"type": "text", "text": "User: please fix the release blockers and compare with t3code"}),
            json!({"type": "text", "text": format!("Tool result for call_1: {big}")}),
            json!({"type": "text", "text": format!("Tool result for call_2: {big}")}),
            json!({"type": "text", "text": format!("Tool result for call_3: {big}")}),
            json!({"type": "text", "text": "Tool result for call_4: recent ok"}),
        ];
        trim_prompt_blocks(&mut blocks, 0, 5_000);
        let joined: String = blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("please fix the release blockers and compare with t3code"));
        assert!(joined.contains("recent ok"));
        assert!(joined.len() <= 5_100, "trimmed size={}", joined.len());
    }

    #[test]
    fn pins_user_prompt_even_under_extreme_history_eviction() {
        let mut blocks = vec![json!({"type": "text", "text": "User: original task request"})];
        for i in 0..40 {
            blocks.push(
                json!({"type": "text", "text": format!("Assistant: step {i} {}", "a".repeat(300))}),
            );
        }
        blocks.push(json!({"type": "text", "text": "User: latest follow-up request"}));
        blocks.push(json!({"type": "text", "text": format!("Tool result for call_last: {}", "z".repeat(1_000))}));
        trim_prompt_blocks(&mut blocks, 0, 3_000);
        let texts: Vec<&str> = blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect();
        assert!(texts.iter().any(|t| t.contains("original task request")));
        assert!(texts.iter().any(|t| t.contains("latest follow-up request")));
        assert!(
            texts
                .iter()
                .any(|t| t.contains("[earlier history omitted to fit prompt limit]"))
        );
    }
}
