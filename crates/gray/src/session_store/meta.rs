use super::*;

pub(super) fn carry_key(m: &Message) -> Option<String> {
    let id = m.content.iter().find_map(|b| match b {
        ContentBlock::ToolUse { id, .. } | ContentBlock::ToolResult { id, .. } => Some(id),
        _ => None,
    });
    match id {
        Some(id) => Some(format!("{:?}:{id}", m.role)),
        None => {
            let mut plain = m.clone();
            plain.content.retain(|b| match b {
                ContentBlock::Image { .. } | ContentBlock::Media { .. } => false,
                ContentBlock::Text { text } => {
                    !crate::composer::transcript::is_media_stub_text(text)
                }
                _ => true,
            });
            serde_json::to_string(&plain).ok()
        }
    }
}

pub(super) fn carried_meta(
    text: &str,
) -> std::collections::HashMap<String, std::collections::VecDeque<CarriedMeta>> {
    let entries: Vec<SessionEntry> = text
        .lines()
        .skip(1)
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let start = entries
        .iter()
        .rposition(|e| e.compaction_boundary)
        .map_or(0, |i| i + 1);
    let mut map: std::collections::HashMap<_, std::collections::VecDeque<_>> = Default::default();
    for e in &entries[start..] {
        if let Some(k) = carry_key(&e.message) {
            map.entry(k).or_default().push_back((
                e.timestamp,
                e.usage,
                e.duration_ms,
                e.context_tokens,
            ));
        }
    }
    map
}

impl SessionMeta {
    pub fn new(
        id: SessionId,
        timestamp: u64,
        cwd: impl Into<PathBuf>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            id,
            timestamp,
            cwd: cwd.into(),
            model: model.into(),
            origin: None,
        }
    }

    pub fn with_origin(mut self, origin: Option<String>) -> Self {
        self.origin = origin;
        self
    }
}
