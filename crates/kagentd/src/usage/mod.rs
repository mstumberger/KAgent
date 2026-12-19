//! Usage and limits (usage.md): the counters of every answer, in `store.rs`; the hub that the providers client
//! reports to, and the view behind `GET /api/usage`, here; the routes in `http.rs`.

mod gate;
pub mod media_jobs;
pub mod media_spend;
pub mod http;
pub mod report;
pub mod limits;
pub mod live_meter;
pub mod live_sessions;
pub mod quota;
pub mod schedule;
pub mod settings;
pub mod spend_ledger;
pub mod store;
pub mod tool;
mod tool_quota;
mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_media_spend;
#[cfg(test)]
mod tests_orkey;
#[cfg(test)]
mod tests_quota;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_limits;
#[cfg(test)]
mod tests_tool;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Local, Utc};
use kagent_core::model::CallSource;
use kagent_core::protocol::{AgentEvent, Usage};
use kagent_providers::usage::{Limit, Observation, Source, Unit, UsageSink};
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use self::limits::LimitStore;
use self::store::Counters;
use crate::settings::Settings;

/// While answers keep coming, `usageChanged` goes out at most this often per provider (usage.md section 4).
const EMIT_EVERY_SECS: i64 = 30;

/// Where the hub takes its time from: the real clock, or a test's.
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct UsageHub {
    clock: RwLock<Clock>,
    pub counters: Counters,
    limits: LimitStore,
    settings: Arc<RwLock<Settings>>,
    providers: Arc<ProviderStore>,
    events: broadcast::Sender<AgentEvent>,
    last_emit: Mutex<HashMap<String, DateTime<Utc>>>,
    /// The schedule and the last answer of each provider's quota endpoint (`quota.rs`).
    quota: Mutex<HashMap<String, quota::QuotaState>>,
    /// When each provider last answered (in memory): "in use" for the quota timer.
    used: Mutex<HashMap<String, DateTime<Utc>>>,
    /// Where the latest answer of each provider that said so was billed (`usage.opencode.billing_source`).
    billed: Mutex<HashMap<String, String>>,
    http: reqwest::Client,
    me: std::sync::Weak<UsageHub>,
    /// Told of every answer that was counted: `(provider, model)` (the model library measures a model once).
    answered: std::sync::OnceLock<AnsweredFn>,
}

impl UsageHub {
    pub fn new(counters: Counters, providers: Arc<ProviderStore>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>) -> Arc<Self> {
        let http = kagent_providers::usage::quota::client_builder().build().expect("reqwest client");
        Self::with_http(counters, providers, settings, events, http)
    }

    /// `new` with the client that asks the quota endpoints (a test points it at a server of its own).
    pub fn with_http(counters: Counters, providers: Arc<ProviderStore>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>, http: reqwest::Client) -> Arc<Self> {
        counters.prune(Local::now());
        Arc::new_cyclic(|me| Self { clock: RwLock::new(Arc::new(Utc::now)), counters, limits: LimitStore::default(), settings, providers, events, last_emit: Mutex::new(HashMap::new()), quota: Mutex::new(HashMap::new()), used: Mutex::new(HashMap::new()), billed: Mutex::new(HashMap::new()), http, me: me.clone(), answered: std::sync::OnceLock::new() })
    }

    /// Now, from the one clock of the hub.
    pub fn now(&self) -> DateTime<Utc> {
        (self.clock.read().unwrap())()
    }

    /// Now in local time, from the same clock (the day and month windows of the counters).
    pub fn now_local(&self) -> DateTime<Local> {
        self.now().with_timezone(&Local)
    }

    /// Replaces the clock (a test's fake time).
    pub fn set_clock(&self, clock: Clock) {
        *self.clock.write().unwrap() = clock;
    }

    /// The counters in `<data>/usage.sqlite`; in memory (and a warning) when the file cannot be opened.
    pub fn open(data: &std::path::Path, providers: Arc<ProviderStore>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>) -> Arc<Self> {
        let counters = Counters::open(&data.join("usage.sqlite")).unwrap_or_else(|e| {
            tracing::warn!("usage counters are kept in memory only: {e:#}");
            Counters::memory().expect("an in-memory database")
        });
        Self::new(counters, providers, settings, events)
    }

    /// An answer that ended well: counted, and `usageChanged` when it is time.
    pub fn count_at(&self, at: DateTime<Local>, provider: &str, model: &str, source: CallSource, usage: &Usage) {
        let charge = self.charge_of(provider, model, usage);
        if let Err(e) = self.counters.record_cached(at, provider, model, source.as_str(), (usage.input_tokens, usage.output_tokens), store::Cache { read: usage.cache_read_tokens, write: usage.cache_write_tokens }, &charge) {
            tracing::warn!("usage not counted: {e:#}");
            return;
        }
        self.note_used(provider, at.with_timezone(&Utc));
        self.keep_billing(provider, usage, at.with_timezone(&Utc));
        self.notify(provider, false, at.with_timezone(&Utc));
        if let Some(f) = self.answered.get() {
            f(provider, model);
        }
    }

