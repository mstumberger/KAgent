//! What the limits say to the route book (routes.md section 6): an entry whose limit is out is not asked until its reset, and
//! unattended work does not use the last `reservePct` percent of a limit.

use chrono::{DateTime, Local, Utc};

use kagent_providers::usage::Level;

use super::UsageHub;
use crate::routes::{when, Blocked, Gate};

impl Gate for UsageHub {
    fn blocked(&self, account: &str, model: &str, unattended: bool, now: DateTime<Utc>) -> Option<Blocked> {
        let base = kagent_providers::split_account(account).0;
        let local = self.providers.providers().providers.get(base).is_some_and(|p| kagent_providers::is_local_url(&p.api.base_url));
        // A stale answer of a quota endpoint is never current, and a limit of some models counts only for them (usage.md section 15).
        let limits: Vec<_> = self.provider_limits_at(account, local, now.with_timezone(&Local)).into_iter().filter(|l| !l.stale && l.applies_to(model)).collect();
        // Out first: the provider said so (or the owner's known limit is spent), until the reset.
        if let Some(l) = limits.iter().filter(|l| l.level == Level::Out).min_by_key(|l| l.resets().map_or(i64::MAX, |t| t.timestamp())) {
            let until = l.resets();
            let at = until.map(|t| format!(" until {}", when(t, now))).unwrap_or_default();
            return Some(Blocked { state: "out", text: format!("is out of {}{at}", l.name), until });
        }
        if !unattended {
            return None;
        }
        let reserve = u128::from(self.settings.read().unwrap().usage_config().reserve_pct);
        if reserve == 0 {
            return None;
        }
        // A limit with a known total that is used to `100 - reserve` percent: the rest is the owner's.
        let l = limits.iter().filter(|l| matches!((l.used, l.total), (Some(u), Some(t)) if t > 0 && u as u128 * 100 >= t as u128 * (100 - reserve))).max_by(|a, b| a.fraction().total_cmp(&b.fraction()))?;
        let until = l.resets();
        let at = until.map(|t| format!(" until {}", when(t, now))).unwrap_or_default();
        Some(Blocked { state: "kept for you", text: format!("is kept for you: {} is at {} %{at}", l.name, (l.fraction() * 100.0).floor() as u32), until })
    }
}
