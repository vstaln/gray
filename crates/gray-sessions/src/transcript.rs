pub const BG_NOTICE_MARKER: &str = "[Background task notification]";

pub const CRON_DELIVERY_MARKER: &str = "[Cron delivery: ";

pub const WAKE_MARKER: &str = "[Wake] ";

pub const CONTEXT_UPDATE_MARKER: &str = "[Context update]";

pub const SUBAGENT_DONE_MARKER: &str = "Subagent finished";

pub const MONITOR_OPEN: &str = "<monitor-event ";

pub fn is_media_stub_text(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('[') && t.ends_with(']') && t.contains(" elided from context (")
}
