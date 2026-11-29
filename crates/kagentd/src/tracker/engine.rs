//! One tick of the sampler (time-tracker.md section 2). The order of the checks is the privacy of the tracker: it reads the lock and
//! the idle time first, and the window only when the owner is there, it is not paused and it is inside the work hours.

use std::sync::Arc;

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{NaiveDate, NaiveDateTime};

use super::context::{detail_of, find_project_dir, is_call};
use super::scope::{self, classify, work_roots};
use super::settings::TrackerSection;
use super::source::Source;
use super::store::Store;
use super::{Activity, Kind, Record};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Off,
    Paused,
    /// Outside the work hours, and not started by hand.
    OutsideHours,
    Locked,
    Idle,
    /// Nobody has the focus.
    NoWindow,
    Recording,
    /// The session cannot be read; the reason is for the page.
    Unavailable(String),
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Paused => "paused",
            Self::OutsideHours => "outsideHours",
            Self::Locked => "locked",
            Self::Idle => "idle",
            Self::NoWindow => "noWindow",
            Self::Recording => "recording",
            Self::Unavailable(_) => "unavailable",
        }
    }

    pub fn reason(&self) -> Option<String> {
        match self {
            Self::Unavailable(why) => Some(why.clone()),
            _ => None,
        }
    }
}

/// What a tick found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    pub state: State,
    /// The owner is at the machine (not idle, not locked): the clock of the breaks.
    pub active: bool,
    /// The focused window looks like a call (`context::is_call`).
    pub call: bool,
    /// What a work sample says of the project, for the switching question: only a work sample that has a project.
    pub sample: Option<Sample>,
}

impl Tick {
    fn of(state: State, active: bool) -> Self {
        Self { state, active, call: false, sample: None }
    }
}

/// The project of a work sample, as it was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub project: String,
    pub folder: String,
    pub branch: String,
    pub title: String,
}

struct Open {
    id: i64,
    record: Record,
    start: i64,
}

pub struct Engine {
    store: Arc<Store>,
    open: Option<Open>,
    last_t: Option<i64>,
    /// A session that cannot be read is asked again after this time.
    retry_at: i64,
    why: String,
    /// Paused until this time (`i64::MAX`: until resumed).
    paused: Option<i64>,
    /// Started by hand: recorded outside the work hours until this time (midnight).
    manual: Option<i64>,
    /// Where `/proc` is (the tests make their own).
    pub proc_root: PathBuf,
    /// A project's folder, found by its name, and when it was looked for.
    found: HashMap<String, (i64, Option<PathBuf>)>,
    pruned_on: Option<NaiveDate>,
}

const PAUSE_KEY: &str = "pausedUntil";
const MANUAL_KEY: &str = "manualUntil";
/// A project's folder is looked for again after this many seconds.
const FIND_TTL: i64 = 600;

impl Engine {
    pub fn new(store: Arc<Store>) -> Self {
        let paused = store.meta(PAUSE_KEY).and_then(|v| if v == "forever" { Some(i64::MAX) } else { v.parse().ok() });
        let manual = store.meta(MANUAL_KEY).and_then(|v| v.parse().ok());
        Self { store, open: None, last_t: None, retry_at: 0, why: String::new(), paused, manual, proc_root: PathBuf::from("/proc"), found: HashMap::new(), pruned_on: None }
    }

    /// Recorded outside the work hours until `until` (the owner started it by hand).
    pub fn start_by_hand(&mut self, until: i64) {
        self.manual = Some(until);
        let _ = self.store.set_meta(MANUAL_KEY, Some(&until.to_string()));
    }

    pub fn by_hand(&self, now: i64) -> bool {
        self.manual.is_some_and(|m| m > now)
    }

    /// Raw activities older than `keepDays` are deleted, once a day (and when the daemon starts).
    fn prune(&mut self, cfg: &TrackerSection, now: i64, today: NaiveDate) {
        if self.pruned_on == Some(today) {
            return;
        }
        self.pruned_on = Some(today);
        if cfg.keep_days > 0 {
            match self.store.prune(now - i64::from(cfg.keep_days) * 86_400) {
                Ok(n) if n > 0 => tracing::info!("time tracker: {n} activities older than {} days deleted", cfg.keep_days),
                Ok(_) => {}
                Err(e) => tracing::warn!("time tracker: retention failed: {e:#}"),
            }
        }
    }

    /// Paused until when, or `None`; a pause that is over is forgotten.
    pub fn paused_until(&mut self, now: i64) -> Option<i64> {
        match self.paused {
            Some(p) if p > now => Some(p),
            Some(_) => {
                self.paused = None;
                let _ = self.store.set_meta(PAUSE_KEY, None);
                None
            }
            None => None,
        }
    }

