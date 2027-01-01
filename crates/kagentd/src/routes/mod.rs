//! Routes (routes.md): the route book, which tells a turn which models it may use now and in which order, remembers which entries
//! failed and cool down, and keeps the record of every step. The loop's side is `kagent_core::agent::routes`; `settings.rs` is the
//! section, `walk.rs` the choice of the steps, `http.rs` the answers of the API.

pub mod http;
pub mod settings;
mod walk;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_rule;

pub(crate) use walk::when;
pub use settings::RoutingSection;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, SecondsFormat, Utc};
use kagent_core::agent::routes::{LimitSeen, RouteStep, Routes, Walk, WalkAsk};
use kagent_providers::ProviderStore;
use serde::Serialize;

use crate::settings::Settings;

/// How long an entry that failed is left out: this, doubling at each failure that follows without an answer, at most `COOL_MAX_SECS`.
const COOL_FIRST_SECS: i64 = 60;
const COOL_MAX_SECS: i64 = 30 * 60;
/// The record keeps this many steps (routes.md section 7).
const LOG_MAX: usize = 500;

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Why an account is not asked now, from its limits (routes.md section 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// `out`, or `kept for you` (the reserve, for unattended work).
    pub state: &'static str,
    pub text: String,
    pub until: Option<DateTime<Utc>>,
}

/// The limits' say: the usage hub.
pub trait Gate: Send + Sync {
    fn blocked(&self, account: &str, model: &str, unattended: bool, now: DateTime<Utc>) -> Option<Blocked>;
}

#[derive(Debug, Clone, Copy)]
struct Cool {
    fails: u32,
    until: DateTime<Utc>,
}

/// One step of a walk, as `GET /api/routes/log` gives it. Never a prompt, an answer or a key.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub at: String,
    pub session_id: String,
    pub turn_id: String,
    /// `walk`, `chose`, `failed` or `answered`.
    pub kind: &'static str,
    pub model: String,
    pub why: String,
}

pub struct RouteBook {
    pub(super) settings: Arc<RwLock<Settings>>,
    pub(super) providers: Arc<ProviderStore>,
    cool: Mutex<HashMap<String, Cool>>,
    log: Mutex<VecDeque<Record>>,
    /// Per session: the limit that ended its last turn, until a workflow reads it (routes.md section 6, workflows.md section 13.1).
    limits: Mutex<HashMap<String, LimitSeen>>,
    clock: Clock,
    pub(super) gate: RwLock<Option<Arc<dyn Gate>>>,
}

impl RouteBook {
    pub fn new(settings: Arc<RwLock<Settings>>, providers: Arc<ProviderStore>) -> Arc<Self> {
        Self::with_clock(settings, providers, Arc::new(Utc::now))
    }

    /// With a clock of its own (the tests', and nothing else).
    pub fn with_clock(settings: Arc<RwLock<Settings>>, providers: Arc<ProviderStore>, clock: Clock) -> Arc<Self> {
        Arc::new(Self { settings, providers, cool: Mutex::new(HashMap::new()), log: Mutex::new(VecDeque::new()), limits: Mutex::new(HashMap::new()), clock, gate: RwLock::new(None) })
    }

    pub(super) fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// The limits decide, from now on, which entries are out (U3).
    pub fn set_gate(&self, gate: Arc<dyn Gate>) {
        *self.gate.write().unwrap() = Some(gate);
    }

    /// Install the route source of the providers (routes.md section 2): `route::<name>` resolves to the entries as ordered now.
    pub fn install(self: &Arc<Self>) {
        let book = Arc::downgrade(self);
        self.providers.set_route_source(Arc::new(move |name| book.upgrade().and_then(|b| b.order_now(name))));
    }

    fn push(&self, session_id: &str, turn_id: &str, kind: &'static str, model: &str, why: String) {
        let record = Record { at: self.now().to_rfc3339_opts(SecondsFormat::Secs, true), session_id: session_id.into(), turn_id: turn_id.into(), kind, model: model.into(), why };
        tracing::info!(target: "routes", session = session_id, turn = turn_id, kind, model, "{}", record.why);
        let mut log = self.log.lock().unwrap();
        if log.len() == LOG_MAX {
            log.pop_front();
        }
        log.push_back(record);
    }

