use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct CronCard {
    pub name: String,
    pub body: String,
    pub failed: bool,
    pub reminder: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionDelivery {
    pub card: String,
    pub prompt: String,
    pub cron: Option<CronCard>,
    pub spec: Option<gray_core::agent::CardSpec>,
}

pub const SESSION_PLATFORM: &str = "repl";

pub(crate) fn session_inbox(home: &std::path::Path, session: &str) -> Option<PathBuf> {
    let safe = !session.is_empty()
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| home.join("cron").join("inbox").join(session))
}

pub(crate) fn write_entry(dir: &std::path::Path, body: &str) -> anyhow::Result<()> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let name = format!("{stamp:020}-{}.json", uuid::Uuid::new_v4());
    crate::util::write_private(dir, &name, body)
}

fn stop_file(session: &str) -> Option<PathBuf> {
    let home = crate::setup::gray_home().ok()?;
    Some(session_inbox(&home, session)?.join(".stop"))
}

pub struct StopWatch(tokio::task::JoinHandle<()>);

impl Drop for StopWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn watch_stop(session: &str, cancel: tokio_util::sync::CancellationToken) -> Option<StopWatch> {
    let asked = stop_file(session)?;
    let _ = std::fs::remove_file(&asked);
    Some(StopWatch(tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if std::fs::remove_file(&asked).is_ok() {
                crate::stdio::mark_turn_interrupted();
                return cancel.cancel();
            }
        }
    })))
}

pub fn session_inbox_pending(home: &std::path::Path, session: &str) -> bool {
    session_inbox(home, session)
        .and_then(|d| std::fs::read_dir(d).ok())
        .is_some_and(|mut it| {
            it.any(|e| {
                let Ok(e) = e else { return false };
                if e.file_name().to_string_lossy().starts_with('.') {
                    return false;
                }

                !std::fs::read_to_string(e.path()).is_ok_and(|t| crate::session_send::is_held(&t))
            })
        })
}

pub fn drain_session_inbox(home: &std::path::Path, session: &str) -> Vec<SessionDelivery> {
    let Some(dir) = session_inbox(home, session) else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let text = std::fs::read_to_string(&path);

        if text
            .as_deref()
            .is_ok_and(crate::session_send::is_send_entry)
        {
            continue;
        }
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("cron inbox: cannot remove {}: {e}", path.display());
            continue;
        }
        let parsed = text
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| {
                let field = |k: &str| v.get(k)?.as_str().map(str::to_string);
                let cron = field("name").map(|name| CronCard {
                    name,
                    body: field("body").unwrap_or_default(),
                    failed: field("status").as_deref() == Some("failed"),
                    reminder: v.get("reminder").and_then(|r| r.as_bool()).unwrap_or(false),
                    elapsed_ms: v.get("elapsed_ms").and_then(|e| e.as_u64()).unwrap_or(0),
                });
                let card = field("card")?;
                let spec: Option<gray_core::agent::CardSpec> = v
                    .get("spec")
                    .and_then(|c| serde_json::from_value(c.clone()).ok());
                let shown = spec.as_ref().map(crate::repl::notice::spec_card_plain);
                let prompt = crate::composer::transcript::wake_prompt(
                    shown.as_deref().unwrap_or(&card),
                    field("prompt")?,
                );
                Some(SessionDelivery {
                    card,
                    prompt,
                    cron,
                    spec,
                })
            });
        match parsed {
            Some(entry) => out.push(entry),
            None => log::warn!("cron inbox: dropped unreadable {}", path.display()),
        }
    }
    out
}
