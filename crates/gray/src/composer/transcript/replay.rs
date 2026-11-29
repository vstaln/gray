use std::collections::{HashMap, HashSet};

use gray_core::{ContentBlock, Message, Role};

pub(crate) const REPLAY_MAX_MESSAGES: usize = 40;
pub(crate) const REPLAY_MIN_ROWS: usize = 60;
pub(crate) const REPLAY_MAX_ROWS: usize = 160;
pub(crate) const PROMPT_HISTORY_CAP: usize = 100;
const ESTIMATED_TOOL_CARD_ROWS: usize = 6;

#[allow(dead_code)]
pub(crate) fn replay_row_budget(term_height: u16) -> usize {
    usize::from(term_height)
        .saturating_mul(2)
        .clamp(REPLAY_MIN_ROWS, REPLAY_MAX_ROWS)
}

#[allow(dead_code)]
pub(crate) fn select_replay_start(
    history: &[Message],
    width: usize,
    row_budget: usize,
    hide_thinking: bool,
) -> usize {
    if history.is_empty() {
        return 0;
    }
    let floor = history.len().saturating_sub(REPLAY_MAX_MESSAGES);
    let mut rows = 0usize;
    let mut start = history.len() - 1;

    for idx in (floor..history.len()).rev() {
        let msg_rows = estimate_message_rows(&history[idx], width, hide_thinking);
        if idx < history.len() - 1 && rows + msg_rows > row_budget && rows > 0 {
            break;
        }
        rows = rows.saturating_add(msg_rows);
        start = idx;
        if rows >= row_budget {
            break;
        }
    }

    start
}

fn estimate_message_rows(msg: &Message, width: usize, hide_thinking: bool) -> usize {
    let w = width.max(10);
    match msg.role {
        Role::User => {
            let mut rows = 0usize;
            let mut text_rows = 0usize;
            for block in &msg.content {
                match block {
                    ContentBlock::ToolResult { .. } => {
                        rows += ESTIMATED_TOOL_CARD_ROWS;
                    }
                    ContentBlock::Text { text } => {
                        if !text.trim().is_empty() && !super::boxes::is_media_stub_text(text) {
                            text_rows += estimate_wrapped_lines(text, w);
                        }
                    }
                    ContentBlock::StructuredInput { .. } => {
                        text_rows += 1;
                    }
                    _ => {}
                }
            }
            if text_rows > 0 && !msg.injected {
                rows += text_rows + 2;
            }
            rows
        }
        Role::Assistant => {
            let prose_w = super::prose_width(w).max(10);
            let mut rows = 0usize;
            for block in &msg.content {
                match block {
                    ContentBlock::Thinking { text, .. } => {
                        if !hide_thinking && !text.trim().is_empty() {
                            rows += estimate_wrapped_lines(text, prose_w) + 1;
                        }
                    }
                    ContentBlock::Text { text } => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() && trimmed != "(empty)" {
                            rows += estimate_wrapped_lines(trimmed, prose_w) + 1;
                        }
                    }
                    ContentBlock::ToolUse { .. } => {}
                    _ => {}
                }
            }
            rows
        }
        Role::System => {
            msg.content
                .iter()
                .filter(|b| matches!(b, ContentBlock::ToolResult { .. }))
                .count()
                * ESTIMATED_TOOL_CARD_ROWS
        }
    }
}

fn estimate_wrapped_lines(text: &str, width: usize) -> usize {
    let w = width.max(1);
    text.lines()
        .map(|line| line.chars().count().max(1).div_ceil(w))
        .sum()
}

