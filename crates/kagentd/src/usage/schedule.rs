//! When a provider's quota endpoint is asked (usage.md section 15.2). Pure: the caller gives the time, so the schedule is tested
//! with an injected clock.

use chrono::{DateTime, Duration, Utc};

/// A card or the chooser looked: ask again when the last answer is older than this (N).
pub const LOOKED_AFTER: Duration = Duration::minutes(5);
/// While the provider is in use: ask at most this often (M).
pub const IN_USE_EVERY: Duration = Duration::minutes(15);
/// No two asks of one provider closer than this, whatever the reason.
pub const MIN_GAP: Duration = Duration::seconds(30);
/// The first wait after a failed ask; it doubles to the cap.
pub const BACKOFF_FIRST: Duration = Duration::minutes(1);
pub const BACKOFF_CAP: Duration = Duration::minutes(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The provider was added, enabled or tested.
    Added,
    /// The card, the chooser or the Usage page was read.
    Looked,
    /// An answer of the provider had status 402, 403 or 429.
    Failure,
    /// The timer, for a provider that is in use.
    InUse,
    /// The owner's button.
    Refresh,
}

#[derive(Debug, Clone, Default)]
pub struct Schedule {
    last_ask: Option<DateTime<Utc>>,
    last_good: Option<DateTime<Utc>>,
    begun: u32,
    ended: u32,
    fails: u32,
    /// The sentence of the last failed ask; cleared by a good one.
    pub error: Option<String>,
}

impl Schedule {
    /// The wait that follows `fails` failed asks in a row: 1, 2, 4 ... minutes, at most 60.
    pub fn backoff_for(fails: u32) -> Option<Duration> {
        (fails > 0).then(|| (BACKOFF_FIRST * (1i32 << (fails - 1).min(12))).min(BACKOFF_CAP))
    }

    /// Seconds still to wait before the next ask that is not the owner's, when a back-off is running.
    pub fn backoff_left(&self, now: DateTime<Utc>) -> Option<i64> {
        let (last, wait) = (self.last_ask?, Self::backoff_for(self.fails)?);
        let left = (last + wait - now).num_seconds();
        (left > 0).then_some(left)
    }

    /// `Ok` when to ask now for `reason`; `Err(seconds)` how long to wait. `in_use` only matters for the timer.
    pub fn due(&self, reason: Reason, now: DateTime<Utc>, in_use: bool) -> Result<(), i64> {
        if let Some(last) = self.last_ask {
            let gap = (last + MIN_GAP - now).num_seconds();
            if gap > 0 {
                return Err(gap);
            }
        }
        if reason == Reason::Refresh {
            return Ok(());
        }
        if let Some(left) = self.backoff_left(now) {
            return Err(left);
        }
        match reason {
            Reason::Added | Reason::Failure | Reason::Refresh => Ok(()),
            Reason::Looked => match self.last_good {
                Some(good) if now - good < LOOKED_AFTER => Err((good + LOOKED_AFTER - now).num_seconds()),
                _ => Ok(()),
            },
            Reason::InUse => match self.last_ask {
                _ if !in_use => Err(i64::MAX),
                Some(last) if now - last < IN_USE_EVERY => Err((last + IN_USE_EVERY - now).num_seconds()),
                _ => Ok(()),
            },
        }
    }

    /// Whether the last ask that began has ended (no ask is running).
    #[cfg(test)]
    pub fn last_end_is_current(&self) -> bool {
        self.ended == self.begun
    }

    /// An ask starts now.
    pub fn begin(&mut self, now: DateTime<Utc>) {
        self.begun += 1;
        self.last_ask = Some(now);
    }

