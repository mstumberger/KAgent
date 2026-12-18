//! The time tracker (time-tracker.md): while the owner has switched it on, a sampler records which window has the focus into
//! `<data>/tracker.sqlite`. `engine.rs` is one tick of it (the rules, over a `Source` that the tests script), `store.rs` the file,
//! `source.rs` the desktop, `http.rs` the routes. Off by default; the agent can neither start nor read it.

pub mod attend;
pub mod attribution;
pub mod blocks;
pub mod breaks;
pub mod context;
pub mod engine;
pub mod env;
pub mod evidence;
pub mod http;
pub mod jira;
pub mod review;
pub mod scope;
pub mod settings;
pub mod source;
pub mod switch;
pub mod tool;
pub mod withhold;
pub mod worklog;
pub mod x11;
pub mod store;
pub mod ticket;

#[cfg(test)]
pub(crate) mod tests;

use std::sync::{Arc, Mutex, RwLock};

use chrono::{Local, NaiveDateTime};
use kagent_core::protocol::AgentEvent;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use self::attend::Attend;
use self::engine::{Engine, State};
use self::env::Env;
use self::source::Source;
use self::store::Store;
use crate::settings::Settings;

/// What an activity is (time-tracker.md section 4): work, time outside work (no title), or an excluded application (no title).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Work,
    Outside,
    Excluded,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Outside => "outside",
            Self::Excluded => "excluded",
        }
    }

    pub fn from_word(word: &str) -> Self {
        match word {
            "outside" => Self::Outside,
            "excluded" => Self::Excluded,
            _ => Self::Work,
        }
    }
}

/// One stored activity. Times are unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: i64,
    pub start: i64,
    pub end: i64,
    pub kind: Kind,
    pub app: String,
    pub title: String,
    pub project: String,
    pub folder: String,
    pub branch: String,
    /// Always empty in this item: a browser tab's URL needs the extension (time-tracker.md section 1, P7).
    pub url: String,
}

/// What a sample says to store: the same thing seen twice is one activity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    pub kind: Option<Kind>,
    pub app: String,
    pub title: String,
    pub project: String,
    pub folder: String,
    pub branch: String,
}

/// Redacts a title before it is stored (the daemon's redaction of secrets).
pub type Redact = Arc<dyn Fn(&str) -> String + Send + Sync>;

pub struct Tracker {
    pub store: Arc<Store>,
    settings: Arc<RwLock<Settings>>,
    engine: tokio::sync::Mutex<Engine>,
    state: Mutex<State>,
    events: broadcast::Sender<AgentEvent>,
    source: Arc<dyn Source>,
    redact: Redact,
    env: Arc<dyn Env>,
    attend: Mutex<Attend>,
    /// The quiet hint of the eyes reminder, for the tray, until the time.
    hint: Mutex<Option<(String, i64)>>,
    /// The machine the evidence collectors read (time-tracker.md section 11).
    sys: RwLock<evidence::sys::Sys>,
    mic: Mutex<evidence::mic::MicState>,
    /// The Jira backend in use (time-tracker.md section 12): reads, and the owner's log route (section 13).
    jira: RwLock<Arc<jira::hub::Hub>>,
    /// One log of a day at a time: a second click while one runs is refused, so it writes once (section 13.3).
    log_lock: tokio::sync::Mutex<()>,
}

impl Tracker {
    pub fn new(store: Arc<Store>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>, source: Arc<dyn Source>, redact: Redact, env: Arc<dyn Env>) -> Arc<Self> {
        let engine = Engine::new(store.clone());
        Arc::new(Self { store, settings, engine: tokio::sync::Mutex::new(engine), state: Mutex::new(State::Off), events, source, redact, env, attend: Mutex::new(Attend::default()), hint: Mutex::new(None), sys: RwLock::new(evidence::sys::Sys::real()), mic: Mutex::new(Default::default()), jira: RwLock::new(Arc::new(jira::hub::Hub::new(crate::secrets::TokenStore::File("/nonexistent-kagent/jira.secret".into())))), log_lock: tokio::sync::Mutex::new(()) })
    }

    /// `<data>/tracker.sqlite`; in memory (and a warning) when it cannot be opened.
    pub fn open(data: &std::path::Path, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>, redact: Redact, env: Arc<dyn Env>) -> Arc<Self> {
        let store = Store::open(&data.join("tracker.sqlite")).unwrap_or_else(|e| {
            tracing::warn!("the time tracker keeps its activities in memory only: {e:#}");
            Store::memory().expect("an in-memory database")
        });
        Self::new(Arc::new(store), settings, events, Arc::new(source::Desktop), redact, env)
    }

    /// The hub the daemon built with its keyring slot and its MCP servers.
    pub fn set_jira(&self, hub: Arc<jira::hub::Hub>) {
        *self.jira.write().unwrap() = hub;
    }

    pub fn jira(&self) -> Arc<jira::hub::Hub> {
        self.jira.read().unwrap().clone()
    }

    /// The provider of the Brain when it is a cloud model (the owner is asked before it sees his totals), `None` when it is local.
    pub fn brain_cloud(&self) -> Option<String> {
        self.env.brain_cloud()
    }

