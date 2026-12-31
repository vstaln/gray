use super::*;

type PulledMedia<'a> = Vec<Vec<(usize, &'a gray_core::message::ContentBlock)>>;

pub(super) fn scrub_media_for_frame(messages: &[Message]) -> (Vec<Message>, PulledMedia<'_>) {
    let mut pulled_all = Vec::with_capacity(messages.len());
    let wire = messages
        .iter()
        .map(|m| {
            let mut pulled = Vec::new();
            let content = m
                .content
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    if matches!(
                        b,
                        gray_core::message::ContentBlock::Image { .. }
                            | gray_core::message::ContentBlock::Media { .. }
                    ) {
                        pulled.push((i, b));
                        gray_core::message::ContentBlock::Text {
                            text: "[media omitted from context/build payload]".to_string(),
                        }
                    } else {
                        b.clone()
                    }
                })
                .collect();
            pulled_all.push(pulled);
            Message {
                role: m.role,
                content,
                injected: m.injected,
            }
        })
        .collect();
    (wire, pulled_all)
}

pub(super) fn restore_media(
    mut msgs: Vec<Message>,
    media: &[Vec<(usize, &gray_core::message::ContentBlock)>],
) -> Vec<Message> {
    if msgs.len() != media.len() {
        return msgs;
    }
    for (m, pulled) in msgs.iter_mut().zip(media.iter()) {
        for &(idx, block) in pulled {
            let pos = idx.min(m.content.len());
            if matches!(
                m.content.get(pos),
                Some(gray_core::message::ContentBlock::Text { .. })
            ) {
                m.content[pos] = block.clone();
            } else {
                m.content.insert(pos, block.clone());
            }
        }
    }
    msgs
}

const MIN_STUB_BYTES: usize = 256;

pub(super) fn context_frame_floor(messages: &[Message]) -> usize {
    let mut total = 64usize;
    for m in messages {
        total += 64;
        for b in &m.content {
            total += match b {
                gray_core::message::ContentBlock::Text { text } => {
                    text.len().min(MIN_STUB_BYTES + 64)
                }
                gray_core::message::ContentBlock::ToolResult { content, .. } => {
                    content.len().min(MIN_STUB_BYTES + 64)
                }
                gray_core::message::ContentBlock::ToolUse { args, .. } => {
                    serialized_len(args).min(MIN_STUB_BYTES + 64)
                }
                thinking @ gray_core::message::ContentBlock::Thinking { .. } => {
                    serialized_len(thinking).min(MIN_STUB_BYTES + 64)
                }
                _ => 128,
            };
        }
    }
    total
}

pub(super) fn serialized_len<T: serde::Serialize + ?Sized>(v: &T) -> usize {
    serde_json::to_string(v).map(|s| s.len()).unwrap_or(0)
}

fn largest_scrubbable(wire: &[Message]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for (mi, m) in wire.iter().enumerate() {
        for (bi, b) in m.content.iter().enumerate() {
            let size = match b {
                gray_core::message::ContentBlock::Text { text } => text.len(),
                gray_core::message::ContentBlock::ToolResult { content, .. } => content.len(),
                gray_core::message::ContentBlock::ToolUse { args, .. } => serialized_len(args),
                thinking @ gray_core::message::ContentBlock::Thinking { .. } => {
                    serialized_len(thinking)
                }
                _ => 0,
            };
            if size >= MIN_STUB_BYTES && best.is_none_or(|(.., n)| size > n) {
                best = Some((mi, bi, size));
            }
        }
    }
    best.map(|(mi, bi, _)| (mi, bi))
}

#[allow(clippy::type_complexity)]
pub(super) fn scrub_text_for_frame(
    wire: &mut Vec<Message>,
    session: &Value,
) -> (
    Vec<Vec<(usize, gray_core::message::ContentBlock, String)>>,
    usize,
) {
    let mut pulled: Vec<Vec<(usize, gray_core::message::ContentBlock, String)>> =
        wire.iter().map(|_| Vec::new()).collect();
    let mut frame_len = serialized_len(&json!({"messages": &*wire, "session": session}));

    while frame_len + 128 > MAX_FRAME {
        let Some((mi, bi)) = largest_scrubbable(wire) else {
            break;
        };
        let original = wire[mi].content[bi].clone();
        let stub = format!(
            "[{} bytes elided — context/build frame cap]",
            serialized_len(&original)
        );
        let stub_block = gray_core::message::ContentBlock::Text { text: stub.clone() };
        let saved = serialized_len(&original).saturating_sub(serialized_len(&stub_block));
        wire[mi].content[bi] = stub_block;
        pulled[mi].push((bi, original, stub));
        frame_len = frame_len.saturating_sub(saved);
    }
    (pulled, frame_len)
}

pub(super) fn restore_text(
    mut msgs: Vec<Message>,
    pulled: &[Vec<(usize, gray_core::message::ContentBlock, String)>],
) -> Vec<Message> {
    if msgs.len() != pulled.len() {
        return msgs;
    }
    for (m, stubs) in msgs.iter_mut().zip(pulled.iter()) {
        for (idx, original, stub) in stubs {
            if let Some(gray_core::message::ContentBlock::Text { text }) = m.content.get(*idx)
                && text == stub
            {
                m.content[*idx] = original.clone();
            }
        }
    }
    msgs
}
