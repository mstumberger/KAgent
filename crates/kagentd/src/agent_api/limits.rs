//! The limits of one token (agent-integration.md section 3): requests a minute, calls at once, bytes of output a minute.
//! Counters in memory: a restart forgets them.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REQUESTS_PER_MINUTE: usize = 60;
pub const CONCURRENT_CALLS: usize = 4;
/// The output of one answer.
pub const ANSWER_BYTES: usize = 16 * 1024;
pub const BYTES_PER_MINUTE: usize = 256 * 1024;
const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Counters {
    requests: HashMap<String, VecDeque<Instant>>,
    bytes: HashMap<String, VecDeque<(Instant, usize)>>,
    running: HashMap<String, usize>,
}

/// The limits, and the numbers they are checked against (the tests make them small).
pub struct Limits {
    pub per_minute: usize,
    pub concurrent: usize,
    pub bytes_per_minute: usize,
    counters: Arc<Mutex<Counters>>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { per_minute: REQUESTS_PER_MINUTE, concurrent: CONCURRENT_CALLS, bytes_per_minute: BYTES_PER_MINUTE, counters: Default::default() }
    }
}

/// A call that runs: dropping it frees the place.
pub struct CallGuard {
    token: String,
    counters: Arc<Mutex<Counters>>,
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        let mut c = self.counters.lock().unwrap();
        if let Some(n) = c.running.get_mut(&self.token) {
            *n = n.saturating_sub(1);
        }
    }
}

impl Limits {
    /// Other numbers than the defaults (the tests make them small).
    pub fn with(per_minute: usize, concurrent: usize, bytes_per_minute: usize) -> Self {
        Self { per_minute, concurrent, bytes_per_minute, counters: Default::default() }
    }

    /// Count a request of `token`; `Err(seconds to wait)` past `per_minute` in a minute.
    pub fn request(&self, token: &str, now: Instant) -> Result<(), u64> {
        let mut c = self.counters.lock().unwrap();
        let w = c.requests.entry(token.to_string()).or_default();
        while w.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
            w.pop_front();
        }
        if w.len() >= self.per_minute {
            return Err(WINDOW.saturating_sub(now.duration_since(*w.front().unwrap())).as_secs().max(1));
        }
        w.push_back(now);
        Ok(())
    }

    /// A place for a call; `None` when `concurrent` calls of this token run.
    pub fn start_call(&self, token: &str) -> Option<CallGuard> {
        let mut c = self.counters.lock().unwrap();
        let n = c.running.entry(token.to_string()).or_default();
        if *n >= self.concurrent {
            return None;
        }
        *n += 1;
        Some(CallGuard { token: token.to_string(), counters: self.counters.clone() })
    }

    /// Whether `token` may still be given output in this minute; `Err(seconds to wait)`.
    pub fn output_room(&self, token: &str, now: Instant) -> Result<(), u64> {
        let mut c = self.counters.lock().unwrap();
        let w = c.bytes.entry(token.to_string()).or_default();
        while w.front().is_some_and(|(t, _)| now.duration_since(*t) >= WINDOW) {
            w.pop_front();
        }
        if w.iter().map(|(_, n)| n).sum::<usize>() >= self.bytes_per_minute {
            return Err(WINDOW.saturating_sub(now.duration_since(w.front().unwrap().0)).as_secs().max(1));
        }
        Ok(())
    }

    /// Count the output given to `token`.
    pub fn charge(&self, token: &str, bytes: usize, now: Instant) {
        self.counters.lock().unwrap().bytes.entry(token.to_string()).or_default().push_back((now, bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_counted_per_token_in_a_sliding_minute() {
        let l = Limits::with(3, 4, 1000);
        let t = Instant::now();
        for _ in 0..3 {
            assert!(l.request("a", t).is_ok());
        }
        assert!(matches!(l.request("a", t + Duration::from_secs(10)), Err(s) if (49..=50).contains(&s)));
        assert!(l.request("b", t).is_ok(), "another token has its own window");
        assert!(l.request("a", t + Duration::from_secs(61)).is_ok(), "the window slides");
    }

    #[test]
    fn calls_at_once_are_limited_and_a_finished_call_frees_its_place() {
        let l = Limits::with(60, 2, 1000);
        let (a, _b) = (l.start_call("t").unwrap(), l.start_call("t").unwrap());
        assert!(l.start_call("t").is_none());
        assert!(l.start_call("other").is_some());
        drop(a);
        assert!(l.start_call("t").is_some());
    }

    #[test]
    fn output_is_counted_by_the_minute() {
        let l = Limits::with(60, 4, 100);
        let t = Instant::now();
        assert!(l.output_room("a", t).is_ok());
        l.charge("a", 120, t);
        assert!(l.output_room("a", t + Duration::from_secs(5)).is_err());
        assert!(l.output_room("b", t).is_ok());
        assert!(l.output_room("a", t + Duration::from_secs(61)).is_ok());
    }
}
