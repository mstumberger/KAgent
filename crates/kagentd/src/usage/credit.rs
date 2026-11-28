//! The credit of a key as a limit (usage.md section 10): OpenRouter's `GET /api/v1/key`. Asked at most every ten minutes, and at once
//! (still not within 30 seconds of the last ask) after an answer with status 402 or 429.

use chrono::{DateTime, Duration, Utc};
use kagent_providers::usage::credit::{fetch, has_credit};

use super::UsageHub;

/// Between two asks of the same provider.
const EVERY: Duration = Duration::minutes(10);
/// Between two asks that an answer of 402 or 429 asked for.
const AFTER_FAILURE: Duration = Duration::seconds(30);

impl UsageHub {
    /// Whether to ask now, and if so the ask is recorded: `forced` after a 402 or 429.
    pub(super) fn credit_due(&self, provider: &str, now: DateTime<Utc>, forced: bool) -> bool {
        let mut last = self.last_credit.lock().unwrap();
        let wait = if forced { AFTER_FAILURE } else { EVERY };
        if last.get(provider).is_some_and(|t| now - *t < wait) {
            return false;
        }
        last.insert(provider.to_string(), now);
        true
    }

    /// Ask the providers that have a credit endpoint when it is time (the usage page was read, the daemon started).
    pub fn refresh_credits_in_background(&self) {
        let ids: Vec<String> = self.providers.providers().providers.values().filter(|p| p.enabled && has_credit(p) && !p.api_key.is_empty()).map(|p| p.id.clone()).collect();
        ids.iter().filter(|id| self.credit_due(id, Utc::now(), false)).for_each(|id| self.spawn_credit(id));
    }

    /// An answer of this provider had status 402 or 429: its credit is asked for now.
    pub(super) fn credit_after_failure(&self, provider: &str, status: u16, now: DateTime<Utc>) {
        if !matches!(status, 402 | 429) {
            return;
        }
        let eligible = self.providers.provider(provider).is_some_and(|p| p.enabled && has_credit(&p) && !p.api_key.is_empty());
        if eligible && self.credit_due(provider, now, true) {
            self.spawn_credit(provider);
        }
    }

    fn spawn_credit(&self, provider: &str) {
        let (Some(hub), Ok(runtime)) = (self.me.upgrade(), tokio::runtime::Handle::try_current()) else { return };
        let id = provider.to_string();
        runtime.spawn(async move { hub.refresh_credit(&id).await });
    }

    /// Ask now and keep the answer. A failure leaves the limit as it was and is logged (the error carries no key).
    pub async fn refresh_credit(&self, provider: &str) {
        let Some(p) = self.providers.provider(provider).filter(|p| has_credit(p)) else { return };
        match fetch(&self.http, &p).await {
            Ok(limit) => {
                if self.limits.set_sticky(provider, "credit", limit, Utc::now()) {
                    self.notify(provider, true, Utc::now());
                }
            }
            Err(e) => tracing::warn!("{provider}: the credit of the key could not be read: {e:#}"),
        }
    }
}