    pub fn pause(&mut self, now: i64, minutes: Option<u32>) {
        let until = minutes.map(|m| now + i64::from(m) * 60);
        self.paused = Some(until.unwrap_or(i64::MAX));
        let _ = self.store.set_meta(PAUSE_KEY, Some(&until.map(|u| u.to_string()).unwrap_or_else(|| "forever".into())));
        self.close_at(Some(now));
        self.last_t = None;
    }

    /// "Forget the last N minutes" (P8): what the store forgets, and the running activity is let go (it may be one of them).
    pub fn forget(&mut self, now: i64, minutes: u32) -> anyhow::Result<(usize, usize)> {
        self.open = None;
        self.store.forget_last(now, minutes)
    }

    /// The running activity is let go (the store was emptied or an activity deleted).
    pub fn let_go(&mut self) {
        self.open = None;
    }

    pub fn resume(&mut self) {
        self.paused = None;
        let _ = self.store.set_meta(PAUSE_KEY, None);
    }

    /// The running activity ends at `at` (or stays as the last sample left it).
    fn close_at(&mut self, at: Option<i64>) {
        if let (Some(open), Some(at)) = (self.open.take(), at) {
            let _ = self.store.set_end(open.id, at.max(open.start));
        }
    }

    fn unavailable(&mut self, now: i64, why: String) -> Tick {
        self.close_at(None);
        self.why = why.clone();
        self.retry_at = now + 60;
        Tick::of(State::Unavailable(why), false)
    }

    /// The same thing as before is one activity: its end moves on. Another thing ends the old one at this sample.
    fn record(&mut self, now: i64, record: Record) {
        if let Some(open) = &self.open {
            if open.record == record {
                let _ = self.store.set_end(open.id, now);
                return;
            }
        }
        self.close_at(Some(now));
        let a = Activity {
            id: 0,
            start: now,
            end: now,
            kind: record.kind.unwrap_or(Kind::Work),
            app: record.app.clone(),
            title: record.title.clone(),
            project: record.project.clone(),
            folder: record.folder.clone(),
            branch: record.branch.clone(),
            url: String::new(),
        };
        match self.store.insert(&a) {
            Ok(id) => self.open = Some(Open { id, record, start: now }),
            Err(e) => tracing::warn!("an activity was not stored: {e:#}"),
        }
    }

    pub async fn tick(&mut self, src: &dyn Source, cfg: &TrackerSection, now: i64, local: NaiveDateTime, redact: &(dyn Fn(&str) -> String + Sync)) -> Tick {
        let away = |state| Tick::of(state, false);
        self.prune(cfg, now, local.date());
        if !cfg.enabled {
            self.close_at(None);
            self.last_t = None;
            return away(State::Off);
        }
        if self.paused_until(now).is_some() {
            self.close_at(None);
            self.last_t = None;
            return away(State::Paused);
        }
        if !self.by_hand(now) && !scope::in_hours(cfg, local) {
            self.close_at(None);
            self.last_t = None;
            return away(State::OutsideHours);
        }
        let prev = self.last_t.replace(now);
        // A gap since the last tick: the machine slept. The activity ends where it was last seen.
        if prev.is_some_and(|p| now - p > i64::from((cfg.sample_sec * 3).max(20))) {
            self.close_at(None);
        }
        if now < self.retry_at {
            return Tick::of(State::Unavailable(self.why.clone()), false);
        }
        if src.locked().await {
            self.close_at(None);
            return away(State::Locked);
        }
        let idle = match src.idle_secs().await {
            Ok(i) => i,
            Err(why) => return self.unavailable(now, why),
        };
        if idle >= u64::from(cfg.idle_min) * 60 {
            self.close_at(Some(now - idle as i64));
            return away(State::Idle);
        }
        let window = match src.window().await {
            Ok(w) => w,
            Err(why) => return self.unavailable(now, why),
        };
        let Some(w) = window else {
            self.close_at(Some(now));
            return Tick::of(State::NoWindow, true);
        };
        let roots = work_roots(cfg);
        let proc = self.proc_root.clone();
        let found = &mut self.found;
        let mut find = |name: &str| match found.get(name) {
            Some((at, dir)) if now - at < FIND_TTL => dir.clone(),
            _ => {
                let dir = find_project_dir(name, &roots);
                found.insert(name.to_string(), (now, dir.clone()));
                dir
            }
        };
        let detail = detail_of(&w.class, &w.title, w.pid, &proc, &mut find);
        let record = classify(cfg, &w.class, &w.title, &detail, &roots, redact);
        let sample = (record.kind == Some(Kind::Work) && !record.project.is_empty()).then(|| Sample { project: record.project.clone(), folder: record.folder.clone(), branch: record.branch.clone(), title: record.title.clone() });
        self.record(now, record);
        Tick { state: State::Recording, active: true, call: is_call(&w.class, &w.title), sample }
    }
}
