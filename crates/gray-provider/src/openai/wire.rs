use super::*;

#[derive(Debug, Serialize)]
pub(crate) struct OpenAiChatRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max_completion_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max_tokens: Option<u32>,
    pub(super) messages: Vec<OpenAiMessageRequest>,
    pub(super) model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) prompt_cache_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reasoning: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reasoning_effort: Option<String>,
    pub(super) stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stream_options: Option<OpenAiStreamOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) thinking: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<OpenAiToolDefRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) top_p: Option<f32>,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiStreamOptions {
    pub(super) include_usage: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiMessageRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) content: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reasoning_content: Option<String>,
    pub(super) role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tool_calls: Option<Vec<OpenAiToolCallRequest>>,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiToolCallRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) extra_content: Option<OpenAiToolCallExtraContent>,
    pub(super) function: OpenAiFunctionCallRequest,
    pub(super) id: String,
    #[serde(rename = "type")]
    pub(super) call_type: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct OpenAiToolCallExtraContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) google: Option<OpenAiGoogleToolCallContent>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct OpenAiGoogleToolCallContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) thought_signature: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiFunctionCallRequest {
    pub(super) arguments: String,
    pub(super) name: String,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiToolDefRequest {
    pub(super) function: OpenAiFunctionDefRequest,
    #[serde(rename = "type")]
    pub(super) tool_type: String,
}

#[derive(Debug, Serialize)]
pub(super) struct OpenAiFunctionDefRequest {
    pub(super) description: String,
    pub(super) name: String,
    pub(super) parameters: Value,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiChunk {
    #[serde(default)]
    pub(super) choices: Vec<OpenAiChoiceChunk>,
    #[serde(default)]
    pub(super) usage: Option<OpenAiUsageChunk>,
    #[serde(default)]
    pub(super) error: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiChoiceChunk {
    #[serde(default)]
    pub(super) delta: OpenAiDeltaChunk,
    #[serde(default)]
    pub(super) finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct OpenAiDeltaChunk {
    #[serde(default)]
    pub(super) content: Option<String>,

    #[serde(default)]
    pub(super) reasoning_content: Option<String>,

    #[serde(default)]
    pub(super) reasoning: Option<String>,

    #[serde(default)]
    pub(super) thought: Option<String>,
    #[serde(default)]
    pub(super) thoughts: Option<String>,
    #[serde(default)]
    pub(super) tool_calls: Option<Vec<OpenAiToolCallChunk>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiToolCallChunk {
    pub(super) index: usize,
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) function: Option<OpenAiFunctionChunk>,
    #[serde(default)]
    pub(super) extra_content: Option<OpenAiToolCallExtraContent>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiFunctionChunk {
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) arguments: Option<String>,
}

fn null_as_zero<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    Ok(Option::<usize>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiUsageChunk {
    #[serde(default, deserialize_with = "null_as_zero", alias = "input_tokens")]
    pub(super) prompt_tokens: usize,
    #[serde(default, deserialize_with = "null_as_zero", alias = "output_tokens")]
    pub(super) completion_tokens: usize,
    #[serde(default, alias = "output_tokens_details")]
    pub(super) completion_tokens_details: Option<OpenAiCompletionDetails>,
    #[serde(default, alias = "input_tokens_details")]
    pub(super) prompt_tokens_details: Option<OpenAiPromptDetails>,

    #[serde(
        default,
        alias = "prompt_cache_hit_tokens",
        alias = "promptCacheHitTokens"
    )]
    pub(super) cached_tokens: Option<usize>,

    #[serde(default, alias = "promptCacheMissTokens")]
    pub(super) prompt_cache_miss_tokens: Option<usize>,

    #[serde(
        default,
        alias = "cache_creation_input_tokens",
        alias = "cacheCreationInputTokens"
    )]
    pub(super) cache_creation_input_tokens: Option<usize>,
    #[serde(
        default,
        alias = "cache_read_input_tokens",
        alias = "cacheReadInputTokens"
    )]
    pub(super) cache_read_input_tokens: Option<usize>,

    #[serde(
        default,
        deserialize_with = "null_as_zero",
        alias = "total_tokens",
        alias = "totalTokens"
    )]
    pub(super) total_tokens: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiCompletionDetails {
    #[serde(default, alias = "reasoningTokens")]
    pub(super) reasoning_tokens: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenAiPromptDetails {
    #[serde(default)]
    pub(super) cached_tokens: Option<usize>,
    #[serde(
        default,
        alias = "cache_creation_tokens",
        alias = "cacheCreationTokens"
    )]
    pub(super) cache_creation_tokens: Option<usize>,
    #[serde(default, alias = "cache_read_tokens", alias = "cacheReadTokens")]
    pub(super) cache_read_tokens: Option<usize>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ResponsesRequest {
    pub(super) model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) instructions: Option<String>,
    pub(super) input: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<ResponsesTool>,
    pub(super) stream: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) top_p: Option<f32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) prompt_cache_key: Option<String>,

    pub(super) store: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reasoning: Option<Value>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) include: Option<Vec<String>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max_output_tokens: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) previous_response_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tool_choice: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parallel_tool_calls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) text: Option<Value>,
}

#[derive(Debug, Serialize)]
pub(super) struct ResponsesTool {
    #[serde(rename = "type")]
    pub(super) tool_type: String,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) parameters: Value,
}
