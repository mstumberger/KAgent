//! `GET /api/usage/report` (usage.md section 13.1): the counters of the days in a range, one row for each day, account, model and
//! source that had a request. Numbers and names only: no key, no prompt, no header.

use chrono::NaiveDate;
use serde_json::{json, Value};

use super::UsageHub;

/// The longest range a report covers.
pub const MAX_DAYS: i64 = 366;

/// `from` and `to` as dates: both `YYYY-MM-DD`, `from <= to`, at most `MAX_DAYS` days. The message of a refusal is for the owner.
pub fn range(from: &str, to: &str) -> Result<(NaiveDate, NaiveDate), String> {
    let day = |name: &str, text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| format!("{name}: a day as YYYY-MM-DD, not '{text}'"));
    let (from, to) = (day("from", from)?, day("to", to)?);
    if from > to {
        return Err("from is after to".into());
    }
    if (to - from).num_days() + 1 > MAX_DAYS {
        return Err(format!("a report covers at most {MAX_DAYS} days"));
    }
    Ok((from, to))
}

impl UsageHub {
    /// The name of an account as the owner reads it: the provider's, with `(credential)` for a named key; the id for a provider that is gone.
    fn account_name(&self, account: &str) -> String {
        let (id, credential) = kagent_providers::split_account(account);
        let name = self.providers.provider(id).map_or_else(|| id.to_string(), |p| p.name);
        credential.map_or(name.clone(), |c| format!("{name} ({c})"))
    }

    pub fn report(&self, from: NaiveDate, to: NaiveDate) -> Value {
        let rows: Vec<Value> = self
            .counters
            .days(&from.format("%Y-%m-%d").to_string(), &to.format("%Y-%m-%d").to_string())
            .into_iter()
            .map(|r| {
                json!({"day": r.day, "provider": r.provider, "providerName": self.account_name(&r.provider), "model": r.model, "source": r.source,
                       "requests": r.requests, "inputTokens": r.input_tokens, "outputTokens": r.output_tokens, "costUsd": r.cost_usd,
                       "cost": r.cost, "currency": r.currency, "estimated": r.estimated, "unpriced": r.unpriced})
            })
            .collect();
        // Live voice sessions that reported no usage (usage.md section 14): they ran, their cost is unknown.
        let (f, t) = (from.format("%Y-%m-%d").to_string(), to.format("%Y-%m-%d").to_string());
        let not_reported: Vec<Value> = self
            .counters
            .live_not_reported(&f, &t)
            .into_iter()
            .map(|n| json!({"day": n.day, "session": n.session, "provider": n.provider, "providerName": self.account_name(&n.provider), "model": n.model, "seconds": n.seconds}))
            .collect();
        json!({"from": f, "to": t, "rows": rows, "liveNotReported": not_reported})
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, hub, usage};
    use super::*;
    use kagent_core::model::CallSource;

    #[test]
    fn the_range_is_checked() {
        assert!(range("2026-11-01", "2026-11-30").is_ok());
        assert!(range("2026-11-30", "2026-11-30").is_ok(), "one day");
        assert!(range("2026-11-30", "2026-11-01").unwrap_err().contains("after"));
        assert!(range("2026-13-01", "2026-11-01").unwrap_err().contains("from"));
        assert!(range("2026-11-01", "tomorrow").unwrap_err().contains("to"));
        assert!(range("2025-11-28", "2026-11-29").is_err(), "367 days");
        assert!(range("2025-11-29", "2026-11-29").is_ok(), "366 days");
    }

    #[test]
    fn the_rows_are_the_days_accounts_models_and_sources_that_had_a_request() {
        let (_d, hub, _rx) = hub();
        hub.providers.add_credential("gemini", "work", "work-key-ZZZZ-9999").unwrap();
        let c = &hub.counters;
        let mut cost = usage(10, 1);
        cost.cost = Some(0.25);
        hub.count_at(at(2026, 11, 27, 23, 59), "gemini", "flash", CallSource::Chat, &usage(100, 10));
        hub.count_at(at(2026, 11, 28, 9, 0), "gemini", "flash", CallSource::Chat, &usage(100, 10));
        hub.count_at(at(2026, 11, 28, 9, 1), "gemini", "flash", CallSource::Task, &cost);
        hub.count_at(at(2026, 11, 28, 9, 2), "gemini#work", "flash", CallSource::Chat, &usage(5, 5));
        hub.count_at(at(2026, 11, 29, 8, 0), "ollama", "qwen", CallSource::Subagent, &usage(1, 1));
        hub.count_at(at(2026, 12, 2, 8, 0), "ollama", "qwen", CallSource::Chat, &usage(9, 9));
        c.record(at(2026, 11, 28, 9, 0), "voice:openai", "stt:whisper", "voice", 0, 0, None).unwrap();
        let v = hub.report(NaiveDate::from_ymd_opt(2026, 11, 28).unwrap(), NaiveDate::from_ymd_opt(2026, 11, 29).unwrap());
        assert_eq!((v["from"].as_str(), v["to"].as_str()), (Some("2026-11-28"), Some("2026-11-29")));
        let rows = v["rows"].as_array().unwrap();
        let line = |r: &Value| format!("{} {} {} {} {}", r["day"].as_str().unwrap(), r["provider"].as_str().unwrap(), r["model"].as_str().unwrap(), r["source"].as_str().unwrap(), r["requests"]);
        assert_eq!(rows.iter().map(line).collect::<Vec<_>>(), ["2026-11-28 gemini flash chat 1", "2026-11-28 gemini flash task 1", "2026-11-28 gemini#work flash chat 1", "2026-11-29 ollama qwen subagent 1"], "the days in the range, speech left out");
        let task = &rows[1];
        assert_eq!((task["costUsd"].as_f64(), task["inputTokens"].as_u64(), task["outputTokens"].as_u64()), (Some(0.25), Some(10), Some(1)));
        assert!(rows[0]["costUsd"].is_null(), "a row with no reported cost has none, not zero");
        assert_eq!((rows[0]["unpriced"].as_u64(), task["unpriced"].as_u64(), task["currency"].as_str(), task["estimated"].as_u64()), (Some(1), Some(0), Some("USD"), Some(0)), "gemini has no price: unknown, counted apart");
        assert_eq!((rows[0]["providerName"].as_str(), rows[2]["providerName"].as_str()), (Some("Google Gemini"), Some("Google Gemini (work)")));
        let text = v.to_string();
        assert!(!text.contains("ZZZZ") && !text.contains("apiKey"), "{text}");
        let none = hub.report(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2026, 1, 31).unwrap());
        assert_eq!(none["rows"], json!([]));
    }
}
