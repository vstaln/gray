use std::time::{Duration, Instant};

const READABLE: Duration = Duration::from_secs(1);

type Words = (String, String);

/// Keeps the line that says what a turn is doing up long enough to read.
///
/// A step that ends within a second still gets its second. Steps that come and
/// go meanwhile are skipped, so the line never falls behind. The words for the
/// gaps between steps show only once a gap has lasted.
#[derive(Default)]
pub struct Steady {
    shown: Words,
    since: Option<Instant>,
    live: Words,
    heard: Option<Instant>,
}

impl Steady {
    pub fn show(&mut self, live: Words, now: Instant) -> Words {
        if self.live != live || self.heard.is_none() {
            self.live = live;
            self.heard = Some(now);
        }
        let long = |at: Option<Instant>| at.is_some_and(|at| now.duration_since(at) >= READABLE);
        let gap = matches!(self.live.0.as_str(), "Working" | "Thinking");
        match self.since {
            None if gap => self.live.clone(),
            Some(_) if self.live == self.shown || !long(self.since) => self.shown.clone(),
            Some(_) if gap && !long(self.heard) => self.shown.clone(),
            _ => {
                self.shown = self.live.clone();
                self.since = Some(now);
                self.shown.clone()
            }
        }
    }

    pub fn since(&self) -> Option<Instant> {
        self.since
    }
}
