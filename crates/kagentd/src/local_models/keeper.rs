//! The keeper of local Ollama models (docs/specs/footprint.md section 7.4): how long a model stays loaded after a request, and the
//! unload when KAgent was the last to use it and the time is over. It is the `KeepAlive` of the provider layer. Ollama only: a model of
//! a llama.cpp router is never asked about here (local-models.md section 13C.4), its router lets it sleep after `models.idleMinutes`.
//!
//! Another program's use is told by the expiry Ollama reports (`GET /api/ps` `expires_at`): a request of KAgent that sent keep-alive K and
//! ended at T makes Ollama expire the model at T + K. An expiry that is not there (within `GRACE`) means somebody asked after KAgent: the
//! model is left alone. A model KAgent never asked for is never touched.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use kagent_providers::keepalive::{format_secs, parse_secs, Begun, KeepAlive};
use serde::Serialize;
use tokio::sync::Notify;

use super::ollama;
use crate::settings::Settings;

/// The expiry Ollama reports may differ from KAgent's expectation by this many seconds (the request's end is read twice).
pub const GRACE: i64 = 15;
/// A model is kept this long on battery (and a one-off's own value never exceeds it there).
pub const BATTERY_SECS: u64 = 30;

type Key = (String, String);

#[derive(Debug, Clone)]
struct Use {
    /// What KAgent wants: the keep-alive of the request.
    want: u64,
    /// What the request carried (native API); none for the `/v1` route.
    sent: Option<u64>,
    in_flight: u32,
    /// Unix seconds when the last request ended.
    ended: i64,
    /// An unattended run ended: the model is let go as soon as the checks allow.
    release: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tracked {
    pub model: String,
    pub base: String,
    pub last_use: i64,
    pub keep_alive: u64,
    pub in_flight: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub at: i64,
    pub model: String,
    pub what: String,
}

#[derive(Default)]
struct Inner {
    uses: HashMap<Key, Use>,
    /// What an Ollama keeps a model when a request says nothing (learned from its expiry just after a request of ours).
    defaults: HashMap<String, Option<i64>>,
    notes: VecDeque<Note>,
}

pub struct Keeper {
    settings: Arc<RwLock<Settings>>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    battery: RwLock<Arc<dyn Fn() -> bool + Send + Sync>>,
    inner: Mutex<Inner>,
    wake: Notify,
    /// Scheduled turns running, and when the first of them began.
    since: Mutex<(u32, i64)>,
}

/// Seconds a request keeps the model: the caller's value or the conversation's `keepAliveMinutes`, at most 30 s on battery. Pure.
pub fn seconds(asked: Option<&str>, minutes: u32, battery: bool) -> u64 {
    let base = asked.and_then(parse_secs).unwrap_or(u64::from(minutes) * 60);
    if battery { base.min(BATTERY_SECS) } else { base }
}

struct Guard {
    keeper: Arc<Keeper>,
    key: Key,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let k = &self.keeper;
        let (now, unsent) = {
            let mut inner = k.inner.lock().unwrap();
            let now = (k.clock)();
            let unsent = inner.uses.get_mut(&self.key).map(|u| {
                u.in_flight = u.in_flight.saturating_sub(1);
                u.ended = now;
                u.sent.is_none()
            });
            (now, unsent.unwrap_or(false) && !inner.defaults.contains_key(&self.key.0))
        };
        k.wake.notify_one();
        if unsent {
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                let (k, base) = (self.keeper.clone(), self.key.0.clone());
                rt.spawn(async move { k.learn_default(&base, now).await });
            }
        }
    }
}