    /// The record of `session` (and, when given, one turn), oldest first.
    pub fn log(&self, session: Option<&str>, turn: Option<&str>) -> Vec<Record> {
        self.log.lock().unwrap().iter().filter(|r| session.is_none_or(|s| r.session_id == s) && turn.is_none_or(|t| r.turn_id == t)).cloned().collect()
    }

    /// Until when `concrete` is left out, when it is.
    pub(super) fn cooling_until(&self, concrete: &str) -> Option<DateTime<Utc>> {
        let now = self.now();
        self.cool.lock().unwrap().get(concrete).map(|c| c.until).filter(|until| *until > now)
    }
}

impl Routes for RouteBook {
    fn walk(&self, ask: &WalkAsk<'_>) -> Walk {
        let (walk, why, limit) = self.plan(ask);
        match limit {
            Some(l) => {
                self.limits.lock().unwrap().insert(ask.session_id.to_string(), l);
            }
            None => {
                self.limits.lock().unwrap().remove(ask.session_id);
            }
        }
        self.push(ask.session_id, ask.turn_id, "walk", ask.model_ref, why);
        if let Some(first) = walk.steps.first() {
            self.push(ask.session_id, ask.turn_id, "chose", &first.model_ref, String::new());
        }
        walk
    }

    fn peek(&self, ask: &WalkAsk<'_>) -> Walk {
        self.plan(ask).0
    }

    fn failed(&self, session_id: &str, turn_id: &str, model_ref: &str, class: &str, moved_to: Option<&str>) {
        let now = self.now();
        let secs = {
            let mut cool = self.cool.lock().unwrap();
            let fails = cool.get(model_ref).map_or(0, |c| c.fails) + 1;
            let secs = (COOL_FIRST_SECS << (fails - 1).min(10)).min(COOL_MAX_SECS);
            cool.insert(model_ref.to_string(), Cool { fails, until: now + chrono::Duration::seconds(secs) });
            secs
        };
        if class == "quota" && moved_to.is_none() {
            // The turn ends on this request: a limit with the reset the limits give this entry now, else none.
            let (account, model) = kagent_providers::split_ref(model_ref).unwrap_or((model_ref, ""));
            let gate = self.gate.read().unwrap().clone();
            let blocked = gate.and_then(|g| g.blocked(account, model, false, now));
            let said = blocked.as_ref().map_or_else(|| format!("{} is out of quota", self.label(model_ref)), |b| format!("{} {}", self.label(model_ref), b.text));
            self.limits.lock().unwrap().insert(session_id.to_string(), LimitSeen { until: blocked.and_then(|b| b.until), said });
        }
        let to = moved_to.map(|m| format!("; the turn goes on with {m}")).unwrap_or_else(|| "; no entry is left in this turn".into());
        self.push(session_id, turn_id, "failed", model_ref, format!("{class}: left out for {secs} s{to}"));
    }

    fn limit_seen(&self, session_id: &str) -> Option<LimitSeen> {
        self.limits.lock().unwrap().remove(session_id)
    }

    fn answered(&self, session_id: &str, turn_id: &str, model_ref: &str) {
        self.limits.lock().unwrap().remove(session_id);
        let was_cooling = self.cool.lock().unwrap().remove(model_ref).is_some();
        if was_cooling {
            self.push(session_id, turn_id, "answered", model_ref, "answers again".into());
        }
    }
}

/// What a step needs: the model's window and output limit.
pub(super) fn step_of(providers: &ProviderStore, concrete: &str) -> Option<RouteStep> {
    let r = providers.usable(concrete)?;
    Some(RouteStep { model_ref: concrete.to_string(), context_tokens: r.config.context_window as usize, max_output_tokens: Some(r.config.max_output_tokens) })
}
