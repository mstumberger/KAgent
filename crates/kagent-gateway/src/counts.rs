//! Connections that got nothing (remote.md section 13): counted, and told to the daemon at most once a minute, never one by one.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use kagent_core::remote::wire::ToDaemon;
use tokio::sync::mpsc;
use tokio::time::{interval_at, Instant};

use crate::waits::Waits;

/// Whoever reaches the port chooses the address he comes from: more than these are not told apart.
const MOST_SOURCES: usize = 4096;
pub const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Counts {
    /// Closed before TLS: a source the mode does not take.
    pub sources: AtomicU64,
    /// No TLS hello, a refused or an unfinished handshake.
    pub handshakes: AtomicU64,
    waiting: Mutex<Waiting>,
    /// What the failures of a source bring it.
    pub waits: Arc<Waits>,
}

/// What the daemon was not told yet.
#[derive(Debug, Default)]
struct Waiting {
    count: u64,
    from: HashSet<IpAddr>,
    since: Option<DateTime<Utc>>,
}

impl Counts {
    /// A handshake was refused, or never came: it counts against its source.
    pub fn refused(&self, from: IpAddr) {
        self.handshakes.fetch_add(1, Ordering::Relaxed);
        self.waits.failed(from, Instant::now());
        self.closed(from);
    }

    /// A connection was closed before TLS: told to the daemon, and no failure (section 8.4).
    pub fn closed(&self, from: IpAddr) {
        let mut w = self.waiting.lock().unwrap();
        w.count += 1;
        w.since.get_or_insert_with(Utc::now);
        if w.from.len() < MOST_SOURCES {
            w.from.insert(from);
        }
    }

    fn take(&self) -> Option<ToDaemon> {
        let w = std::mem::take(&mut *self.waiting.lock().unwrap());
        w.since.map(|since| ToDaemon::RefusedHandshakes { count: w.count, sources: w.from.len() as u32, since })
    }

    /// Tell the daemon every minute, when there is something. Never returns.
    pub async fn report(&self, say: &mpsc::UnboundedSender<ToDaemon>) {
        let mut minute = interval_at(Instant::now() + EVERY, EVERY);
        loop {
            minute.tick().await;
            if let Some(refused) = self.take() {
                // A daemon that is gone hears nothing: everything ends with it.
                let _ = say.send(refused);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_minute_of_refusals_is_one_message() {
        let counts = Counts::default();
        let (say, mut said) = mpsc::unbounded_channel();
        for last in [1, 2, 2, 2] {
            counts.refused(IpAddr::from([192, 0, 2, last]));
        }
        let three_minutes = tokio::time::timeout(EVERY * 3 + Duration::from_secs(1), counts.report(&say));
        assert!(three_minutes.await.is_err());
        let Ok(ToDaemon::RefusedHandshakes { count: 4, sources: 2, .. }) = said.try_recv() else { panic!("not told") };
        assert!(said.try_recv().is_err(), "a minute without any is not told");
    }
}
