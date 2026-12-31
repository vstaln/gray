use super::*;

const MAX_TURN_RETRIES: u8 = 8;

const MAX_STREAM_STALL_RETRIES: u8 = 2;

const STALL_HINTS: [&str; 3] = ["stream stalled", "request idle", "sent nothing"];

pub(super) fn retries_allowed(e: &ProviderError) -> u8 {
    match silent_stall(e) {
        true => MAX_STREAM_STALL_RETRIES,
        false => MAX_TURN_RETRIES,
    }
}

pub(super) fn silent_stall(e: &ProviderError) -> bool {
    matches!(e.class(), ProviderError::Stream(m) if STALL_HINTS.iter().any(|h| m.contains(h)))
}

const MAX_TURN_RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

pub(super) fn retry_budget() -> std::time::Duration {
    std::time::Duration::from_secs(60)
}

pub(super) fn waits_out_rate_limit(detail: &str) -> bool {
    detail.starts_with("rate limited")
        && !crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn retry_give_up(
    detail: &str,
    retries: u8,
    waited: Option<std::time::Duration>,
) -> CoreError {
    let span = waited
        .map(|d| format!(" over ~{}s", d.as_secs()))
        .unwrap_or_default();
    CoreError::Provider(format!(
        "still failing after {retries} retries{span}: {detail} — try again, check the endpoint, or /models to switch provider"
    ))
}

const QUOTA_WINDOW_HINTS: [&str; 8] = [
    "quota",
    "usage limit",
    "session limit",
    "resets in ~",
    "insufficient balance",
    "insufficient credits",
    "5-hour limit",
    "hour limit",
];

fn quota_flavored(e: &ProviderError) -> bool {
    let msg = match e.class() {
        ProviderError::Auth(msg) | ProviderError::Quota { message: msg, .. } => msg,
        _ => return false,
    };
    if e.detail().is_some_and(|d| d.status == Some(429)) {
        return true;
    }
    let lower = msg.to_lowercase();
    QUOTA_WINDOW_HINTS.iter().any(|h| lower.contains(h))
}

const HOPELESS_HINTS: [&str; 8] = [
    "weekly usage",
    "weekly quota",
    "monthly usage",
    "monthly quota",
    "subscription sharing usage limit",
    "content policy",
    "provider refusal",
    "usage polic",
];

fn hopeless(e: &ProviderError) -> bool {
    let lower = e.to_string().to_lowercase();
    HOPELESS_HINTS.iter().any(|h| lower.contains(h))
}

const ACTION_LIMIT_HINTS: [&str; 6] = [
    "connect a provider",
    "subscribe",
    "switch models",
    "upgrade your plan",
    "add credits",
    "top up",
];

fn action_limit(e: &ProviderError) -> bool {
    let lower = e.to_string().to_lowercase();
    ACTION_LIMIT_HINTS.iter().any(|h| lower.contains(h))
}

const ROUTING_FLAVOR_HINTS: [&str; 5] = [
    "not a chat model",
    "does not exist",
    "no such model",
    "model not found",
    "unsupported model",
];

fn routing_flavored(e: &ProviderError) -> bool {
    let ProviderError::BadRequest(msg) = e.class() else {
        return false;
    };
    let lower = msg.to_lowercase();
    ROUTING_FLAVOR_HINTS.iter().any(|h| lower.contains(h))
}

fn reset_hint_from_text(msg: &str) -> Option<std::time::Duration> {
    let lower = msg.to_lowercase();
    let Some(rest) = lower.split_once("resets in ~").map(|(_, rest)| rest) else {
        return reset_clock_wait(&lower);
    };
    let mut rest = rest;
    let mut total = None;
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(n) = rest[..digits].parse::<u64>() else {
            break;
        };
        rest = &rest[digits..];
        let each = match rest.as_bytes().first() {
            Some(b'd') => 86400,
            Some(b'h') => 3600,
            Some(b's') => 1,
            _ => 60,
        };
        total = Some(total.unwrap_or(0) + n * each);
        rest = rest
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .trim_start();
    }
    total.map(std::time::Duration::from_secs)
}

const QUOTA_CLOCK_FALLBACK: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn parse_clock_reset(text: &str) -> Option<(u64, Option<String>)> {
    let rest = text.get(text.find("resets ")? + "resets ".len()..)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let hour: u64 = rest.get(..digits)?.parse().ok()?;
    let mut rest = rest.get(digits..)?;
    let mut minute = 0;
    if let Some(after) = rest.strip_prefix(':') {
        minute = after.get(..2)?.parse().ok()?;
        rest = after.get(2..)?;
    }
    let hour = if let Some(after) = rest.strip_prefix("am") {
        rest = after;
        hour % 12
    } else {
        rest = rest.strip_prefix("pm")?;
        hour % 12 + 12
    };
    if minute > 59 {
        return None;
    }
    let tz = rest
        .trim_start()
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .map(|(tz, _)| tz.trim().to_string())
        .filter(|tz| !tz.is_empty());
    Some((hour * 60 + minute, tz))
}

