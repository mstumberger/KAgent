//! `settings.markets` (markets.md section 2). The whole section is a protected key of the `settings` tool: what is fetched, what may leave
//! the machine and which channel is used are the owner's, on the screen. There is no field that could hold an exchange or broker key.

use serde::{Deserialize, Serialize};

use super::types::Urgency;
use super::urgency::{default_rules, UrgencyRule};
use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Threshold {
    /// A move of this many percent (0.5..=50) ...
    pub pct: f64,
    /// ... within this many hours (1..=168).
    pub hours: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Thresholds {
    pub crypto: Threshold,
    pub stock: Threshold,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { crypto: Threshold { pct: 7.0, hours: 1 }, stock: Threshold { pct: 4.0, hours: 24 } }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomFeed {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "news")]
    pub kind: String,
}

fn news() -> String {
    "news".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FeedsSection {
    /// Ids of starter feeds the owner switched off.
    pub disabled: Vec<String>,
    pub custom: Vec<CustomFeed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channels {
    pub telegram: bool,
    pub desktop: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelsSection {
    pub now: Channels,
    pub soon: Channels,
    pub digest: Channels,
}

impl Default for ChannelsSection {
    fn default() -> Self {
        Self { now: Channels { telegram: true, desktop: true }, soon: Channels { telegram: true, desktop: false }, digest: Channels { telegram: true, desktop: false } }
    }
}

impl ChannelsSection {
    pub fn of(&self, urgency: Urgency) -> Channels {
        match urgency {
            Urgency::Now => self.now,
            Urgency::Soon => self.soon,
            _ => self.digest,
        }
    }
}

/// Holdings totals in one currency with the ECB reference rates (markets.md section 14.11). Off until the owner turns it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FxSection {
    pub enabled: bool,
    /// The currency of the one total: three capital letters, `EUR` or one the ECB publishes.
    pub currency: String,
}

impl Default for FxSection {
    fn default() -> Self {
        Self { enabled: false, currency: "EUR".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct MarketsSection {
    /// Off until the owner switches it on, on the screen.
    pub enabled: bool,
    pub feeds: FeedsSection,
    pub thresholds: Thresholds,
    pub rules: Vec<UrgencyRule>,
    pub channels: ChannelsSection,
    /// A `now` alert is also spoken (a live voice session, else the speech provider).
    pub spoken_alerts: bool,
    /// `HH:MM-HH:MM`: every market alert is held, `now` too.
    pub quiet_hours: String,
    /// `HH:MM`: the evening summary.
    pub evening_at: String,
    pub max_now_per_hour: u32,
    /// Classify with an installed local model.
    pub local_model: bool,
    /// With no local model, a cloud model may classify the headline alone.
    pub cloud_headlines: bool,
    pub fx: FxSection,
}

impl Default for MarketsSection {
    fn default() -> Self {
        Self {
            enabled: false,
            feeds: FeedsSection::default(),
            thresholds: Thresholds::default(),
            rules: default_rules(),
            channels: ChannelsSection::default(),
            spoken_alerts: false,
            quiet_hours: "23:00-07:00".into(),
            evening_at: "18:00".into(),
            max_now_per_hour: 3,
            local_model: true,
            cloud_headlines: false,
            fx: FxSection::default(),
        }
    }
}

fn threshold(name: &str, t: &Threshold) -> Result<(), String> {
    if !(0.5..=50.0).contains(&t.pct) || !(1..=168).contains(&t.hours) {
        return Err(format!("thresholds.{name}: pct 0.5 to 50 and hours 1 to 168"));
    }
    Ok(())
}

impl MarketsSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        self.check().map_err(|message| SectionError::Invalid { key: "markets".into(), message })
    }

    fn check(&self) -> Result<(), String> {
        threshold("crypto", &self.thresholds.crypto)?;
        threshold("stock", &self.thresholds.stock)?;
        if !(1..=20).contains(&self.max_now_per_hour) {
            return Err("maxNowPerHour is 1 to 20".into());
        }
        if crate::watch::parse_quiet(&self.quiet_hours).is_none_or(|(a, b)| a >= 1440 || b >= 1440) {
            return Err("quietHours is like 23:00-07:00".into());
        }
        if chrono::NaiveTime::parse_from_str(&self.evening_at, "%H:%M").is_err() {
            return Err("eveningAt is a time like 18:00".into());
        }
        if self.fx.currency.len() != 3 || !self.fx.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("fx.currency is three capital letters, like EUR".into());
        }
        if self.feeds.custom.len() > 20 || self.feeds.disabled.len() > 100 {
            return Err("at most 20 own feeds".into());
        }
        let mut ids = std::collections::HashSet::new();
        for f in &self.feeds.custom {
            let ok_id = !f.id.is_empty() && f.id.len() <= 40 && f.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !ok_id || !ids.insert(f.id.clone()) || super::feeds::starter().iter().any(|s| s.id == f.id) {
                return Err(format!("feed id \"{}\" is empty, repeated, or has odd characters", f.id));
            }
            if f.name.trim().is_empty() || f.name.len() > 80 || !matches!(f.kind.as_str(), "news" | "central_bank" | "regulator" | "crypto") {
                return Err(format!("feed \"{}\": a name (80 characters) and a kind (news, central_bank, regulator, crypto)", f.id));
            }
            crate::web::check_feed_url(&f.url).map_err(|why| format!("feed \"{}\": {why}", f.id))?;
        }
        super::urgency::validate(&self.rules)
    }
}

impl Settings {
    /// The section as the module reads it (the defaults when it is missing or invalid).
    pub fn markets_config(&self) -> MarketsSection {
        self.section::<MarketsSection>("markets").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_is_off_and_quiet_by_default() {
        let c = Settings::defaults().markets_config();
        assert!(!c.enabled && !c.spoken_alerts && !c.cloud_headlines, "nothing runs, speaks or reaches a cloud model until the owner says so");
        assert_eq!((c.max_now_per_hour, c.quiet_hours.as_str()), (3, "23:00-07:00"));
        assert_eq!((c.thresholds.crypto.pct, c.thresholds.crypto.hours, c.thresholds.stock.pct, c.thresholds.stock.hours), (7.0, 1, 4.0, 24));
    }

    #[test]
    fn a_bad_value_a_typo_or_a_trading_key_field_is_refused() {
        let mut s = Settings::defaults();
        for patch in [
            json!({"markets": {"thresholds": {"crypto": {"pct": 0.1, "hours": 1}}}}),
            json!({"markets": {"maxNowPerHour": 0}}),
            json!({"markets": {"quietHours": "late"}}),
            json!({"markets": {"eveningAt": "evening"}}),
            json!({"markets": {"enabeld": true}}),
            json!({"markets": {"apiKey": "x"}}),
            json!({"markets": {"exchangeKey": "x", "tradingKey": "y"}}),
            json!({"markets": {"feeds": {"custom": [{"id": "a", "name": "A", "url": "ftp://x/y"}]}}}),
            json!({"markets": {"feeds": {"custom": [{"id": "a", "name": "A", "url": "http://127.0.0.1/rss"}]}}}),
            json!({"markets": {"feeds": {"custom": [{"id": "a", "name": "A", "url": "https://x.example/rss", "secret": 1}]}}}),
            json!({"markets": {"rules": [{"id": "x", "urgency": "now"}]}}),
        ] {
            assert!(s.patch(patch.clone()).is_err(), "{patch}");
        }
        assert_eq!(s, Settings::defaults());
        s.patch(json!({"markets": {"enabled": true, "feeds": {"custom": [{"id": "mine", "name": "Mine", "url": "https://x.example/rss"}]}}})).unwrap();
        assert!(s.markets_config().enabled);
    }

    #[test]
    fn no_field_can_hold_a_trading_key() {
        // The section's own field names: none is a key, a secret or an exchange (markets.md section 1).
        fn keys(v: &serde_json::Value, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Object(m) => m.iter().for_each(|(k, v)| {
                    out.push(k.to_lowercase());
                    keys(v, out);
                }),
                serde_json::Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
                _ => {}
            }
        }
        let mut names = Vec::new();
        keys(&serde_json::to_value(MarketsSection::default()).unwrap(), &mut names);
        for word in ["key", "secret", "exchange", "broker", "trading", "withdraw", "token", "password"] {
            assert!(!names.iter().any(|n| n.contains(word)), "a field named like {word}: {names:?}");
        }
    }
}
