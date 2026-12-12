//! `settings.spend` (spend.md section 5, config.md section 29): the spend guard's caps and its ask line, in one currency. A PROTECTED key
//! of the `settings` tool: the agent can never raise its own caps. Amounts are decimal text like the media budgets ("0.20"), above zero;
//! a key left out has the default. A rule cannot be switched off (null and 0 are refused): the owner raises it instead.

use kagent_core::agent::spend::rules::Caps;
use kagent_providers::price::{check_currency, parse_micro};
use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

fn usd() -> String {
    "USD".into()
}
fn ask() -> String {
    "0.20".into()
}
fn conversation() -> String {
    "2.00".into()
}
fn day() -> String {
    "5.00".into()
}

/// The owner's numbers (plans/token-costs.md section 5): ask over 0.20 a request, 2.00 per conversation per day, 5.00 per day, in USD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpendSection {
    #[serde(default = "usd")]
    pub currency: String,
    #[serde(default = "ask")]
    pub ask_per_request: String,
    #[serde(default = "conversation")]
    pub per_conversation_per_day: String,
    #[serde(default = "day")]
    pub per_day: String,
}

impl Default for SpendSection {
    fn default() -> Self {
        Self { currency: usd(), ask_per_request: ask(), per_conversation_per_day: conversation(), per_day: day() }
    }
}

impl SpendSection {
    /// A currency of three capital letters; each amount above zero.
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "spend".into(), message };
        check_currency(&self.currency).map_err(|e| bad(format!("currency: {e}")))?;
        for (name, text) in [("askPerRequest", &self.ask_per_request), ("perConversationPerDay", &self.per_conversation_per_day), ("perDay", &self.per_day)] {
            match parse_micro(text) {
                Ok(m) if m > 0 => {}
                Ok(_) => return Err(bad(format!("{name}: an amount above zero"))),
                Err(e) => return Err(bad(format!("{name}: {e}"))),
            }
        }
        Ok(())
    }

    /// The caps as the loop's guard reads them (micro-units).
    pub fn caps(&self) -> Caps {
        let micro = |t: &str| parse_micro(t).ok().filter(|m| *m > 0);
        Caps { currency: self.currency.clone(), ask_per_request: micro(&self.ask_per_request), per_conversation_per_day: micro(&self.per_conversation_per_day), per_day: micro(&self.per_day) }
    }
}

impl Settings {
    /// settings.spend, the defaults when it is missing or cannot be read (a file that fails validation is refused at load).
    pub fn spend_config(&self) -> SpendSection {
        self.section::<SpendSection>("spend").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_the_owner_s_numbers_and_each_key_is_checked() {
        let caps = Settings::defaults().spend_config().caps();
        assert_eq!(caps, Caps { currency: "USD".into(), ask_per_request: Some(200_000), per_conversation_per_day: Some(2_000_000), per_day: Some(5_000_000) });
        let mut s = Settings::defaults();
        s.patch(json!({"spend": {"perDay": "8.50", "askPerRequest": "1"}})).unwrap();
        let caps = s.spend_config().caps();
        assert_eq!((caps.per_day, caps.ask_per_request, caps.per_conversation_per_day), (Some(8_500_000), Some(1_000_000), Some(2_000_000)), "a key left out keeps its default");
        for bad in [json!({"askPerRequest": null}), json!({"perDay": "0"}), json!({"perDay": ""}), json!({"perDay": "-1"}), json!({"perDay": 5}), json!({"currency": "usd"}), json!({"perDai": "5"}), json!({"limit": "5"})] {
            assert!(Settings::defaults().patch(json!({"spend": bad.clone()})).is_err(), "{bad}");
        }
    }
}
