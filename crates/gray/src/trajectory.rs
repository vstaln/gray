use gray_core::AgentEvent;
use gray_core::event::Usage;
use gray_core::message::{Message, ToolDef};
use gray_core::redaction::redact_for_disclosure;
use serde_json::{Value, json};
use std::path::PathBuf;

fn clean(text: &str) -> String {
    redact_for_disclosure(text).into_text()
}

fn clean_value(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(clean(s)),
        Value::Array(items) => items.iter().map(clean_value).collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone(), clean_value(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[derive(Default)]
struct Open {
    at: String,
    text: String,
    thinking: String,
    names: Vec<(String, String)>,
    calls: Vec<Value>,
    results: Vec<Value>,
    usage: Option<Usage>,
}

pub(crate) struct Trajectory {
    path: PathBuf,
    session: String,
    agent: Value,
    model: Option<String>,
    effort: Option<String>,
    steps: Vec<Value>,
    open: Option<Open>,
    total: Usage,
    broken: bool,
}

impl Trajectory {
    pub(crate) fn new(
        path: PathBuf,
        session: &str,
        model: Option<&str>,
        effort: Option<String>,
        system: &str,
        tools: &[ToolDef],
    ) -> Self {
        let tools: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                }})
            })
            .collect();
        let mut agent = json!({
            "name": "gray",
            "version": env!("CARGO_PKG_VERSION"),
            "tool_definitions": tools,
        });
        if let Some(model) = model {
            agent["model_name"] = model.into();
        }
        let mut this = Self {
            path,
            session: session.to_string(),
            agent,
            model: model.map(str::to_string),
            effort,
            steps: Vec::new(),
            open: None,
            total: Usage::default(),
            broken: false,
        };
        this.push("system", system);
        this
    }

    fn push(&mut self, source: &str, text: &str) {
        self.steps.push(json!({
            "step_id": self.steps.len() + 1,
            "timestamp": now(),
            "source": source,
            "message": clean(text),
        }));
    }

    pub(crate) fn user(&mut self, message: &Message) {
        self.close();
        let text = message
            .content
            .iter()
            .filter_map(|b| b.provider_text())
            .collect::<Vec<_>>()
            .join("\n\n");
        self.push("user", &text);
        self.save();
    }

    fn open(&mut self) -> &mut Open {
        self.open.get_or_insert_with(|| Open {
            at: now(),
            ..Open::default()
        })
    }

    fn step(&self, open: &Open) -> Value {
        let mut step = json!({
            "step_id": self.steps.len() + 1,
            "timestamp": open.at,
            "source": "agent",
            "message": clean(&open.text),
            "llm_call_count": 1,
        });
        if let Some(model) = &self.model {
            step["model_name"] = model.as_str().into();
        }
        if let Some(effort) = &self.effort {
            step["reasoning_effort"] = effort.as_str().into();
        }
        if !open.thinking.is_empty() {
            step["reasoning_content"] = clean(&open.thinking).into();
        }
        if !open.calls.is_empty() {
            step["tool_calls"] = open.calls.clone().into();
        }
        if !open.results.is_empty() {
            step["observation"] = json!({"results": open.results});
        }
        if let Some(usage) = &open.usage {
            step["metrics"] = json!({
                "prompt_tokens": usage.input_tokens,
                "completion_tokens": usage.output_tokens,
                "cached_tokens": usage.cached_tokens,
            });
        }
        step
    }

    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            let step = self.step(&open);
            self.steps.push(step);
        }
    }

    pub(crate) fn event(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::TextDelta { delta } => self.open().text.push_str(delta),
            AgentEvent::ThinkingDelta { delta } => self.open().thinking.push_str(delta),
            AgentEvent::ToolCallStart { id, name } => {
                self.open().names.push((id.clone(), name.clone()));
            }
            AgentEvent::ToolCallEnd { id, args } => {
                let args = match clean_value(args) {
                    Value::Object(map) => Value::Object(map),
                    other => json!({"input": other}),
                };
                let open = self.open();
                let name = open.names.iter().rev().find(|(of, _)| of == id);
                let name = name.map(|(_, name)| name.clone()).unwrap_or_default();
                open.calls.push(json!({
                    "tool_call_id": id,
                    "function_name": name,
                    "arguments": args,
                }));
                self.save();
            }
            AgentEvent::ToolResult { id, output, .. } => {
                let output = clean(output);
                let open = self.open();
                let known = open.calls.iter().any(|c| c["tool_call_id"] == id.as_str());
                let mut result = json!({"content": output});
                if known {
                    result["source_call_id"] = id.as_str().into();
                }
                open.results.push(result);
                self.save();
            }
            AgentEvent::StepUsage { usage } => {
                self.total.accumulate(usage);
                self.open().usage = Some(*usage);
            }
            AgentEvent::StreamError { .. } => {
                if self.open.as_ref().is_some_and(|o| o.usage.is_none()) {
                    self.open = None;
                }
            }
            AgentEvent::Steered { text } => {
                self.close();
                self.push("user", text);
                self.save();
            }
            AgentEvent::Compacted {
                tokens_before,
                tokens_after,
                ..
            } => {
                self.close();
                self.push(
                    "system",
                    &format!("Context compacted from {tokens_before} to {tokens_after} tokens."),
                );
                self.save();
            }
            AgentEvent::MessageBoundary | AgentEvent::TurnEnd { .. } => {
                self.close();
                self.save();
            }
            _ => {}
        }
    }

    pub(crate) fn save(&mut self) {
        let mut steps = self.steps.clone();
        if let Some(open) = &self.open {
            steps.push(self.step(open));
        }
        let count = steps.len();
        let whole = json!({
            "schema_version": "ATIF-v1.7",
            "session_id": self.session,
            "agent": self.agent,
            "steps": steps,
            "final_metrics": {
                "total_prompt_tokens": self.total.input_tokens,
                "total_completion_tokens": self.total.output_tokens,
                "total_cached_tokens": self.total.cached_tokens,
                "total_steps": count,
            },
        });
        if let Err(e) = crate::util::atomic_write_json(&self.path, &whole)
            && !std::mem::replace(&mut self.broken, true)
        {
            eprintln!("warning: could not write the trajectory: {e:#}");
        }
    }
}
