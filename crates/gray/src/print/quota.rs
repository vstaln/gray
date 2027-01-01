use super::*;

pub(super) const MAX_QUOTA_RESUMES: u8 = 2;

pub(super) const QUOTA_MARGIN: Duration = Duration::from_secs(30);

pub(super) const QUOTA_PROBE_FIRST: Duration = Duration::from_secs(30);

pub(super) const QUOTA_PROBE_EVERY: Duration = Duration::from_secs(15 * 60);

pub(super) const MAX_QUOTA_PROBES: u16 = 1000;

const ACCOUNT_CHECK_EVERY: Duration = Duration::from_secs(15);

const EARLY_RESUME_GAP: Duration = Duration::from_secs(10 * 60);

pub(super) async fn account_freed(provider: &str, last: Option<std::time::Instant>) {
    let mut were_out = false;
    loop {
        tokio::time::sleep(ACCOUNT_CHECK_EVERY).await;
        let id = provider.to_string();
        let free = tokio::task::spawn_blocking(move || crate::setup::accounts::any_free(&id)).await;
        match free {
            Ok(Some(true))
                if were_out || last.is_none_or(|at| at.elapsed() >= EARLY_RESUME_GAP) =>
            {
                return;
            }
            Ok(Some(true)) => {}
            Ok(Some(false)) => were_out = true,
            _ => std::future::pending().await,
        }
    }
}

pub(super) const MAX_EMPTY_REPLIES: u8 = 2;

pub(super) const EMPTY_REPLY_NUDGE: &str =
    "Your last reply was empty. Continue the task, or answer in text if it is finished.";

pub(super) const CONTINUE_AFTER_QUOTA: &str =
    "You can continue now. Pick up the task where you left off.";

pub(super) fn quota_resume_wait(error: &anyhow::Error) -> Option<Duration> {
    let core = error.downcast_ref::<gray_core::error::CoreError>()?;
    match core.class() {
        gray_core::error::CoreError::Quota {
            resets_in: Some(wait),
            ..
        } => Some(*wait),
        _ => None,
    }
}

pub(super) fn is_free_limit(error: &anyhow::Error) -> bool {
    let core = error.downcast_ref::<gray_core::error::CoreError>();
    matches!(
        core.map(|e| e.class()),
        Some(gray_core::error::CoreError::Quota { message, .. })
            if crate::usage_cache::is_free_limit(message)
    )
}

pub(super) fn ends_with_text(messages: &[Message]) -> bool {
    messages.last().is_some_and(|m| {
        m.role == gray_core::message::Role::Assistant && !m.text_content().trim().is_empty()
    })
}

pub(super) fn is_empty_reply(error: &anyhow::Error) -> bool {
    error.chain().any(|e| {
        matches!(
            e.downcast_ref::<gray_core::error::CoreError>(),
            Some(gray_core::error::CoreError::Provider(why))
                if why.starts_with(gray_core::error::EMPTY_REPLY)
        )
    })
}

pub(super) fn is_cancelled(error: &anyhow::Error) -> bool {
    error.chain().any(|e| {
        e.downcast_ref::<gray_core::error::CoreError>()
            .is_some_and(|e| matches!(e.class(), gray_core::error::CoreError::Cancelled))
    })
}

pub(super) fn observe_quota(provider: &str, error: &anyhow::Error) {
    let Some(core) = error.downcast_ref::<gray_core::error::CoreError>() else {
        return;
    };
    if let gray_core::error::CoreError::Quota { message, resets_in } = core.class() {
        crate::usage_cache::note_quota(provider, message, *resets_in);
    }
}

pub(super) fn quota_span(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, secs % 3600 / 60)
    } else {
        format!("{}m", secs.div_ceil(60))
    }
}

pub(super) fn quota_row(
    phase: &str,
    when: &str,
    resume_at: u64,
    session: &str,
    turn: Option<&str>,
) -> serde_json::Value {
    let mut row = serde_json::json!({
        "protocol": 1,
        "type": "progress",
        "phase": phase,
        "session_id": session,
        "resume_at": resume_at,
        "detail": when,
    });
    if let Some(turn) = turn {
        row["turn_id"] = turn.into();
    }
    row
}