    /// The ask ended: `Err` is the sentence of the failure.
    pub fn end(&mut self, result: Result<(), String>, now: DateTime<Utc>) {
        self.ended += 1;
        match result {
            Ok(()) => {
                self.fails = 0;
                self.error = None;
                self.last_good = Some(now);
            }
            Err(e) => {
                self.fails = self.fails.saturating_add(1);
                self.error = Some(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(min: i64, sec: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-04T09:00:00Z").unwrap().with_timezone(&Utc) + Duration::minutes(min) + Duration::seconds(sec)
    }

    fn asked_ok(at: DateTime<Utc>) -> Schedule {
        let mut s = Schedule::default();
        s.begin(at);
        s.end(Ok(()), at);
        s
    }

    #[test]
    fn a_first_ask_is_due_for_every_reason_but_the_timer_of_an_unused_provider() {
        let s = Schedule::default();
        for r in [Reason::Added, Reason::Looked, Reason::Failure, Reason::Refresh] {
            assert_eq!(s.due(r, t(0, 0), false), Ok(()), "{r:?}");
        }
        assert!(s.due(Reason::InUse, t(0, 0), false).is_err(), "never for a provider that is not in use");
        assert_eq!(s.due(Reason::InUse, t(0, 0), true), Ok(()));
    }

    #[test]
    fn looking_asks_again_only_when_the_answer_is_older_than_five_minutes() {
        let s = asked_ok(t(0, 0));
        assert_eq!(s.due(Reason::Looked, t(4, 59), false), Err(1));
        assert_eq!(s.due(Reason::Looked, t(5, 0), false), Ok(()));
    }

    #[test]
    fn the_timer_asks_every_fifteen_minutes_in_use() {
        let s = asked_ok(t(0, 0));
        assert!(s.due(Reason::InUse, t(14, 59), true).is_err());
        assert_eq!(s.due(Reason::InUse, t(15, 0), true), Ok(()));
        assert!(s.due(Reason::InUse, t(60, 0), false).is_err(), "not in use: not asked, however old");
    }

    #[test]
    fn no_two_asks_within_thirty_seconds_but_a_failure_after_that_is_at_once() {
        let s = asked_ok(t(10, 0));
        assert_eq!(s.due(Reason::Failure, t(10, 29), true), Err(1));
        assert_eq!(s.due(Reason::Refresh, t(10, 29), true), Err(1), "the owner's button is rate limited too");
        assert_eq!(s.due(Reason::Failure, t(10, 30), true), Ok(()));
        assert_eq!(s.due(Reason::Refresh, t(10, 30), true), Ok(()));
    }

    #[test]
    fn a_failed_ask_backs_off_exponentially_to_an_hour_and_a_good_one_resets() {
        let waits: Vec<i64> = (1..=9).map(|n| Schedule::backoff_for(n).unwrap().num_minutes()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(Schedule::backoff_for(0), None);
        assert_eq!(Schedule::backoff_for(u32::MAX).unwrap().num_minutes(), 60, "no overflow");
        let mut s = Schedule::default();
        let mut now = t(0, 0);
        for expect in [1, 2, 4] {
            s.begin(now);
            s.end(Err("HTTP 500".into()), now);
            assert!(s.due(Reason::Added, now + Duration::minutes(expect) - Duration::seconds(1), true).is_err(), "backing off for {expect} min");
            assert!(s.due(Reason::Failure, now + Duration::minutes(expect) - Duration::seconds(1), true).is_err());
            assert!(s.due(Reason::Looked, now + Duration::minutes(expect) - Duration::seconds(1), true).is_err());
            now += Duration::minutes(expect);
            assert_eq!(s.due(Reason::Looked, now, true), Ok(()));
        }
        assert_eq!(s.error.as_deref(), Some("HTTP 500"));
        s.begin(now);
        s.end(Ok(()), now);
        assert_eq!((s.error.clone(), s.backoff_left(now + Duration::seconds(31))), (None, None), "a good answer ends the back-off");
    }

    #[test]
    fn the_owners_refresh_ignores_a_backoff() {
        let mut s = Schedule::default();
        s.begin(t(0, 0));
        s.end(Err("down".into()), t(0, 0));
        assert!(s.due(Reason::InUse, t(0, 40), true).is_err());
        assert_eq!(s.due(Reason::Refresh, t(0, 40), true), Ok(()));
    }
}