#[allow(dead_code)]
pub(crate) fn seed_prior_tool_calls(
    history: &[Message],
    start: usize,
) -> HashMap<String, (String, serde_json::Value)> {
    if start == 0 || start >= history.len() {
        return HashMap::new();
    }
    let needed: HashSet<&str> = history[start..]
        .iter()
        .flat_map(|msg| msg.content.iter())
        .filter_map(|block| match block {
            ContentBlock::ToolResult { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    if needed.is_empty() {
        return HashMap::new();
    }
    let mut map = HashMap::with_capacity(needed.len());
    for msg in &history[..start] {
        if msg.role != Role::Assistant {
            continue;
        }
        for block in &msg.content {
            if let ContentBlock::ToolUse { id, name, args, .. } = block
                && needed.contains(id.as_str())
            {
                map.insert(id.clone(), (name.clone(), args.clone()));
            }
        }
    }
    map
}

#[allow(dead_code)]
pub(crate) fn extract_prompt_history(messages: &[Message]) -> Vec<crate::prompt_history::Entry> {
    let mut entries = Vec::new();
    for msg in messages {
        if msg.role != Role::User || msg.injected {
            continue;
        }
        let mut user_text = String::new();
        for block in &msg.content {
            if let ContentBlock::Text { text } = block
                && !super::boxes::is_media_stub_text(text)
            {
                user_text.push_str(text);
            }
        }
        if user_text.is_empty() {
            continue;
        }
        let (visible, _) = super::split_synthetic_prompt(&user_text);
        if !visible.is_empty() {
            entries.push(crate::prompt_history::Entry {
                text: visible,
                attachments: Vec::new(),
            });
        }
    }
    if entries.len() > PROMPT_HISTORY_CAP {
        let drop_count = entries.len() - PROMPT_HISTORY_CAP;
        entries.drain(..drop_count);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn row_budget_clamps_and_scales() {
        assert_eq!(replay_row_budget(0), REPLAY_MIN_ROWS);
        assert_eq!(replay_row_budget(20), REPLAY_MIN_ROWS);
        assert_eq!(replay_row_budget(30), 60);
        assert_eq!(replay_row_budget(50), 100);
        assert_eq!(replay_row_budget(80), REPLAY_MAX_ROWS);
        assert_eq!(replay_row_budget(200), REPLAY_MAX_ROWS);
    }

    #[test]
    fn select_start_handles_empty_and_short_history() {
        assert_eq!(select_replay_start(&[], 80, 100, false), 0);

        let short = vec![Message::user("hi"), Message::assistant("hello there")];
        assert_eq!(select_replay_start(&short, 80, 100, false), 0);
    }

    #[test]
    fn select_start_stops_at_row_budget_and_caps_messages() {
        // Long messages: each assistant message has 20 lines (+1 gap = 21 rows).
        // With a budget of 50 rows, only the last 2 messages (42 rows) should fit.
        let body = (0..20)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let long_history: Vec<Message> =
            (0..10).map(|_| Message::assistant(body.clone())).collect();
        let start = select_replay_start(&long_history, 80, 50, false);
        assert_eq!(start, 8);

        // Many tiny messages: even with a huge row budget, cap at REPLAY_MAX_MESSAGES (40).
        let many: Vec<Message> = (0..100)
            .map(|i| Message::assistant(format!("msg {i}")))
            .collect();
        let capped_start = select_replay_start(&many, 80, 10_000, false);
        assert_eq!(capped_start, 100 - REPLAY_MAX_MESSAGES);
    }

    #[test]
    fn select_start_always_includes_huge_last_message() {
        let huge = (0..300)
            .map(|i| format!("huge line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let history = vec![
            Message::user("earlier"),
            Message::assistant("ok"),
            Message::assistant(huge),
        ];
        // Even though the last message exceeds the budget of 60 rows, it must be included.
        assert_eq!(select_replay_start(&history, 80, 60, false), 2);
    }

    #[test]
    fn select_start_counts_thinking_only_when_visible() {
        let long_thinking = (0..40)
            .map(|i| format!("thought {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let make_msg = || {
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Thinking {
                        text: long_thinking.clone(),
                        encrypted_content: None,
                        item_id: None,
                        model: None,
                    },
                    ContentBlock::text("short reply"),
                ],
            )
        };
        let history = vec![make_msg(), make_msg(), make_msg()];

        // Visible thinking: each message is ~43 rows; budget 60 fits only the last message.
        let start_visible = select_replay_start(&history, 80, 60, false);
        // Hidden thinking: each message is ~2 rows; budget 60 fits all 3 messages.
        let start_hidden = select_replay_start(&history, 80, 60, true);

        assert_eq!(start_visible, 2);
        assert_eq!(start_hidden, 0);
    }

    #[test]
    fn seed_prior_tool_calls_only_includes_referenced_ids() {
        let history = vec![
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::tool_use("call_old", "read", json!({"path": "old.rs"})),
                    ContentBlock::tool_use("call_needed", "edit", json!({"path": "new.rs"})),
                ],
            ),
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    id: "call_old".to_string(),
                    content: "old output".to_string(),
                    is_error: false,
                }],
            ),
            // Replay starts at index 2.
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    id: "call_needed".to_string(),
                    content: "new output".to_string(),
                    is_error: false,
                }],
            ),
        ];

        let seeded = seed_prior_tool_calls(&history, 2);
        assert_eq!(seeded.len(), 1);
        assert_eq!(
            seeded.get("call_needed"),
            Some(&("edit".to_string(), json!({"path": "new.rs"})))
        );
        assert!(!seeded.contains_key("call_old"));

        // Edge cases: start == 0 or start >= len returns empty map.
        assert!(seed_prior_tool_calls(&history, 0).is_empty());
        assert!(seed_prior_tool_calls(&history, history.len()).is_empty());
    }

    #[test]
    fn extract_prompt_history_preserves_earlier_prompts_up_to_cap() {
        let mut messages = Vec::new();
        for i in 0..120 {
            messages.push(Message::user(format!("prompt {i}")));
            messages.push(Message::user_injected(format!("injected {i}")));
            messages.push(Message::assistant(format!("reply {i}")));
        }
        // Add a user message with a media stub and synthetic notice that should be filtered/stripped.
        messages.push(Message::new(
            Role::User,
            vec![
                ContentBlock::text(
                    "[image elided from context (image/png). Saved to /tmp/a.png; read it to re-view]",
                ),
                ContentBlock::text("real prompt\n[Context update]\nhidden notice"),
            ],
        ));
        // Add a user message whose only text is a media stub (should be skipped).
        messages.push(Message::new(
            Role::User,
            vec![ContentBlock::text(
                "[image elided from context (image/png). Saved to /tmp/b.png; read it to re-view]",
            )],
        ));

        let entries = extract_prompt_history(&messages);
        assert_eq!(entries.len(), PROMPT_HISTORY_CAP);
        // 120 prompts + 1 real prompt = 121 total; keeping last 100 drops 0..21.
        assert_eq!(entries.first().unwrap().text, "prompt 21");
        assert_eq!(entries.last().unwrap().text, "real prompt");
        assert!(entries.iter().all(|e| e.attachments.is_empty()));
        assert!(entries.iter().all(|e| !e.text.contains("injected")));
    }
}
