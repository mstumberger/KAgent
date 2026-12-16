//! `settings.review` (factory.md section 9.6, config.md section 32): whether the session review may be started, and how many sessions a
//! day are sent to Claude Code. Protected: the `settings` tool cannot change it (`settings_tool/keys.rs`).

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewSection {
    /// Off: every start is refused.
    pub enabled: bool,
    /// Sessions sent to Claude Code in one local day.
    pub sessions_per_day: u32,
}

impl Default for ReviewSection {
    fn default() -> Self {
        Self { enabled: true, sessions_per_day: 10 }
    }
}

impl ReviewSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        if !(1..=100).contains(&self.sessions_per_day) {
            return Err(SectionError::Invalid { key: "review".into(), message: format!("sessionsPerDay must be between 1 and 100, not {}", self.sessions_per_day) });
        }
        Ok(())
    }
}

impl Settings {
    pub fn review_config(&self) -> ReviewSection {
        self.section::<ReviewSection>("review").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_on_and_ten_a_day_and_the_range_and_typos_are_refused() {
        assert_eq!(Settings::defaults().review_config(), ReviewSection { enabled: true, sessions_per_day: 10 });
        assert!(Settings::defaults().patch(json!({"review": {"sessionsPerDay": 0}})).is_err());
        assert!(Settings::defaults().patch(json!({"review": {"sessionsPerDay": 101}})).is_err());
        assert!(Settings::defaults().patch(json!({"review": {"enable": false}})).is_err(), "a typo fails loudly");
        let mut ok = Settings::defaults();
        ok.patch(json!({"review": {"enabled": false, "sessionsPerDay": 3}})).unwrap();
        assert_eq!(ok.review_config(), ReviewSection { enabled: false, sessions_per_day: 3 });
    }
}
