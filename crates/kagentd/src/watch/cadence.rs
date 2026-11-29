//! When a periodic check of the watcher is due (docs/specs/footprint.md section 4): by the clock, not by counting ticks, so that the
//! loop may sleep longer while the daemon is idle and each check still keeps its own period. The clock is an argument.

use std::time::{Duration, Instant};

/// A check that runs at most once per `period`; `first` is when it may run for the first time.
#[derive(Debug, Clone, Copy)]
pub struct Cadence {
    period: Duration,
    next: Instant,
}

impl Cadence {
    pub fn new(period: Duration, first: Instant) -> Self {
        Self { period, next: first }
    }

    /// Due now? If so, the next one is a period from now.
    pub fn due(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + self.period;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_runs_once_per_period_however_often_it_is_asked() {
        let t0 = Instant::now();
        let mut c = Cadence::new(Duration::from_secs(60), t0);
        assert!(c.due(t0), "first: at once");
        assert!(!c.due(t0 + Duration::from_secs(30)));
        assert!(c.due(t0 + Duration::from_secs(60)));
        assert!(!c.due(t0 + Duration::from_secs(61)));
        // The loop slept 4x longer while idle: the check runs once, late, and not four times.
        assert!(c.due(t0 + Duration::from_secs(300)));
        assert!(!c.due(t0 + Duration::from_secs(301)));
    }

    #[test]
    fn the_first_run_can_wait() {
        let t0 = Instant::now();
        let mut c = Cadence::new(Duration::from_secs(86_400), t0 + Duration::from_secs(150));
        assert!(!c.due(t0 + Duration::from_secs(149)));
        assert!(c.due(t0 + Duration::from_secs(150)));
    }
}
