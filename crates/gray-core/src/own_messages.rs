use crate::agent_compact::estimate_message_tokens;
use crate::message::{ContentBlock, Message, Role};

pub(crate) const OWN_MESSAGES_TOKEN_BUDGET: usize = 20_000;

pub(crate) const OWN_MESSAGE_MAX_TOKENS: usize = 4_000;

const WINDOW_DIVISOR: usize = 10;

const HEADER: &str = "The user's own messages from the part of the conversation that the summary below replaces, oldest first, in their words. The summary says which are already done. An instruction still holds unless a later message changed it. A very long message is cut in the middle, and the oldest may be missing.";

const OPEN: &str = "<message>\n";

const CLOSE: &str = "\n</message>";

const AUTOMATED_PREFIXES: &[&str] = &[
    "[Background task notification]",
    "[Background jobs still running]",
    "[Context update]",
    "[Cron delivery: ",
    "[Harness note]",
    "Subagent finished",
    "<monitor-event ",
    "<system-reminder>",
    "Your usage limit has reset. Continue the task",
    "Continue where you left off.",
];

const RELAYED_PREFIX: &str = "↳ from ";

const RELAYED_BY_THE_USER: &str = "↳ from Gray window";

const WAKE_PREFIX: &str = "[Wake] ";

pub(crate) fn budget(
    keep: Option<usize>,
    context_window: Option<usize>,
    ceiling: Option<usize>,
) -> usize {
    if keep == Some(0) {
        return 0;
    }
    [context_window, ceiling]
        .into_iter()
        .flatten()
        .map(|limit| limit / WINDOW_DIVISOR)
        .fold(OWN_MESSAGES_TOKEN_BUDGET, usize::min)
}

pub(crate) fn is_own(m: &Message) -> bool {
    m.role == Role::User
        && !m.injected
        && !m
            .content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolResult { .. }))
        && !is_automated(&crate::records::text_of(m))
}

fn is_automated(text: &str) -> bool {
    let head = text.trim_start();
    AUTOMATED_PREFIXES.iter().any(|p| head.starts_with(p))
        || (head.starts_with(RELAYED_PREFIX) && !head.starts_with(RELAYED_BY_THE_USER))
        || text.lines().any(|l| l.starts_with(WAKE_PREFIX))
}

pub(crate) fn is_carrier(m: &Message) -> bool {
    m.injected && matches!(m.content.first(), Some(ContentBlock::Text { text }) if text == HEADER)
}

fn carried(m: &Message) -> impl Iterator<Item = String> + '_ {
    m.content.iter().filter_map(|b| match b {
        ContentBlock::Text { text } => {
            Some(text.strip_prefix(OPEN)?.strip_suffix(CLOSE)?.to_string())
        }
        _ => None,
    })
}

fn words(m: &Message) -> Option<String> {
    let mut plain = m.clone();
    crate::compact::stub_media(std::slice::from_mut(&mut plain), 0);
    let text = crate::records::text_of(&plain);
    (!text.trim().is_empty()).then_some(text)
}

pub(crate) fn carry(
    messages: &[Message],
    cut: usize,
    tail: &[Message],
    anchored: bool,
    budget: usize,
) -> Option<Message> {
    let mut all: Vec<String> = messages
        .iter()
        .filter(|m| is_carrier(m))
        .flat_map(carried)
        .collect();
    all.extend(
        messages[..cut]
            .iter()
            .skip(usize::from(anchored))
            .filter(|m| is_own(m) && !tail.contains(m))
            .filter_map(words),
    );
    let found = all.len();
    let mut left = budget;
    let mut kept = Vec::new();
    for text in all.iter().rev() {
        let text = crate::compact::truncate_text_to_budget(text, OWN_MESSAGE_MAX_TOKENS);
        let block = format!("{OPEN}{text}{CLOSE}");
        let Some(rest) = left.checked_sub(block.len().div_ceil(4)) else {
            break;
        };
        left = rest;
        kept.push(ContentBlock::text(block));
    }
    if kept.is_empty() {
        return None;
    }
    let count = kept.len();
    kept.push(ContentBlock::text(HEADER));
    kept.reverse();
    let mut message = Message::user_injected(String::new());
    message.content = kept;
    log::info!(
        target: "gray_agent",
        "compaction: own messages kept={count} of={found} tokens={}",
        estimate_message_tokens(&message)
    );
    Some(message)
}
