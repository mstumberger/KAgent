//! What one Paired device may use at the same time (remote.md section 8.3). It is shared by all its connections.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::StatusCode;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::answer::Refused;
use crate::target::Way;

/// Requests a second, and at once after a rest.
pub const RATE: u32 = 20;
pub const BURST: u32 = 100;
/// Requests whose answer is not over.
pub const RUNNING: usize = 32;
pub const EVENTS: usize = 4;
pub const LIVE: usize = 1;

const TOO_MANY: Refused = Refused::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many requests: try again in a moment");

/// So many a second, and so many at once.
pub struct Bucket {
    rate: f64,
    most: f64,
    there: f64,
    at: Instant,
}

impl Bucket {
    pub fn new(rate: u32, most: u32, now: Instant) -> Self {
        Self { rate: rate.into(), most: most.into(), there: most.into(), at: now }
    }

    /// Take one. `Err`: when there is one again.
    pub fn take(&mut self, now: Instant) -> Result<(), Duration> {
        self.there = (self.there + now.saturating_duration_since(self.at).as_secs_f64() * self.rate).min(self.most);
        self.at = self.at.max(now);
        if self.there >= 1.0 {
            self.there -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - self.there) / self.rate))
        }
    }
}

pub struct Quota {
    rate: Mutex<Bucket>,
    running: Arc<Semaphore>,
    events: Arc<Semaphore>,
    live: Arc<Semaphore>,
}

impl Quota {
    pub fn new() -> Arc<Self> {
        let of = |n| Arc::new(Semaphore::new(n));
        Arc::new(Self { rate: Mutex::new(Bucket::new(RATE, BURST, Instant::now())), running: of(RUNNING), events: of(EVENTS), live: of(LIVE) })
    }

    /// Every request counts, also one the Gateway answers itself.
    pub fn count(&self) -> Result<(), Refused> {
        self.rate.lock().unwrap().take(Instant::now()).map_err(|_| TOO_MANY)
    }

    /// A place for a request that goes to the daemon (`socket`: which then stays open), held until its answer is over.
    pub fn place(&self, way: Way, socket: bool) -> Result<OwnedSemaphorePermit, Refused> {
        let places = match way {
            Way::Events if socket => &self.events,
            Way::Live if socket => &self.live,
            _ => &self.running,
        };
        places.clone().try_acquire_owned().map_err(|_| TOO_MANY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_bucket_gives_its_burst_and_then_its_rate() {
        let start = Instant::now();
        let mut b = Bucket::new(RATE, BURST, start);
        assert_eq!((0..500).filter(|_| b.take(start).is_ok()).count(), 100);
        let wait = b.take(start).unwrap_err();
        assert!(wait > Duration::from_millis(49) && wait < Duration::from_millis(51), "{wait:?}");
        for second in 1..4 {
            assert_eq!((0..500).filter(|_| b.take(start + Duration::from_secs(second)).is_ok()).count(), 20);
        }
        assert_eq!((0..500).filter(|_| b.take(start + Duration::from_secs(3600)).is_ok()).count(), 100, "never more than the burst");
    }

    #[tokio::test]
    async fn every_place_is_given_back() {
        let q = Quota::new();
        for (way, socket, most) in [(Way::Events, true, EVENTS), (Way::Live, true, LIVE), (Way::Api, false, RUNNING)] {
            let mut held: Vec<_> = (0..most).map(|_| q.place(way, socket).unwrap()).collect();
            assert_eq!(q.place(way, socket).unwrap_err().status, 429, "{way:?}");
            held.pop();
            assert!(q.place(way, socket).is_ok());
        }
        assert!(q.place(Way::Live, false).is_ok(), "a plain request to a socket's address is a request");
    }
}
