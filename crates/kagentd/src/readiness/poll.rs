//! The pace of the watches (pr-readiness.md section 7): constants, the backoff, the rolling count of `gh` calls and the pure scheduler.
//! Nothing here runs a timer or a program: `next_due` answers from the records and a given `now`, the loop around it is thin.

use std::collections::VecDeque;

use chrono::{DateTime, Duration, Utc};

use super::store::{StoreFile, WatchState};

/// One poll of a watch at most every 2 minutes.
pub const MIN_INTERVAL_SECS: i64 = 120;
/// `gh` calls across all watches in any rolling hour (a poll is 3 calls: under 3% of the documented 5000 an hour).
pub const MAX_CALLS_PER_HOUR: usize = 120;
/// The calls of one poll: the pull request, its checks, its review threads.
pub const CALLS_PER_POLL: usize = 3;
/// The most a backoff waits.
pub const BACKOFF_MAX_SECS: i64 = 30 * 60;
/// Failed readings in a row after which a watch pauses.
pub const ERRORS_PAUSE: u32 = 12;
/// "Not found" readings in a row after which a watch ends.
pub const NOT_FOUND_END: u32 = 3;
/// The remaining points under which every watch waits for the reset.
pub const LOW_REMAINING: i64 = 200;
/// The longest a rate limit pause waits when GitHub names the reset (61 minutes), and the first and the longest wait when it does not.
pub const LIMIT_MAX_SECS: i64 = 61 * 60;
pub const LIMIT_FIRST_SECS: i64 = 15 * 60;
pub const LIMIT_LONGEST_SECS: i64 = 60 * 60;
/// After this long a login that failed is tried again.
pub const AUTH_RETRY_SECS: i64 = 30 * 60;
/// A watch loaded at the daemon's start is due this long after it, and the next one a little later (never all at once).
pub const FIRST_DELAY_SECS: i64 = 30;
/// The owner's Check now waits this long after a reading.
pub const CHECK_NOW_WAIT_SECS: i64 = 60;

/// `min(2 min * 2^errors, 30 min)`.
pub fn backoff(errors: u32) -> Duration {
    let secs = MIN_INTERVAL_SECS.saturating_mul(1i64.checked_shl(errors.min(20)).unwrap_or(i64::MAX));
    Duration::seconds(secs.min(BACKOFF_MAX_SECS))
}

/// How long a rate limit pause lasts: until the reset when GitHub named one in the future (at most 61 minutes), else 15 minutes,
/// doubling to 60 on a repeat. Returns the end and the repeat count to keep.
pub fn limit_until(reset: Option<DateTime<Utc>>, now: DateTime<Utc>, repeats: u32) -> (DateTime<Utc>, u32) {
    match reset.filter(|r| *r > now) {
        Some(r) => (r.min(now + Duration::seconds(LIMIT_MAX_SECS)), 0),
        None => {
            let secs = (LIMIT_FIRST_SECS.saturating_mul(1i64.checked_shl(repeats.min(10)).unwrap_or(i64::MAX))).min(LIMIT_LONGEST_SECS);
            (now + Duration::seconds(secs), repeats.saturating_add(1))
        }
    }
}

/// The `gh` calls of the last hour, across all watches.
#[derive(Debug, Default)]
pub struct Pace {
    calls: VecDeque<DateTime<Utc>>,
    /// Rate limit pauses in a row without a named reset.
    pub limit_repeats: u32,
    /// The login must be checked before the next reading (after a start, a pause or an exit 4).
    pub auth_needed: bool,
}

impl Pace {
    /// The login is checked before the first reading after a start of the daemon.
    pub fn new() -> Pace {
        Pace { auth_needed: true, ..Default::default() }
    }

    /// The pace of a daemon that starts again: the stored call times of the last hour still count (a restart never resets the cap).
    /// A time later than `now` (the clock was set back) counts as `now`.
    pub fn restored(mut times: Vec<DateTime<Utc>>, now: DateTime<Utc>) -> Pace {
        times.sort();
        let mut p = Pace { calls: times.into(), ..Pace::new() };
        p.clamp(now);
        p.prune(now);
        p
    }

    /// The call times to store.
    pub fn times(&self) -> Vec<DateTime<Utc>> {
        self.calls.iter().copied().collect()
    }

    /// A call time later than `now` (the clock was set back) becomes `now`: it still counts for an hour, and it can no longer hold
    /// the cap full until the clock catches up. The order stays sorted.
    pub fn clamp(&mut self, now: DateTime<Utc>) {
        self.calls.iter_mut().filter(|t| **t > now).for_each(|t| *t = now);
    }

    fn prune(&mut self, now: DateTime<Utc>) {
        while self.calls.front().is_some_and(|t| now - *t >= Duration::hours(1)) {
            self.calls.pop_front();
        }
    }

    /// Calls made in the last hour (the page's "used of 120").
    pub fn used(&mut self, now: DateTime<Utc>) -> usize {
        self.prune(now);
        self.calls.len()
    }

    /// The calls the next poll needs: its three, and the login check first when it is due.
    pub fn calls_needed(&self) -> usize {
        CALLS_PER_POLL + usize::from(self.auth_needed)
    }

    pub fn record(&mut self, now: DateTime<Utc>) {
        self.prune(now);
        self.calls.push_back(now);
    }

    pub fn room_for(&mut self, now: DateTime<Utc>, n: usize) -> bool {
        self.used(now) + n <= MAX_CALLS_PER_HOUR
    }

    /// When `n` more calls fit: now, or when enough old calls have left the hour.
    pub fn free_at(&mut self, now: DateTime<Utc>, n: usize) -> DateTime<Utc> {
        self.prune(now);
        let over = (self.calls.len() + n).saturating_sub(MAX_CALLS_PER_HOUR);
        match over {
            0 => now,
            k => self.calls.get(k - 1).map_or(now, |t| *t + Duration::hours(1)),
        }
    }

    /// When the page's count next goes down.
    pub fn resets_at(&mut self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.prune(now);
        self.calls.front().map(|t| *t + Duration::hours(1))
    }
}

/// When something must happen next: a watch is due, a pause ends or a time limit passes. `None` is idle: no timer runs.
/// A watch that is due but where the hour's calls are used waits for the hour.
pub fn next_due(file: &StoreFile, enabled: bool, pace: &mut Pace, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let mut best: Option<DateTime<Utc>> = None;
    let mut take = |t: DateTime<Utc>| best = Some(best.map_or(t, |b| b.min(t)));
    for w in file.watches.iter().filter(|w| w.state.active()) {
        if !enabled {
            // Off: one step to pause what still watches, then nothing runs (no timer).
            if w.state == WatchState::Watching {
                take(now);
            }
            continue;
        }
        take(w.ends_at);
        match &w.state {
            WatchState::Watching => take(w.next_at.max(pace.free_at(now, pace.calls_needed()))),
            WatchState::Paused { until: Some(u), .. } => take(*u),
            WatchState::Paused { until: None, code } if code == super::store::code::OFF => take(now),
            _ => {}
        }
    }
    best
}
