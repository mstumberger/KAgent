//! The order in which the daemon's parts start (docs/specs/footprint.md section 4, R2): what the first answer needs first, the
//! rest delayed and staggered, so that a login is not a burst. The list is data: the parts read their delay from it and a test
//! asserts the order.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    /// Seconds after the start of the daemon.
    pub delay_secs: u64,
}

/// In the order they start. The API and the tray come before anything that reads the machine; the journal stream and the
/// honeytokens (inotify, no polling) are cheap and security, so they are not delayed; then the periodic watcher, the
/// persistence watch, and last the first walk of the file system.
pub const ORDER: [Step; 7] = [
    Step { name: "api", delay_secs: 0 },
    Step { name: "tray", delay_secs: 0 },
    Step { name: "journal", delay_secs: 0 },
    Step { name: "honeytokens", delay_secs: 0 },
    Step { name: "periodic", delay_secs: 45 },
    Step { name: "persistence", delay_secs: 90 },
    Step { name: "first-scan", delay_secs: 300 },
];

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Called first thing in `main`; the delays count from here.
pub fn mark_start() {
    let _ = STARTED.set(std::time::Instant::now());
}

/// Time since the daemon started.
pub fn since_start() -> Duration {
    STARTED.get_or_init(std::time::Instant::now).elapsed()
}

/// The delay of a part (zero for a name that is not listed).
pub fn delay(name: &str) -> Duration {
    Duration::from_secs(ORDER.iter().find(|s| s.name == name).map_or(0, |s| s.delay_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_answer_comes_first_and_the_scans_come_last() {
        let names: Vec<&str> = ORDER.iter().map(|s| s.name).collect();
        assert_eq!(names, ["api", "tray", "journal", "honeytokens", "periodic", "persistence", "first-scan"]);
        assert!(ORDER.windows(2).all(|w| w[0].delay_secs <= w[1].delay_secs), "the list is in the order of the delays");
        assert_eq!(delay("api"), Duration::ZERO);
        assert_eq!(delay("tray"), Duration::ZERO);
        let walk = delay("first-scan");
        assert!(walk >= Duration::from_secs(300), "no walk of the file system in the first five minutes");
        assert!(ORDER.iter().filter(|s| s.name != "first-scan").all(|s| s.delay_secs < walk.as_secs()));
        assert!(delay("periodic") < delay("persistence"), "staggered: the parts do not start together");
        assert_eq!(delay("not-listed"), Duration::ZERO);
    }
}
