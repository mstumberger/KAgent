//! What one live voice session used (usage.md section 14). The live socket does not go through the providers client, so the session
//! keeps its own meter: the counters the live API reports are turned into amounts without double counting, flushed to the counters
//! at the end of each upstream connection and of the session, and a session that reported nothing is recorded as "not reported".

use std::time::Instant;

use super::UsageHub;

/// How the live API's counters grow. NOT VERIFIED: this repository's specs and fixtures say nothing about the live usage message
/// (usage.md section 14.2), so `Cumulative` (each report is the total of its connection so far) is an assumption, the safer one: a
/// per-update reading of cumulative numbers would over-count (a cumulative reading of per-update numbers would under-count).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counting {
    Cumulative,
    /// Each report is new use (kept for the day the live API turns out to report so; the tests read it).
    #[cfg(test)]
    PerUpdate,
}

/// The reading used by the daemon.
pub const COUNTING: Counting = Counting::Cumulative;

pub struct LiveMeter {
    provider: String,
    model: String,
    session: String,
    counting: Counting,
    started: Option<Instant>,
    /// The last totals of the connection that is open (cumulative reading).
    last: (u64, u64),
    /// Counted since the last flush.
    pending: (u64, u64),
    reported: bool,
}

impl LiveMeter {
    pub fn new(provider: &str, model: &str, session: &str, counting: Counting) -> Self {
        Self { provider: provider.into(), model: model.into(), session: session.into(), counting, started: None, last: (0, 0), pending: (0, 0), reported: false }
    }

    /// The upstream is set up: the session's clock starts at the first one.
    pub fn connected(&mut self) {
        self.started.get_or_insert_with(Instant::now);
    }

    /// The live API reported usage. A cumulative total that is lower than the last of the connection means the counter started over:
    /// it is taken as new use.
    pub fn report(&mut self, input: u64, output: u64) {
        self.reported = true;
        let delta = match self.counting {
            #[cfg(test)]
            Counting::PerUpdate => (input, output),
            Counting::Cumulative => (
                if input >= self.last.0 { input - self.last.0 } else { input },
                if output >= self.last.1 { output - self.last.1 } else { output },
            ),
        };
        self.last = (input, output);
        self.pending = (self.pending.0 + delta.0, self.pending.1 + delta.1);
    }

    /// An upstream connection ended (a roll, a drop, a goAway): what it used is counted, and the next connection's counters start at 0
    /// (a resumed connection is a new one for the API; nothing says its numbers continue the old ones).
    pub fn end_connection(&mut self, hub: &UsageHub) {
        if self.pending != (0, 0) {
            hub.count_live(hub.now_local(), &self.provider, &self.model, self.pending);
            self.pending = (0, 0);
        }
        self.last = (0, 0);
    }

    /// The session ended: the rest is counted and the session is listed with its duration (and whether it reported).
    pub fn finish(&mut self, hub: &UsageHub) {
        let seconds = self.started.map(|s| s.elapsed().as_secs());
        self.finish_after(hub, seconds);
    }

    /// `finish` with the duration given (a test's). None: the session never connected, so nothing ran and nothing is listed.
    pub fn finish_after(&mut self, hub: &UsageHub, seconds: Option<u64>) {
        self.end_connection(hub);
        if let Some(seconds) = seconds {
            hub.counters.live_session_ended(hub.now_local(), &self.session, &self.provider, &self.model, seconds, self.reported);
        }
        self.started = None;
        self.reported = false;
    }
}
