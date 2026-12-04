//! `settings.media` (media.md section 8.3, config.md section 26): the media budgets per currency and the prices of the speech providers.
//! A protected section: only the owner sets it, on the screen.

use std::collections::BTreeMap;

use kagent_providers::price::{check_currency, parse_micro, Price};
use kagent_providers::voice::catalog;
use kagent_providers::voice::Kind;
use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

/// The limits of one currency, as decimal text; a window left out has no limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(default)]
    pub day: Option<String>,
    #[serde(default)]
    pub month: Option<String>,
}

impl Limits {
    pub fn day_micro(&self) -> Option<i64> {
        self.day.as_deref().and_then(|t| parse_micro(t).ok()).filter(|m| *m > 0)
    }

    pub fn month_micro(&self) -> Option<i64> {
        self.month.as_deref().and_then(|t| parse_micro(t).ok()).filter(|m| *m > 0)
    }

    /// A budget exists in this currency: a day or a month limit.
    pub fn is_set(&self) -> bool {
        self.day_micro().is_some() || self.month_micro().is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MediaSection {
    /// Currency code to its limits.
    pub budgets: BTreeMap<String, Limits>,
    /// `tts:<providerId>` or `stt:<providerId>` to what a request costs.
    pub speech_prices: BTreeMap<String, Price>,
}

impl MediaSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "media".into(), message };
        for (currency, limits) in &self.budgets {
            check_currency(currency).map_err(|e| bad(format!("budgets: {e}")))?;
            for (window, text) in [("day", &limits.day), ("month", &limits.month)] {
                if let Some(text) = text {
                    match parse_micro(text) {
                        Ok(m) if m > 0 => {}
                        Ok(_) => return Err(bad(format!("budgets.{currency}.{window}: a limit is above zero; remove it for no limit"))),
                        Err(e) => return Err(bad(format!("budgets.{currency}.{window}: {e}"))),
                    }
                }
            }
        }
        for (key, price) in &self.speech_prices {
            let (kind, id) = key.split_once(':').unwrap_or(("", ""));
            let (tool, kind) = match kind {
                "tts" => ("create_audio", Kind::Tts),
                "stt" => ("transcribe", Kind::Stt),
                _ => return Err(bad(format!("speechPrices: '{key}' is not tts:<provider> or stt:<provider>"))),
            };
            if !catalog::find(id).is_some_and(|e| e.does(kind)) {
                return Err(bad(format!("speechPrices: '{key}' names no speech provider of that kind")));
            }
            if !price.fits(tool) {
                return Err(bad(format!("speechPrices.{key}: {tool} cannot use a price per {:?}", price.unit).to_lowercase()));
            }
        }
        Ok(())
    }
}

impl Settings {
    /// settings.media: the budgets and the speech prices.
    pub fn media_config(&self) -> MediaSection {
        self.section::<MediaSection>("media").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn budgets_and_prices_are_read_and_checked_and_a_null_removes_one() {
        let mut s = Settings::defaults();
        assert!(s.media_config().budgets.is_empty(), "nothing is set by default");
        s.patch(json!({"media": {"budgets": {"USD": {"day": "2.00", "month": "20"}, "EUR": {"month": "5"}}, "speechPrices": {"tts:openai": {"unit": "kchars", "amount": "0.015", "currency": "USD"}}}})).unwrap();
        let m = s.media_config();
        assert_eq!((m.budgets["USD"].day_micro(), m.budgets["USD"].month_micro(), m.budgets["EUR"].day_micro()), (Some(2_000_000), Some(20_000_000), None));
        s.patch(json!({"media": {"budgets": {"EUR": null}}})).unwrap();
        assert!(!s.media_config().budgets.contains_key("EUR") && s.media_config().budgets.contains_key("USD"));
        s.patch(json!({"media": {"budgets": {"USD": {"day": null}}}})).unwrap();
        assert_eq!(s.media_config().budgets["USD"].day_micro(), None, "a null limit is no limit");
        for (bad, why) in [
            (json!({"budgets": {"usd": {"day": "1"}}}), "currency"),
            (json!({"budgets": {"USD": {"day": "0"}}}), "above zero"),
            (json!({"budgets": {"USD": {"day": "-1"}}}), "not an amount"),
            (json!({"budgets": {"USD": {"day": "1.1234567"}}}), "decimals"),
            (json!({"budgets": {"USD": {"week": "1"}}}), "week"),
            (json!({"speechPrices": {"tts:nope": {"unit": "kchars", "amount": "1", "currency": "USD"}}}), "no speech provider"),
            (json!({"speechPrices": {"stt:openai": {"unit": "kchars", "amount": "1", "currency": "USD"}}}), "cannot use"),
            (json!({"speechPrices": {"voice": {"unit": "request", "amount": "1", "currency": "USD"}}}), "not tts"),
        ] {
            let mut t = Settings::defaults();
            let err = t.patch(json!({"media": bad})).err().unwrap_or_default();
            assert!(err.contains(why), "{why}: {err}");
        }
    }
}
