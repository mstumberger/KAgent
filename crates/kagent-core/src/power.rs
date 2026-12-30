//! The power state, shared (docs/specs/footprint.md section 7.3), beside `idle`: one place says whether the machine is on battery, and
//! every background consumer asks here. Nothing else reads `/sys`. `pace(consumer, base)` is the interval to sleep: the base on mains,
//! `FACTOR` times it (at most `CAP`) on battery; `allow(consumer)` is "may this run now". Each question notes which consumer asked, so the
//! System page can say what is slowed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;

use crate::platform::power::Reading;

pub const FACTOR: u32 = 4;
pub const CAP: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Consumer {
    Periodic,
    Quota,
    Markets,
    ScreenWatch,
    Scan,
    WeeklyCheck,
    Sweep,
    LocalModels,
    ServerSigns,
}

/// Every consumer, with what it does on battery (the System page and the tests read this list).
pub const CONSUMERS: [(Consumer, &str, &str); 9] = [
    (Consumer::Periodic, "temperatures, failed units, disk", "every 4 times as long, at most 10 minutes"),
    (Consumer::Quota, "the providers' quota poll", "every 4 times as long, at most 10 minutes"),
    (Consumer::Markets, "market feeds and prices", "every 4 times as long, at most 10 minutes"),
    (Consumer::ScreenWatch, "the screen watch's looks", "twice as far apart, at most 60 seconds"),
    (Consumer::Scan, "the setuid walks", "postponed until mains"),
    (Consumer::WeeklyCheck, "the weekly health check", "postponed until mains"),
    (Consumer::Sweep, "the growth sweep", "postponed until mains, at most 3 days"),
    (Consumer::LocalModels, "local models kept loaded", "kept 30 seconds, a llama-server stops after 1 minute idle"),
    (Consumer::ServerSigns, "attack signs in your servers' logs", "every 4 times as long, at most 10 minutes"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// What every consumer acts on: on battery, and the saver is on.
    pub on_battery: bool,
    /// What the machine says, whatever the setting.
    pub reading: Reading,
    /// Unix seconds since when `on_battery` (the reading) has held; 0 when it does not.
    pub since: i64,
    /// `footprint.batterySaver`.
    pub enabled: bool,
}

struct State {
    reading: Reading,
    since: i64,
    enabled: bool,
}

static GLOBAL: Mutex<State> = Mutex::new(State { reading: Reading { on_battery: false, battery_present: false, percent: None }, since: 0, enabled: true });
static ASKED: Mutex<BTreeMap<Consumer, i64>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// A test's state for the code that runs on its thread (a current-thread runtime runs its tasks there).
    static OVERRIDE: RefCell<Option<Snapshot>> = const { RefCell::new(None) };
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The machine's reading, as the poller read it at `at`.
pub fn set(reading: Reading, at: i64) {
    let mut s = GLOBAL.lock().unwrap();
    if reading.on_battery != s.reading.on_battery {
        s.since = if reading.on_battery { at } else { 0 };
    } else if reading.on_battery && s.since == 0 {
        s.since = at;
    }
    s.reading = reading;
}

/// `footprint.batterySaver`.
pub fn set_enabled(on: bool) {
    GLOBAL.lock().unwrap().enabled = on;
}

pub fn snapshot() -> Snapshot {
    if let Some(s) = OVERRIDE.with(|o| *o.borrow()) {
        return s;
    }
    let s = GLOBAL.lock().unwrap();
    Snapshot { on_battery: s.reading.on_battery && s.enabled, reading: s.reading, since: s.since, enabled: s.enabled }
}

/// For a test: this thread sees `snapshot`. Dropped, it sees the real state again.
pub struct Fake;

pub fn fake(on_battery: bool) -> Fake {
    let reading = Reading { on_battery, battery_present: on_battery, percent: None };
    OVERRIDE.with(|o| *o.borrow_mut() = Some(Snapshot { on_battery, reading, since: if on_battery { 1 } else { 0 }, enabled: true }));
    Fake
}

impl Drop for Fake {
    fn drop(&mut self) {
        OVERRIDE.with(|o| *o.borrow_mut() = None);
    }
}

pub fn on_battery() -> bool {
    snapshot().on_battery
}

fn note(c: Consumer) {
    ASKED.lock().unwrap().insert(c, now());
}

/// The sleep of `consumer`: `base` on mains, `FACTOR` times it (at most `CAP`, never less than `base`) on battery.
pub fn pace(c: Consumer, base: Duration) -> Duration {
    note(c);
    stretch(on_battery(), base)
}

/// `pace`, and the idle flag's stretch too: the longer of the two.
pub fn pace_idle(c: Consumer, base: Duration) -> Duration {
    pace(c, base).max(crate::idle::stretch(base))
}

/// Pure: the interval on battery or not.
pub fn stretch(battery: bool, base: Duration) -> Duration {
    if battery { (base * FACTOR).min(CAP).max(base) } else { base }
}

/// May `consumer` run now? No on battery (it is postponed, not cancelled).
pub fn allow(c: Consumer) -> bool {
    note(c);
    !on_battery()
}

/// The consumers that asked since `since` (unix seconds): what is in play, for the page.
pub fn asked_since(since: i64) -> Vec<Consumer> {
    ASKED.lock().unwrap().iter().filter(|(_, t)| **t >= since).map(|(c, _)| *c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stretch_is_four_times_and_capped_and_never_less() {
        let s = |b: u64| stretch(true, Duration::from_secs(b)).as_secs();
        assert_eq!((s(30), s(60), s(300), s(1000)), (120, 240, 600, 1000));
        assert_eq!(stretch(false, Duration::from_secs(30)).as_secs(), 30);
    }

    #[test]
    fn a_fake_state_is_the_threads_own_and_ends_with_its_guard() {
        {
            let _f = fake(true);
            assert!(on_battery() && snapshot().since == 1);
            assert_eq!(pace(Consumer::Quota, Duration::from_secs(60)).as_secs(), 240);
            assert!(!allow(Consumer::Scan));
            assert!(std::thread::spawn(|| OVERRIDE.with(|o| o.borrow().is_none())).join().unwrap(), "another thread has no override");
        }
        assert!(OVERRIDE.with(|o| o.borrow().is_none()), "the guard ends it");
    }

    #[test]
    fn the_switch_off_and_the_reading_decide_what_consumers_see_and_the_since_follows_the_reading() {
        // The one test of the global state in this crate (the others use `fake`).
        set(Reading { on_battery: true, battery_present: true, percent: Some(50) }, 1000);
        assert!(snapshot().on_battery && snapshot().since == 1000);
        set(Reading { on_battery: true, battery_present: true, percent: Some(49) }, 1060);
        assert_eq!(snapshot().since, 1000, "it holds since the first reading");
        set_enabled(false);
        assert!(!snapshot().on_battery && snapshot().reading.on_battery, "the setting off: the reading is shown, nobody acts on it");
        set_enabled(true);
        set(Reading::default(), 1200);
        assert!(!snapshot().on_battery && snapshot().since == 0);
    }
}
