use super::*;

const OUTPUT_CAP: usize = 1200;

const THINKING_FLUSH: usize = 800;

const TEXT_EVERY: Duration = Duration::from_millis(200);

pub(super) struct JsonOutput {
    pub(super) turn_id: String,
    pub(super) session_id: Option<String>,
    pub(super) text: String,
    pub(super) usage: gray_core::event::Usage,
    pub(super) meter: Option<crate::print_meter::Meter>,

    pub(super) tools: HashMap<String, String>,

    pub(super) thinking: String,
    pub(super) show_reasoning: bool,

    pub(super) stream_text: bool,
    pub(super) segment: TextSegment,

    pub(super) labels: HashMap<String, String>,

    pub(super) previews: HashMap<String, String>,
}

#[derive(Default)]
pub(super) struct TextSegment {
    index: u64,

    pub(super) raw: String,

    sent: usize,

    tail: String,
    last_emit: Option<Instant>,
}

fn scrub(text: &str) -> String {
    let redaction = redact_for_disclosure(text);
    if redaction.has_secret() {
        redaction.into_text()
    } else {
        text.to_string()
    }
}

pub(super) fn stream_text_enabled() -> bool {
    gray_core::env_flag("GRAY_STREAM_TEXT")
}

pub(super) fn steer_enabled() -> bool {
    gray_core::env_flag("GRAY_STDIN_STEER")
}

impl JsonOutput {
    fn display_name(&self, name: &str) -> String {
        crate::tool_fmt::tool_display_name(name, self.labels.get(name).map(String::as_str))
    }

    pub(super) fn write(&self, mut row: serde_json::Value) -> std::io::Result<()> {
        row["protocol"] = 1.into();
        row["turn_id"] = self.turn_id.clone().into();
        row["session_id"] = self.session_id.clone().into();
        let mut out = std::io::stdout().lock();
        writeln!(out, "{row}")?;
        out.flush()
    }

    pub(super) fn event(&mut self, event: &AgentEvent) -> std::io::Result<()> {
        for row in self.rows(event) {
            self.write(row)?;
        }
        Ok(())
    }

    fn rows(&mut self, event: &AgentEvent) -> Vec<serde_json::Value> {
        if let AgentEvent::ThinkingDelta { delta } = event {
            if self.show_reasoning {
                self.thinking.push_str(delta);
                if self.thinking.chars().count() >= THINKING_FLUSH {
                    return self.take_thinking();
                }
            }
            return Vec::new();
        }
        if let AgentEvent::TextDelta { delta } = event {
            if !self.stream_text {
                return Vec::new();
            }
            self.segment.raw.push_str(delta);
            let due = self
                .segment
                .last_emit
                .is_none_or(|at| at.elapsed() >= TEXT_EVERY);
            return if due {
                self.take_text(false)
            } else {
                Vec::new()
            };
        }

        let mut rows = match event {
            AgentEvent::ToolCallStart { .. }
            | AgentEvent::MessageBoundary
            | AgentEvent::StepUsage { .. }
            | AgentEvent::TurnEnd { .. } => self.take_text(true),
            _ => Vec::new(),
        };
        if matches!(event, AgentEvent::StepUsage { .. }) {
            return rows;
        }
        let mut row = serde_json::json!({"type": "progress"});
        let phase = match event {
            AgentEvent::Start => "generating",
            AgentEvent::ToolCallStart { id, name } => {
                self.tools.insert(id.clone(), name.clone());
                row["tool"] = name.as_str().into();
                row["label"] = self.display_name(name).into();
                row["call_id"] = disclose(id, DETAIL_CAP).into();
                "tool_started"
            }
            AgentEvent::ToolCallEnd { id, args } => {
                if let Some(name) = self.tools.get(id) {
                    row["tool"] = name.as_str().into();
                    row["label"] = self.display_name(name).into();
                    row["call_id"] = disclose(id, DETAIL_CAP).into();

                    let preview = self
                        .previews
                        .get(name)
                        .map(|x| x.trim())
                        .filter(|x| !x.is_empty())
                        .and_then(|path| crate::tool_fmt::preview_at(args, path));

                    if let Some(detail) = tool_detail(name, args, preview.as_deref()) {
                        row["detail"] = detail.into();
                    }
                }
                "tool_ran"
            }
            AgentEvent::ToolResult {
                id,
                output,
                is_error,
                ..
            } => {
                if let Some(name) = self.tools.remove(id) {
                    row["label"] = self.display_name(&name).into();
                    row["tool"] = name.into();
                }
                if !id.is_empty() {
                    row["call_id"] = disclose(id, DETAIL_CAP).into();
                }
                if *is_error {
                    row["error"] = true.into();
                }
                let output = disclose_output(output, OUTPUT_CAP);
                if !output.is_empty() {
                    row["output"] = output.into();
                }
                "tool_finished"
            }
            AgentEvent::StreamError { message, .. } => {
                row["detail"] = disclose(message, DETAIL_CAP).into();
                "provider_retry"
            }
            AgentEvent::Notice { message } => {
                row["detail"] = disclose(message, DETAIL_CAP).into();
                "notice"
            }
            AgentEvent::Steered { text, .. } => {
                row["detail"] = disclose(text, DETAIL_CAP).into();
                "steered"
            }
            AgentEvent::Compacted { .. } => "compacted",
            AgentEvent::TurnEnd { usage, .. } => {
                self.usage.accumulate(usage);
                rows.append(&mut self.take_thinking());
                "persisting"
            }
            _ => return rows,
        };
        row["phase"] = phase.into();
        rows.push(row);
        rows
    }