    pub fn config(&self) -> settings::TrackerSection {
        self.settings.read().unwrap().tracker_config()
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub(super) fn changed(&self) {
        let _ = self.events.send(AgentEvent::TrackerChanged);
    }

    /// One tick at `now` (unix seconds) and `local` (the wall clock): the state, told to the windows when it changed.
    pub async fn step(&self, now: i64, local: NaiveDateTime) -> State {
        let cfg = self.config();
        let tick = self.engine.lock().await.tick(self.source.as_ref(), &cfg, now, local, self.redact.as_ref()).await;
        let moved = {
            let mut state = self.state.lock().unwrap();
            let moved = *state != tick.state;
            *state = tick.state.clone();
            moved
        };
        if moved {
            self.changed();
        }
        let outs = {
            let current = self.current().map(|(k, _)| k);
            self.attend.lock().unwrap().after_tick(&tick, now, local, &cfg, &self.store, self.env.as_ref(), current.as_deref())
        };
        let state = tick.state.clone();
        self.poll_microphone(now, state == State::Recording).await;
        self.deliver(outs, &tick).await;
        state
    }

    /// The sampler: one tick every `sampleSec` seconds while the daemon runs. While it is off a tick costs nothing but this wake-up.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let now = chrono::Utc::now().timestamp();
                me.step(now, Local::now().naive_local()).await;
                let wait = if me.config().enabled { me.config().sample_sec } else { 5 };
                tokio::time::sleep(std::time::Duration::from_secs(u64::from(wait))).await;
            }
        });
    }

    /// Pauses for `minutes`, or until resumed when none.
    pub async fn pause(&self, minutes: Option<u32>) {
        let now = chrono::Utc::now().timestamp();
        self.engine.lock().await.pause(now, minutes);
        *self.state.lock().unwrap() = State::Paused;
        self.changed();
    }

    pub async fn resume(&self) {
        self.engine.lock().await.resume();
        self.changed();
    }

    /// Records outside the work hours until midnight (the owner started it by hand).
    pub async fn record_now(&self) {
        let midnight = day_bounds(None).map(|(_, _, to)| to).unwrap_or(i64::MAX);
        self.engine.lock().await.start_by_hand(midnight);
        self.changed();
    }

    /// "Forget the last N minutes" (5 to 240).
    pub async fn forget(&self, minutes: u32) -> Result<Value, String> {
        if !(5..=240).contains(&minutes) {
            return Err("minutes: 5 to 240".into());
        }
        let (deleted, cut) = self.engine.lock().await.forget(chrono::Utc::now().timestamp(), minutes).map_err(|e| e.to_string())?;
        self.changed();
        Ok(json!({"deleted": deleted, "cut": cut}))
    }

    /// One activity deleted: the only edit an activity has.
    pub async fn delete(&self, id: i64) -> Result<bool, String> {
        let gone = self.store.delete(id).map_err(|e| e.to_string())?;
        self.engine.lock().await.let_go();
        self.changed();
        Ok(gone)
    }

    /// "Delete everything": the store is emptied, after the owner confirmed.
    pub async fn delete_all(&self, confirm: bool) -> Result<Value, String> {
        if !confirm {
            return Err("deleting everything needs confirm=true".into());
        }
        let n = self.store.clear().map_err(|e| e.to_string())?;
        self.engine.lock().await.let_go();
        self.changed();
        Ok(json!({"deleted": n}))
    }

    /// The activities of a local day (`YYYY-MM-DD`, none: today), titles included: for the owner's own screen.
    pub fn day(&self, date: Option<&str>) -> Result<Value, String> {
        let (date, from, to) = day_bounds(date)?;
        let blocks = self.day_blocks(from, to)?;
        let work: i64 = blocks.iter().filter(|b| b["kind"] == "work").filter_map(|b| b["seconds"].as_i64()).sum();
        Ok(json!({"date": date, "blocks": blocks, "workSeconds": work}))
    }

    /// The status as the window reads it: no title, no detail of what is open.
    pub async fn view(&self) -> Value {
        let cfg = self.config();
        let now = chrono::Utc::now().timestamp();
        let paused = self.engine.lock().await.paused_until(now);
        let state = if cfg.enabled { self.state() } else { State::Off };
        let reader = kagent_core::platform::active::reader();
        json!({
            "enabled": cfg.enabled,
            "state": state.word(),
            "reason": state.reason(),
            "byHand": self.engine.lock().await.by_hand(now),
            "currentTicket": self.current().map(|(key, since)| json!({"key": key, "since": since})),
            "question": self.question().map(|q| json!({"id": q.id, "ticket": q.ticket, "text": q.text})),
            "pausedUntil": paused.map(|p| if p == i64::MAX { Value::String("resumed".into()) } else { json!(p) }),
            "support": {
                "reader": match reader { kagent_core::platform::active::Reader::X11 => "x11", kagent_core::platform::active::Reader::GnomeWayland => "gnomeWayland", kagent_core::platform::active::Reader::None => "none" },
                "note": if reader == kagent_core::platform::active::Reader::None { Value::String(kagent_core::platform::active::why_none(kagent_core::platform::desktop())) } else { Value::Null },
            },
        })
    }
}

/// A local day as its date text and its unix bounds.
pub fn day_bounds(date: Option<&str>) -> Result<(String, i64, i64), String> {
    use chrono::{NaiveDate, TimeZone};
    let day = match date {
        Some(d) => NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| format!("date: YYYY-MM-DD, not '{d}'"))?,
        None => Local::now().date_naive(),
    };
    let at = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|t| t.timestamp()).ok_or_else(|| "no such local time".to_string());
    Ok((day.format("%Y-%m-%d").to_string(), at(day)?, at(day.succ_opt().ok_or("no such day")?)?))
}
