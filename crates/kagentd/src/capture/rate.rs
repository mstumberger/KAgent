//! 30 captures a minute per key (extension.md section 6.1): a sliding window.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PER_MINUTE: usize = 30;
const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Rate {
    windows: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Rate {
    /// Count a request of `key`; `Err(seconds to wait)` when it is the 31st within a minute.
    pub fn take(&self, key: &str, now: Instant) -> Result<(), u64> {
        let mut all = self.windows.lock().unwrap();
        let w = all.entry(key.to_string()).or_default();
        while w.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
            w.pop_front();
        }
        if w.len() >= PER_MINUTE {
            let wait = WINDOW.saturating_sub(now.duration_since(*w.front().unwrap()));
            return Err(wait.as_secs().max(1));
        }
        w.push_back(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_31st_request_of_a_minute_waits_and_a_key_has_its_own_window() {
        let r = Rate::default();
        let t = Instant::now();
        for i in 0..PER_MINUTE {
            assert!(r.take("a", t + Duration::from_millis(i as u64)).is_ok(), "{i}");
        }
        assert!(matches!(r.take("a", t + Duration::from_secs(10)), Err(s) if (49..=50).contains(&s)));
        assert!(r.take("b", t).is_ok());
        assert!(r.take("a", t + Duration::from_secs(61)).is_ok(), "the window slides");
    }
}
