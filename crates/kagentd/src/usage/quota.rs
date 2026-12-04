//! The providers' quota endpoints (usage.md section 15): who is asked, when (`schedule.rs`), and what the answer becomes. The
//! request itself is `kagent_providers::usage::quota::fetch`, which sends the provider's own key to the provider's own host only.

use chrono::{DateTime, Duration, Utc};
use kagent_providers::usage::quota::{fetch, KeyUsage, QuotaKind};
use kagent_providers::usage::STALE_AFTER_MIN;
use serde_json::{json, Value};

use super::schedule::{Reason, Schedule};
use super::UsageHub;

/// What the last good answer said besides its limits.
#[derive(Default, Clone)]
pub(super) struct Said {
    pub asked_at: Option<DateTime<Utc>>,
    pub no_limit: bool,
    pub usage: Option<KeyUsage>,
    pub refused: Vec<String>,
}

#[derive(Default, Clone)]
pub(super) struct QuotaState {
    pub schedule: Schedule,
    pub said: Said,
}

/// The result of asking to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// An ask was started.
    Started,
    /// Not now: seconds to wait.
    Wait(i64),
    /// The provider has no quota endpoint, is off, has no key or does not exist.
    Never,
}

/// A provider that answered within this long is in use.
const IN_USE_FOR: Duration = Duration::hours(1);
/// The timer's base interval (stretched while the daemon is idle).
const TICK: std::time::Duration = std::time::Duration::from_secs(60);

impl UsageHub {
    /// The kind of `provider` when it can be asked: its template names one, it is on and it has a key. Named credentials are not asked.
    fn askable(&self, provider: &str) -> Option<QuotaKind> {
        if provider.contains('#') {
            return None;
        }
        let p = self.providers.provider(provider)?;
        if !p.enabled || p.api_key.is_empty() {
            return None;
        }
        self.providers.quota_kind(provider)
    }

    /// Whether the provider is in use: it answered in the last hour, or has answered today.
    fn in_use(&self, provider: &str, now: DateTime<Utc>) -> bool {
        if self.used.lock().unwrap().get(provider).is_some_and(|t| now - *t < IN_USE_FOR) {
            return true;
        }
        self.counters.totals(provider, super::store::Window::Day, now.with_timezone(&chrono::Local)).requests > 0
    }

    pub(super) fn note_used(&self, provider: &str, now: DateTime<Utc>) {
        self.used.lock().unwrap().insert(kagent_providers::split_account(provider).0.to_string(), now);
    }

    /// Ask `provider` its quota if the schedule allows it for `reason`; the ask runs on its own task.
    pub fn ask_quota(&self, provider: &str, reason: Reason) -> Asked {
        let Some(_) = self.askable(provider) else { return Asked::Never };
        let now = self.now();
        let in_use = reason == Reason::InUse && self.in_use(provider, now);
        {
            let mut all = self.quota.lock().unwrap();
            let state = all.entry(provider.to_string()).or_default();
            if let Err(wait) = state.schedule.due(reason, now, in_use) {
                return Asked::Wait(wait);
            }
            state.schedule.begin(now);
        }
        let (Some(hub), Ok(runtime)) = (self.me.upgrade(), tokio::runtime::Handle::try_current()) else { return Asked::Never };
        let id = provider.to_string();
        runtime.spawn(async move { hub.fetch_quota(&id).await });
        Asked::Started
    }

    /// The card, the chooser or the Usage page was read: ask the providers whose answer is old.
    pub fn quota_looked(&self) {
        for id in self.quota_providers() {
            let _ = self.ask_quota(&id, Reason::Looked);
        }
    }

    /// The timer's tick: ask the providers that are in use and due.
    pub fn quota_tick(&self) {
        for id in self.quota_providers() {
            let _ = self.ask_quota(&id, Reason::InUse);
        }
    }

    fn quota_providers(&self) -> Vec<String> {
        self.providers.providers().order.iter().filter(|id| self.askable(id).is_some()).cloned().collect()
    }

    /// The timer: once a minute (stretched while idle), `quota_tick`. It ends when the hub is gone.
    pub fn start_quota_timer(&self) {
        let (weak, Ok(runtime)) = (self.me.clone(), tokio::runtime::Handle::try_current()) else { return };
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(quota_wait()).await;
                let Some(hub) = weak.upgrade() else { return };
                hub.quota_tick();
            }
        });
    }

    /// An answer of this provider had status 402, 403 or 429: ask its quota (after the gap).
    pub(super) fn quota_after_failure(&self, provider: &str, status: u16) {
        if matches!(status, 402 | 403 | 429) {
            let _ = self.ask_quota(provider, Reason::Failure);
        }
    }

    /// Ask now, whatever the schedule, and keep the answer. A failure leaves the limits as they were (they age) and keeps its sentence.
    pub async fn run_quota(&self, provider: &str) {
        self.quota.lock().unwrap().entry(provider.to_string()).or_default().schedule.begin(self.now());
        self.fetch_quota(provider).await;
    }

    /// The ask that `ask_quota` began.
    async fn fetch_quota(&self, provider: &str) {
        let (Some(kind), Some(entry)) = (self.askable(provider), self.providers.provider(provider)) else {
            self.quota.lock().unwrap().entry(provider.to_string()).or_default().schedule.end(Err("the provider is off or has no key".into()), self.now());
            return;
        };
        let now = self.now();
        let result = fetch(&self.http, kind, &entry, now).await;
        let done = self.now();
        let mut all = self.quota.lock().unwrap();
        let state = all.entry(provider.to_string()).or_default();
        match result {
            Ok(q) => {
                state.schedule.end(Ok(()), done);
                state.said = Said { asked_at: Some(now), no_limit: q.no_limit, usage: q.usage, refused: q.refused };
                drop(all);
                if self.limits.replace_owned(provider, kind.owned_ids(), q.limits, done) {
                    self.notify(provider, true, done);
                } else {
                    self.notify(provider, false, done);
                }
            }
            Err(e) => {
                tracing::warn!("{provider}: its quota could not be read: {e}");
                state.schedule.end(Err(e), done);
                drop(all);
                self.notify(provider, false, done);
            }
        }
    }

    /// Whether no ask of `provider` is running (a test waits for it).
    #[cfg(test)]
    pub(super) fn quota_idle(&self, provider: &str) -> bool {
        self.quota.lock().unwrap().get(provider).is_none_or(|s| s.schedule.last_end_is_current())
    }

    /// `quota` of a provider row of `GET /api/usage`: null for a provider with no quota endpoint.
    pub(super) fn quota_view(&self, provider: &str, now: DateTime<Utc>) -> Value {
        let Some(kind) = self.providers.quota_kind(provider) else { return Value::Null };
        let state = self.quota.lock().unwrap().get(provider).cloned().unwrap_or_default();
        let stale = state.said.asked_at.is_some_and(|t| now - t > Duration::minutes(STALE_AFTER_MIN));
        json!({
            "kind": kind.name(),
            "who": kind.who(),
            "askedAt": state.said.asked_at.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            "stale": stale,
            "noLimit": state.said.no_limit,
            "usage": state.said.usage,
            "refused": state.said.refused,
            "error": state.schedule.error,
            "backoffSeconds": state.schedule.backoff_left(now),
        })
    }
}

/// The wait between two passes of the quota poll: a minute, stretched while idle and on battery.
pub fn quota_wait() -> std::time::Duration {
    kagent_core::power::pace_idle(kagent_core::power::Consumer::Quota, TICK)
}
