//! The way back (shell.md section 10.14): when the Tauri host ends twice in a row, each time within 30 seconds of its start, the
//! window opens in the browser instead. The count is pure and tested with an injected clock; the setting is never changed.

use std::time::{Duration, Instant};

/// A host that ends sooner than this after its start has failed to start.
pub const QUICK: Duration = Duration::from_secs(30);
/// This many such ends in a row put the way back in force.
pub const LIMIT: u8 = 2;

#[derive(Debug, Default)]
pub struct Health {
    started: Option<Instant>,
    quick: u8,
    fell_back: bool,
}

/// What an end of the host means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Nothing,
    /// The way back just came into force (said once: a later end gives `Nothing`).
    FallBack,
}

impl Health {
    /// A host was started.
    pub fn started(&mut self, now: Instant) {
        self.started = Some(now);
    }

    /// The host ended. `asked`: the daemon told it to quit. A start that could not even run is `ended` with no `started` before it.
    pub fn ended(&mut self, now: Instant, asked: bool) -> Verdict {
        let lived = self.started.take().map(|s| now.saturating_duration_since(s));
        if asked || lived.is_some_and(|l| l >= QUICK) {
            self.quick = 0;
            return Verdict::Nothing;
        }
        self.quick = self.quick.saturating_add(1);
        if self.quick >= LIMIT && !self.fell_back {
            self.fell_back = true;
            return Verdict::FallBack;
        }
        Verdict::Nothing
    }

    /// The way back is in force: every window opens in the browser.
    pub fn fell_back(&self) -> bool {
        self.fell_back
    }

    /// The owner changed the setting or pressed "Switch now": a new try.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64, t0: Instant) -> Instant {
        t0 + Duration::from_secs(s)
    }

    #[test]
    fn two_quick_ends_in_a_row_fall_back_once() {
        let t0 = Instant::now();
        let mut h = Health::default();
        h.started(t0);
        assert_eq!(h.ended(at(1, t0), false), Verdict::Nothing);
        assert!(!h.fell_back());
        h.started(at(2, t0));
        assert_eq!(h.ended(at(3, t0), false), Verdict::FallBack);
        assert!(h.fell_back());
        h.started(at(4, t0));
        assert_eq!(h.ended(at(5, t0), false), Verdict::Nothing, "said once");
        assert!(h.fell_back());
    }

    #[test]
    fn a_host_that_lived_or_was_asked_to_quit_starts_the_count_again() {
        let t0 = Instant::now();
        let mut h = Health::default();
        h.started(t0);
        h.ended(at(1, t0), false);
        h.started(at(2, t0));
        assert_eq!(h.ended(at(2 + 30, t0), false), Verdict::Nothing, "30 s is a run, not a failed start");
        h.started(at(40, t0));
        assert_eq!(h.ended(at(41, t0), false), Verdict::Nothing, "one quick end again, not two");
        h.started(at(42, t0));
        assert_eq!(h.ended(at(43, t0), true), Verdict::Nothing, "the daemon asked for it");
        h.started(at(44, t0));
        assert_eq!(h.ended(at(45, t0), false), Verdict::Nothing, "the quit reset the count");
        assert!(!h.fell_back());
    }

    #[test]
    fn a_program_that_cannot_run_counts_and_a_reset_gives_a_new_try() {
        let t0 = Instant::now();
        let mut h = Health::default();
        assert_eq!(h.ended(t0, false), Verdict::Nothing);
        assert_eq!(h.ended(at(1, t0), false), Verdict::FallBack);
        h.reset();
        assert!(!h.fell_back());
        assert_eq!(h.ended(at(2, t0), false), Verdict::Nothing);
    }
}
