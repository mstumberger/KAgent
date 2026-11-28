//! The refused strangers (bots.md section 10): how many, when the last one tried, and when the owner is told.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::settings::write_private;

/// This many attempts within `WINDOW` make one notice.
pub const NOTICE_AFTER: usize = 5;
/// The hour of bots.md section 10.
pub const WINDOW: Duration = Duration::from_secs(3600);

/// `<config>/telegram-strangers.json` (0600).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    count: u64,
    /// RFC 3339.
    last: Option<String>,
}

pub struct Strangers {
    path: PathBuf,
    saved: Saved,
    /// The attempts of the last hour.
    window: VecDeque<SystemTime>,
    /// When the owner was last told.
    noticed: Option<SystemTime>,
}

impl Strangers {
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("telegram-strangers.json");
        let saved = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { path, saved, window: VecDeque::new(), noticed: None }
    }

    /// One more attempt at `now`. `true` when the owner is to be told now: `NOTICE_AFTER` attempts within the hour, and
    /// not told within the last hour.
    pub fn record(&mut self, now: SystemTime) -> bool {
        self.saved.count += 1;
        self.saved.last = Some(chrono::DateTime::<chrono::Utc>::from(now).to_rfc3339());
        if let Err(e) = write_private(&self.path, serde_json::to_vec(&self.saved).unwrap_or_default()) {
            tracing::warn!("telegram: the count of strangers was not saved: {e:#}");
        }
        while self.window.front().is_some_and(|t| now.duration_since(*t).unwrap_or_default() >= WINDOW) {
            self.window.pop_front();
        }
        self.window.push_back(now);
        let told_lately = self.noticed.is_some_and(|t| now.duration_since(t).unwrap_or_default() < WINDOW);
        if self.window.len() >= NOTICE_AFTER && !told_lately {
            self.noticed = Some(now);
            return true;
        }
        false
    }

    pub fn count(&self) -> u64 {
        self.saved.count
    }

    pub fn last(&self) -> Option<&str> {
        self.saved.last.as_deref()
    }

    /// How many attempts fall in the last hour (what the notice says).
    pub fn recent(&self) -> usize {
        self.window.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fifth_attempt_within_an_hour_makes_one_notice_and_the_count_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut s = Strangers::load(dir.path());
        let told: Vec<bool> = (0..8).map(|i| s.record(t0 + Duration::from_secs(i * 60))).collect();
        assert_eq!(told, [false, false, false, false, true, false, false, false], "one notice, not one per attempt");
        assert_eq!((s.count(), s.recent()), (8, 8));
        // An hour after the notice, the next burst is told again; attempts older than the hour do not count.
        let later = t0 + Duration::from_secs(4 * 3600);
        let told: Vec<bool> = (0..5).map(|i| s.record(later + Duration::from_secs(i))).collect();
        assert_eq!(told, [false, false, false, false, true]);
        assert_eq!(s.recent(), 5);
        // Four attempts an hour apart never add up.
        let mut slow = Strangers::load(dir.path());
        assert!((0..6).all(|i| !slow.record(t0 + Duration::from_secs(i * 3601))));
        // The count survives a restart, privately.
        let again = Strangers::load(dir.path());
        assert_eq!(again.count(), 8 + 5 + 6, "{}", "what was refused before stays counted");
        assert!(again.last().is_some());
    }
}
