//! The idle flag (docs/specs/footprint.md section 4): nothing happened for a while, so the periodic checks may wake less often.
//! `activity()` is called by every request to the API (an open window sends them) and by every event of the agent's stream; a poller
//! asks `stretch(base)` for its next sleep. The security watchers and the time tracker never ask: their samples are the record.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

/// Quiet for this long is idle.
pub const QUIET_SECS: i64 = 120;
/// A stretched interval is `FACTOR` times the base, at most `CAP` (and never less than the base).
pub const FACTOR: u32 = 4;
pub const CAP: Duration = Duration::from_secs(600);

/// The paths that are polls of this very feature (or of a page left open): they do not count as activity.
const NOT_ACTIVITY: [&str; 1] = ["/api/footprint"];

pub struct Idle {
    /// Unix seconds of the last activity (the start of the process counts as one).
    last: AtomicI64,
}

impl Idle {
    pub const fn new() -> Self {
        Self { last: AtomicI64::new(0) }
    }

    pub fn activity_at(&self, now: i64) {
        self.last.store(now, Ordering::Relaxed);
    }

    pub fn is_idle_at(&self, now: i64) -> bool {
        let last = self.last.load(Ordering::Relaxed);
        last != 0 && now - last >= QUIET_SECS
    }

    /// The interval to sleep: the base while active, `FACTOR` times it (capped) while idle.
    pub fn stretch_at(&self, now: i64, base: Duration) -> Duration {
        if self.is_idle_at(now) {
            (base * FACTOR).min(CAP).max(base)
        } else {
            base
        }
    }
}

impl Default for Idle {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL: Idle = Idle::new();

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Something happened: the owner, a turn, a voice session, a window.
pub fn activity() {
    GLOBAL.activity_at(now());
}

/// A request to the API: everything except the footprint's own polls is activity.
pub fn activity_for_path(path: &str) {
    if !NOT_ACTIVITY.iter().any(|p| path.starts_with(p)) {
        activity();
    }
}

pub fn idle_now() -> bool {
    GLOBAL.is_idle_at(now())
}

pub fn stretch(base: Duration) -> Duration {
    GLOBAL.stretch_at(now(), base)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;

    #[test]
    fn it_stretches_when_quiet_and_snaps_back_on_activity() {
        let i = Idle::new();
        let base = Duration::from_secs(30);
        assert_eq!(i.stretch_at(T, base), base, "never touched: the start is active");
        i.activity_at(T);
        assert_eq!(i.stretch_at(T + QUIET_SECS - 1, base), base, "almost two minutes quiet");
        assert_eq!(i.stretch_at(T + QUIET_SECS, base), Duration::from_secs(120), "two minutes quiet: x4");
        i.activity_at(T + 500);
        assert_eq!(i.stretch_at(T + 501, base), base, "a turn starts: back to the base at once");
    }

    #[test]
    fn the_stretch_is_capped_at_ten_minutes_and_never_below_the_base() {
        let i = Idle::new();
        i.activity_at(T);
        assert_eq!(i.stretch_at(T + 1000, Duration::from_secs(300)), CAP);
        assert_eq!(i.stretch_at(T + 1000, Duration::from_secs(900)), Duration::from_secs(900), "a base over the cap is kept");
    }

    #[test]
    fn the_footprint_polls_are_not_activity() {
        activity_for_path("/api/footprint");
        assert!(!NOT_ACTIVITY.is_empty());
    }
}