    pub(super) fn take_text(&mut self, done: bool) -> Vec<serde_json::Value> {
        let segment = &mut self.segment;
        if segment.raw.is_empty() {
            return Vec::new();
        }
        let stable = if done {
            segment.raw.len()
        } else {
            segment.raw.rfind('\n').map_or(segment.sent, |i| i + 1)
        };
        let delta = scrub(&segment.raw[segment.sent..stable]);
        let tail = if done {
            String::new()
        } else {
            let open = &segment.raw[stable..];

            let shown = open.rfind(char::is_whitespace).map_or("", |i| &open[..i]);
            scrub(shown)
        };
        if !done && delta.is_empty() && tail == segment.tail {
            return Vec::new();
        }
        let row = serde_json::json!({
            "type": "progress", "phase": "text", "segment": segment.index,
            "delta": delta, "tail": tail, "done": done,
        });
        if done {
            *segment = TextSegment {
                index: segment.index + 1,
                ..TextSegment::default()
            };
        } else {
            segment.sent = stable;
            segment.tail = tail;
            segment.last_emit = Some(Instant::now());
        }
        vec![row]
    }

    fn take_thinking(&mut self) -> Vec<serde_json::Value> {
        let text = std::mem::take(&mut self.thinking);
        if text.trim().is_empty() {
            return Vec::new();
        }
        vec![serde_json::json!({
            "type": "progress", "phase": "thinking", "detail": disclose(&text, DETAIL_CAP)
        })]
    }
}

fn disclose(text: &str, cap: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped = fit_chars(&flat, cap);
    let redaction = redact_for_disclosure(&capped);
    if redaction.has_secret() {
        redaction.into_text()
    } else {
        capped
    }
}

fn disclose_output(text: &str, cap: usize) -> String {
    let look_ahead = cap.saturating_add(256);
    let mut chars = text.chars();
    let prefix = chars.by_ref().take(look_ahead).collect::<String>();
    let source_truncated = chars.next().is_some();
    let redaction = redact_for_disclosure(&prefix);

    let base = if redaction.has_secret() {
        redaction.into_text()
    } else {
        prefix
    };
    if !source_truncated && base.chars().count() <= cap {
        return base;
    }
    let mut capped = fit_chars(&base, cap);
    if !capped.ends_with('…') {
        capped.push('…');
    }
    capped
}

fn tool_detail(name: &str, args: &serde_json::Value, preview: Option<&str>) -> Option<String> {
    let arg = |k: &str| args.get(k).and_then(serde_json::Value::as_str);

    if let Some(text) = preview {
        return Some(disclose(text, DETAIL_CAP));
    }
    match name {
        "bash" | "shell" => arg("command").map(|c| disclose(c, DETAIL_CAP)),
        _ => None,
    }
}
