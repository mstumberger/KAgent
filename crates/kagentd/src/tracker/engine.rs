//! One tick of the sampler (time-tracker.md section 2). The order of the checks is the privacy of the tracker: it reads the lock and
//! the idle time first, and the window only when the owner is there, it is not paused and it is inside the work hours.

use std::sync::Arc;

use chrono::NaiveDateTime;

use super::scope::clean_title;
use super::settings::TrackerSection;
use super::source::Source;
use super::store::Store;
use super::{Activity, Kind, Record};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Off,
    Paused,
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
}

const PAUSE_KEY: &str = "pausedUntil";

impl Engine {
    pub fn new(store: Arc<Store>) -> Self {
        let paused = store.meta(PAUSE_KEY).and_then(|v| if v == "forever" { Some(i64::MAX) } else { v.parse().ok() });
        Self { store, open: None, last_t: None, retry_at: 0, why: String::new(), paused }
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
        Tick { state: State::Unavailable(why), active: false }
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

    pub async fn tick(&mut self, src: &dyn Source, cfg: &TrackerSection, now: i64, _local: NaiveDateTime, redact: &(dyn Fn(&str) -> String + Sync)) -> Tick {
        let away = |state| Tick { state, active: false };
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
        let prev = self.last_t.replace(now);
        // A gap since the last tick: the machine slept. The activity ends where it was last seen.
        if prev.is_some_and(|p| now - p > i64::from((cfg.sample_sec * 3).max(20))) {
            self.close_at(None);
        }
        if now < self.retry_at {
            return Tick { state: State::Unavailable(self.why.clone()), active: false };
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
            return Tick { state: State::NoWindow, active: true };
        };
        let record = Record { kind: Some(Kind::Work), app: w.class.clone(), title: clean_title(&w.title, cfg.title_max as usize, redact), ..Default::default() };
        self.record(now, record);
        Tick { state: State::Recording, active: true }
    }
}
