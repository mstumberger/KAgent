//! The answer of `GET /api/usage` and what the tool and the provider list read from it: the limits of a provider (what
//! the providers said, and the owner's known limits counted by KAgent) and its counters.

use chrono::{DateTime, Datelike, Local, Months, TimeZone, Timelike, Utc};
use kagent_providers::usage::{Limit, Source, Unit};
use serde_json::{json, Value};

use super::limits::tightest;
use super::settings::{KnownLimit, KnownUnit, KnownWindow};
use super::store::Window;
use super::UsageHub;

/// The end of the window `at` falls in, in local time.
fn window_end(window: KnownWindow, at: DateTime<Local>) -> Option<DateTime<Utc>> {
    let naive = match window {
        KnownWindow::Minute => (at.naive_local().with_second(0)?.with_nanosecond(0)?) + chrono::Duration::minutes(1),
        KnownWindow::Day => at.date_naive().succ_opt()?.and_hms_opt(0, 0, 0)?,
        KnownWindow::Month => at.date_naive().with_day(1)?.checked_add_months(Months::new(1))?.and_hms_opt(0, 0, 0)?,
    };
    Local.from_local_datetime(&naive).earliest().map(|t| t.with_timezone(&Utc))
}

impl UsageHub {
    /// A known limit as a limit: KAgent's own count of this window against the number the owner typed.
    fn known_limit(&self, provider: &str, k: &KnownLimit, at: DateTime<Local>) -> Limit {
        let (window, word, name) = match k.window {
            KnownWindow::Minute => (Window::Minute, "minute", "per minute"),
            KnownWindow::Day => (Window::Day, "day", "per day"),
            KnownWindow::Month => (Window::Month, "month", "per month"),
        };
        let totals = self.counters.totals(provider, window, at);
        let (used, unit, what) = match k.unit {
            KnownUnit::Requests => (totals.requests, Unit::Requests, "Requests"),
            KnownUnit::Tokens => (totals.input_tokens + totals.output_tokens, Unit::Tokens, "Tokens"),
        };
        Limit::new(&format!("known-{word}-{}", if unit == Unit::Requests { "requests" } else { "tokens" }), &format!("{what} {name}"), Some(used), Some(k.total), unit, window_end(k.window, at), Source::Kagent)
    }

    /// Every limit of `provider` at `at`: the providers' own that still hold, then the known ones. A local provider has none.
    pub fn provider_limits_at(&self, provider: &str, local: bool, at: DateTime<Local>) -> Vec<Limit> {
        if local {
            return Vec::new();
        }
        let mut out = self.limits.limits(provider, at.with_timezone(&Utc));
        // A named credential counts against the provider's known limits on its own (usage.md section 11).
        let known = self.settings.read().unwrap().usage_config().known_limits.get(kagent_providers::split_account(provider).0).cloned().unwrap_or_default();
        out.extend(known.iter().map(|k| self.known_limit(provider, k, at)));
        out
    }

    /// The tightest limit of `provider`, or none (a local provider, or one that said nothing).
    pub fn tightest_at(&self, provider: &str, local: bool, at: DateTime<Local>) -> Option<Limit> {
        tightest(&self.provider_limits_at(provider, local, at)).cloned()
    }

    /// `tightestLimit` on each provider row of `GET /api/providers` (usage.md section 5).
    pub fn add_tightest(&self, rows: &mut [Value], at: DateTime<Local>) {
        for row in rows {
            let (id, local) = (row["id"].as_str().unwrap_or("").to_string(), row["local"].as_bool().unwrap_or(false));
            row["tightestLimit"] = serde_json::to_value(self.tightest_at(&id, local, at)).unwrap_or(Value::Null);
        }
    }

    /// `GET /api/usage` at `at`.
    pub fn view_at(&self, at: DateTime<Local>) -> Value {
        let file = self.providers.providers();
        let known = self.settings.read().unwrap().usage_config().known_limits;
        let row = |id: &str, name: &str, local: bool, account: bool, base: &str| {
            let limits = self.provider_limits_at(id, local, at);
            json!({
                "id": id,
                "name": name,
                "account": account,
                "local": local,
                "tightest": tightest(&limits),
                "limits": limits,
                "today": self.counters.totals(id, Window::Day, at),
                "month": self.counters.totals(id, Window::Month, at),
                "models": self.counters.per_model(id, at),
                "knownLimits": known.get(base).cloned().unwrap_or_default(),
                "billedFrom": self.billed.lock().unwrap().get(id),
                "checkedAt": self.limits.checked(id).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                "quota": if account { Value::Null } else { self.quota_view(id, at.with_timezone(&Utc)) },
            })
        };
        let mut rows: Vec<Value> = Vec::new();
        for p in file.order.iter().filter_map(|id| file.providers.get(id)) {
            let local = kagent_providers::is_local_url(&p.api.base_url);
            rows.push(row(&p.id, &p.name, local, false, &p.id));
            // One more row for each named credential that has been used or has a limit (usage.md section 11): a name, never a key.
            for c in file.credentials.get(&p.id).into_iter().flatten() {
                let account = format!("{}#{}", p.id, c.name);
                let seen = self.counters.totals(&account, Window::Month, at).requests > 0 || !self.provider_limits_at(&account, local, at).is_empty();
                if seen {
                    rows.push(row(&account, &format!("{} ({})", p.name, c.name), local, true, &p.id));
                }
            }
        }
        json!({ "providers": rows, "speech": self.speech_view_at(at) })
    }

    /// What the voice providers were asked for (voice-providers.md section 7): per provider, the requests of today and of the month by
    /// model (`stt:<model>` and `tts:<model>`). They are counted under `voice:<id>`, apart from the models' providers.
    pub fn speech_view_at(&self, at: DateTime<Local>) -> Value {
        let rows: Vec<Value> = kagent_providers::voice::catalog::all()
            .iter()
            .map(|e| {
                let id = format!("voice:{}", e.id);
                json!({"id": e.id, "name": e.name, "today": self.counters.totals(&id, Window::Day, at).requests, "month": self.counters.totals(&id, Window::Month, at).requests, "models": self.counters.per_model(&id, at)})
            })
            .collect();
        json!(rows)
    }

    pub fn speech_view(&self) -> Value {
        self.speech_view_at(self.now_local())
    }

    pub fn view(&self) -> Value {
        self.view_at(self.now_local())
    }
}