fn machine_zone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':').trim();
        if !tz.is_empty() {
            return Some(tz.to_string());
        }
    }
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let path = link.to_string_lossy().into_owned();
    Some(path.split("zoneinfo/").nth(1).unwrap_or(&path).to_string())
}

fn local_clock_minutes(tz: Option<&str>) -> Option<u64> {
    let mut date = std::process::Command::new("date");
    date.arg("+%H:%M");
    if let Some(tz) = tz
        && !machine_zone().is_some_and(|zone| zone.eq_ignore_ascii_case(tz))
    {
        if tz.contains("..")
            || !std::path::Path::new("/usr/share/zoneinfo")
                .join(tz)
                .is_file()
        {
            return None;
        }
        date.env("TZ", tz);
    }
    let out = date.output().ok()?;
    let clock = String::from_utf8(out.stdout).ok()?;
    let (hour, minute) = clock.trim().split_once(':')?;
    Some(hour.parse::<u64>().ok()? % 24 * 60 + minute.parse::<u64>().ok()? % 60)
}

fn reset_clock_wait(text: &str) -> Option<std::time::Duration> {
    let lower = text.to_lowercase();
    let (target, tz) = parse_clock_reset(&lower)?;
    let Some(now) = local_clock_minutes(tz.as_deref()) else {
        return Some(QUOTA_CLOCK_FALLBACK);
    };
    Some(std::time::Duration::from_secs(
        (target + 1440 - now) % 1440 * 60,
    ))
}

pub(super) fn terminal_error(e: ProviderError, retries: u8) -> CoreError {
    if matches!(
        e.class(),
        ProviderError::Quota {
            resets_in: Some(_),
            ..
        }
    ) {
        return e;
    }
    if retries >= MAX_TURN_RETRIES {
        return retry_give_up(&e.to_string(), retries, None);
    }
    match reset_clock_wait(&e.to_string()) {
        Some(resets_in) => CoreError::Quota {
            message: e.to_string(),
            resets_in: Some(resets_in),
        },
        None => e,
    }
}

pub(super) fn provider_reset_hint(e: &ProviderError) -> Option<std::time::Duration> {
    if let ProviderError::Quota {
        resets_in: Some(wait),
        ..
    } = e.class()
    {
        return Some(*wait);
    }
    if let Some(d) = e.detail() {
        if let Some(hint) = d.retry_after() {
            return Some(hint);
        }
        if let Some(hint) = d.vendor_message.as_deref().and_then(reset_hint_from_text) {
            return Some(hint);
        }
    }
    reset_hint_from_text(&e.to_string())
}

pub(super) fn turn_retry_detail(e: &ProviderError, attempt: u8, already_shown: bool) -> String {
    let what = if already_shown {
        "same error".to_string()
    } else {
        e.to_string()
    };
    let mut detail = format!("{what} · retry {attempt}/{}", retries_allowed(e));
    if attempt >= MAX_STREAM_STALL_RETRIES && silent_stall(e) {
        detail
            .push_str(" — the provider accepted the request but sends nothing; try another model");
    }
    detail.chars().take(300).collect()
}

pub(super) fn turn_retry_wait(
    e: &ProviderError,
    attempt: u8,
    retry_quota: bool,
) -> Option<std::time::Duration> {
    if !retry_quota && (matches!(e.class(), ProviderError::Quota { .. }) || quota_flavored(e)) {
        return None;
    }
    if attempt >= MAX_TURN_RETRIES {
        return None;
    }
    if silent_stall(e) && attempt >= MAX_STREAM_STALL_RETRIES {
        return None;
    }
    if matches!(e.class(), ProviderError::Quota { .. })
        && crate::agent::FALLBACK_READY.load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    let long_quota = matches!(
        e.class(),
        ProviderError::Quota { resets_in: Some(wait), .. } if *wait > retry_budget()
    );
    if long_quota && crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    if reset_clock_wait(&e.to_string()).is_some_and(|wait| wait > retry_budget()) {
        return None;
    }
    let hint = provider_reset_hint(e);
    if hint.is_none()
        && quota_flavored(e)
        && action_limit(e)
        && crate::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    if hint.is_none() && hopeless(e) {
        return None;
    }
    if hint.is_some_and(|h| h > MAX_TURN_RETRY_WAIT) {
        return None;
    }
    if !e.retryable() && !quota_flavored(e) && !routing_flavored(e) {
        return None;
    }
    let backoff = std::time::Duration::from_secs(3).saturating_mul(1u32 << attempt.min(10));
    Some(hint.map_or(backoff, |h| h.max(backoff)))
}
