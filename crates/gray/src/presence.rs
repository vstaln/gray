use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static RETURNED: Mutex<Option<u64>> = Mutex::new(None);
static LAST_ACTIVE: Mutex<Option<Instant>> = Mutex::new(None);
static TURN_GEN: AtomicU64 = AtomicU64::new(1);
static RETURN_GEN: AtomicU64 = AtomicU64::new(0);
static RECAP_SHOWN_GEN: AtomicU64 = AtomicU64::new(0);

pub(crate) fn activity() {
    *LAST_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

pub(crate) fn turn_started() {
    TURN_GEN.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn mark_recap_shown() {
    RECAP_SHOWN_GEN.store(TURN_GEN.load(Ordering::Relaxed), Ordering::Relaxed);
}

pub(crate) fn recap_fresh() -> bool {
    let turn = TURN_GEN.load(Ordering::Relaxed);
    !crate::repl::TURN_IN_FLIGHT.load(Ordering::Relaxed)
        && turn == RETURN_GEN.load(Ordering::Relaxed)
        && RECAP_SHOWN_GEN.load(Ordering::Relaxed) != turn
}

pub(crate) fn focus(gained: bool, turn_running: bool) {
    gray_core::agent::TERMINAL_FOCUSED.store(gained, Ordering::Relaxed);
    if !gained || turn_running {
        return;
    }
    if let Some(t) = LAST_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(Instant::now())
    {
        *RETURNED.lock().unwrap_or_else(|e| e.into_inner()) = Some(t.elapsed().as_secs());
        crate::host::request_wake();
    }
}

pub(crate) fn returned(away_secs: u64) {
    *RETURNED.lock().unwrap_or_else(|e| e.into_inner()) = Some(away_secs);
}

pub(crate) fn announce_return(agent: Option<&gray_core::agent::Agent>) {
    let Some(away_secs) = take_return() else {
        return;
    };
    let Some(agent) = agent else { return };
    let hooks = agent.hooks().to_vec();
    tokio::spawn(async move {
        for h in hooks {
            h.user_return(away_secs).await;
        }
    });
}

fn take_return() -> Option<u64> {
    let secs = RETURNED.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    RETURN_GEN.store(TURN_GEN.load(Ordering::Relaxed), Ordering::Relaxed);
    Some(secs)
}