impl Keeper {
    pub fn new(settings: Arc<RwLock<Settings>>, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { settings, clock, battery: RwLock::new(Arc::new(|| false)), inner: Mutex::default(), wake: Notify::new(), since: Mutex::new((0, 0)) })
    }

    pub fn system(settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        Self::new(settings, Arc::new(|| chrono::Utc::now().timestamp()))
    }

    /// Where the power state comes from (footprint.md section 7.3).
    pub fn set_battery(&self, f: Arc<dyn Fn() -> bool + Send + Sync>) {
        *self.battery.write().unwrap() = f;
    }

    fn on_battery(&self) -> bool {
        (self.battery.read().unwrap())()
    }

    /// What the answer to the Ollama at `base` says about a model it did not get a field for: how long it keeps it by itself.
    async fn learn_default(&self, base: &str, now: i64) {
        let Some(list) = ollama::loaded(base).await else { return };
        let Some(at) = list.iter().filter_map(|l| l.expires_at).max() else { return };
        let d = at - now;
        // A year or more is "forever" (Ollama's -1): nothing to learn from it.
        self.inner.lock().unwrap().defaults.insert(base.to_string(), (1..365 * 86_400).contains(&d).then_some(d));
    }

    fn note(inner: &mut Inner, at: i64, model: &str, what: impl Into<String>) {
        inner.notes.push_back(Note { at, model: model.into(), what: what.into() });
        while inner.notes.len() > 10 {
            inner.notes.pop_front();
        }
    }

    /// The models KAgent keeps loaded and the last things the keeper did (the System page).
    pub fn snapshot(&self) -> (Vec<Tracked>, Vec<Note>) {
        let inner = self.inner.lock().unwrap();
        let mut t: Vec<Tracked> = inner.uses.iter().map(|((b, m), u)| Tracked { model: m.clone(), base: b.clone(), last_use: u.ended, keep_alive: u.want, in_flight: u.in_flight }).collect();
        t.sort_by(|a, b| a.model.cmp(&b.model));
        (t, inner.notes.iter().cloned().collect())
    }

    /// A scheduled task's turn begins: the time its models are counted from (concurrent tasks share the earliest).
    pub fn task_started(&self) {
        let now = (self.clock)();
        let mut s = self.since.lock().unwrap();
        s.0 += 1;
        if s.0 == 1 {
            s.1 = now;
        }
    }

    /// A scheduled task's turn is over.
    pub fn task_ended_now(&self) {
        let since = {
            let mut s = self.since.lock().unwrap();
            s.0 = s.0.saturating_sub(1);
            s.1
        };
        self.task_ended(since);
    }

    /// An unattended run (a scheduled task) is over: the models used since `since` are let go as soon as nobody else is seen using them.
    pub fn task_ended(&self, since: i64) {
        let mut inner = self.inner.lock().unwrap();
        for u in inner.uses.values_mut().filter(|u| u.ended >= since || u.in_flight > 0) {
            u.release = true;
        }
        drop(inner);
        self.wake.notify_one();
    }

    /// The tracked models that are due at `now`, and when the next one is. Pure over the state.
    fn plan(&self, now: i64) -> (Vec<(Key, Use)>, Option<i64>) {
        let inner = self.inner.lock().unwrap();
        let (mut due, mut next) = (Vec::new(), None::<i64>);
        for (k, u) in inner.uses.iter().filter(|(_, u)| u.in_flight == 0) {
            // A model Ollama keeps by itself for no longer than we want (the `/v1` route with a short server default) needs no unload.
            let at = if u.release { u.ended } else { u.ended + u.want as i64 + GRACE };
            if at <= now {
                due.push((k.clone(), u.clone()));
            } else {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        due.sort_by(|a, b| a.0.cmp(&b.0));
        (due, next)
    }

    /// Check every due model and unload what only KAgent used. Returns what was unloaded.
    pub async fn run_due(&self, now: i64) -> Vec<String> {
        let (due, _) = self.plan(now);
        let unload_on = self.settings.read().unwrap().footprint_config().unload_idle;
        let mut gone = Vec::new();
        for ((base, model), u) in due {
            let outcome = if unload_on { self.check(&base, &model, &u).await } else { "unloading is off".to_string() };
            let mut inner = self.inner.lock().unwrap();
            // A request that began while we asked is a new use: it keeps its entry.
            if inner.uses.get(&(base.clone(), model.clone())).is_some_and(|c| c.in_flight == 0 && c.ended == u.ended) {
                inner.uses.remove(&(base.clone(), model.clone()));
            }
            if outcome.starts_with("unloaded") {
                gone.push(model.clone());
            }
            Self::note(&mut inner, now, &model, outcome);
        }
        gone
    }

    async fn check(&self, base: &str, model: &str, u: &Use) -> String {
        let Some(list) = ollama::loaded(base).await else { return "Ollama does not answer: nothing to unload".into() };
        let Some(loaded) = list.iter().find(|l| ollama::same_id(model, &l.name) || ollama::same_id(&l.name, model)) else { return "already let go by Ollama".into() };
        let default = self.inner.lock().unwrap().defaults.get(base).copied().flatten();
        let expected = match (u.sent, default) {
            (Some(s), _) => Some(u.ended + s as i64),
            (None, Some(d)) => Some(u.ended + d),
            (None, None) => None,
        };
        let told = match (expected, loaded.expires_at) {
            (Some(e), Some(at)) if (at - e).abs() > GRACE => return "left loaded: another program used it after KAgent".into(),
            (Some(_), Some(_)) => "nobody else asked since",
            _ => "it cannot be told whether another program uses it",
        };
        match ollama::unload(base, &loaded.name).await {
            Ok(()) => format!("unloaded ({told})"),
            Err(e) => format!("could not unload: {e}"),
        }
    }

    /// The loop: sleeps to the next due model; with nothing tracked it waits for a request (no timer).
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let now = (me.clock)();
                let (due, next) = me.plan(now);
                if !due.is_empty() {
                    me.run_due(now).await;
                    continue;
                }
                match next {
                    Some(at) => {
                        let wait = Duration::from_secs((at - now).clamp(1, 600) as u64);
                        tokio::select! { _ = tokio::time::sleep(wait) => {}, _ = me.wake.notified() => {} }
                    }
                    None => me.wake.notified().await,
                }
            }
        });
    }
}

/// The keeper as the provider layer holds it.
pub struct Handle(pub Arc<Keeper>);

impl KeepAlive for Handle {
    fn begin(&self, base: &str, model: &str, asked: Option<&str>, native: bool) -> Begun {
        self.0.begin(base, model, asked, native)
    }
}

impl Keeper {
    pub fn handle(self: &Arc<Self>) -> Arc<dyn KeepAlive> {
        Arc::new(Handle(self.clone()))
    }

    /// A request begins (see `KeepAlive::begin`): its keep-alive, and the guard that dates its end.
    pub fn begin(self: &Arc<Self>, base: &str, model: &str, asked: Option<&str>, native: bool) -> Begun {
        let minutes = self.settings.read().unwrap().footprint_config().keep_alive_minutes;
        let want = seconds(asked, minutes, self.on_battery());
        let key = (ollama::clean_base(base), model.to_string());
        {
            let mut inner = self.inner.lock().unwrap();
            let now = (self.clock)();
            let u = inner.uses.entry(key.clone()).or_insert(Use { want, sent: None, in_flight: 0, ended: now, release: false });
            u.want = want;
            u.sent = native.then_some(want);
            u.in_flight += 1;
            u.release = false;
        }
        Begun { send: native.then(|| format_secs(want)), guard: Box::new(Guard { keeper: self.clone(), key }) }
    }
}