    /// What the live voice model reported for a stretch of a session (usage.md section 14): counted as one request of source `voice` at
    /// the model's price, else unknown. It adds to the day's totals; the spend guard does not see it (spend.md section 7).
    pub fn count_live(&self, at: DateTime<Local>, provider: &str, model: &str, (input, output): (u64, u64)) {
        let usage = Usage { input_tokens: input, output_tokens: output, ..Default::default() };
        let charge = self.charge_of(provider, model, &usage);
        if let Err(e) = self.counters.record_cached(at, provider, model, CallSource::Voice.as_str(), (input, output), store::Cache::default(), &charge) {
            tracing::warn!("live voice usage not counted: {e:#}");
            return;
        }
        self.note_used(provider, at.with_timezone(&Utc));
        self.notify(provider, false, at.with_timezone(&Utc));
    }

    /// What a request of `account` (`<provider>` or `<provider>#<credential>`) to `model` cost (spend.md section 2): what the answer
    /// reported (US dollars), else its usage at the model's price, else unknown. A local model's request costs nothing.
    pub fn charge_of(&self, account: &str, model: &str, usage: &Usage) -> kagent_core::agent::spend::Charge {
        use kagent_providers::price::TokenCount;
        use kagent_providers::store::price::ModelPrice;
        if usage.cost.is_some_and(|c| c.is_finite() && c >= 0.0) {
            return store::reported(usage.cost);
        }
        let provider = kagent_providers::split_account(account).0;
        match self.providers.token_price(&format!("{provider}::{model}")) {
            ModelPrice::Local => kagent_core::agent::spend::Charge { micro: Some(0), currency: String::new(), estimated: false },
            ModelPrice::Priced { price, .. } => {
                let tokens = TokenCount { input: usage.input_tokens, cache_read: usage.cache_read_tokens, cache_write: usage.cache_write_tokens, output: usage.output_tokens };
                kagent_core::agent::spend::Charge { micro: Some(price.cost(&tokens)), currency: price.currency, estimated: true }
            }
            ModelPrice::Unpriced => store::reported(None),
        }
    }

    /// Who is told of each counted answer (once; a second call is ignored).
    pub fn on_answer(&self, f: impl Fn(&str, &str) + Send + Sync + 'static) {
        let _ = self.answered.set(Box::new(f));
    }

    /// What an answer said of its billing: where it was billed (kept for the card) and, when it gave a total with what is left, the
    /// allowance of the plan as a limit in dollars (usage.md section 9).
    fn keep_billing(&self, provider: &str, usage: &Usage, now: DateTime<Utc>) {
        if let Some(source) = &usage.billing_source {
            self.billed.lock().unwrap().insert(provider.to_string(), source.clone());
        }
        if let Some(a) = usage.allowance {
            let cents = |d: f64| (d * 100.0).round() as u64;
            let limit = Limit::new("allowance", "Allowance", Some(cents(a.total) - cents(a.left).min(cents(a.total))), Some(cents(a.total)), Unit::Usd, None, Source::Provider);
            if self.limits.set_sticky(provider, "allowance", Some(limit), now) {
                self.notify(provider, true, now);
            }
        }
    }

    /// What one response said. A local provider has no limits (usage.md section 3); the others keep them, and a change of
    /// level is told at once.
    pub fn observe(&self, provider: &str, observation: Observation) {
        self.quota_after_failure(provider, observation.status);
        let local = self.providers.providers().providers.get(kagent_providers::split_account(provider).0).is_some_and(|p| kagent_providers::is_local_url(&p.api.base_url));
        if local || observation.limits.is_empty() {
            return;
        }
        if self.limits.observe(provider, observation.limits, observation.seen) {
            self.notify(provider, true, observation.seen);
        }
    }

    /// `usageChanged {provider}` when `urgent` (a level changed), else at most every 30 s per provider.
    pub fn notify(&self, provider: &str, urgent: bool, now: DateTime<Utc>) {
        let mut last = self.last_emit.lock().unwrap();
        if !urgent && last.get(provider).is_some_and(|t| (now - *t).num_seconds() < EMIT_EVERY_SECS) {
            return;
        }
        last.insert(provider.to_string(), now);
        let _ = self.events.send(AgentEvent::UsageChanged { provider: provider.to_string() });
    }
}

impl UsageSink for UsageHub {
    fn counted(&self, provider: &str, model: &str, source: CallSource, usage: &Usage) {
        self.count_at(self.now_local(), provider, model, source, usage);
    }

    fn observed(&self, provider: &str, observation: Observation) {
        self.observe(provider, observation);
    }
}

type AnsweredFn = Box<dyn Fn(&str, &str) + Send + Sync>;
