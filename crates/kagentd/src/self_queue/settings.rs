//! `settings.selfQueue` (factory.md section 10.9, config.md section 33): the weekend schedule (OFF until the owner turns it on: it spends his
//! Claude Code subscription while he is away), its day and hour, and the caps. Protected: the `settings` tool cannot change it.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Day {
    #[default]
    Saturday,
    Sunday,
}

impl Day {
    pub fn word(self) -> &'static str {
        match self {
            Self::Saturday => "saturday",
            Self::Sunday => "sunday",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SelfSection {
    /// The weekend schedule runs. Default off.
    pub enabled: bool,
    pub day: Day,
    /// `HH:MM`, local time.
    pub at: String,
    /// Self tickets one run plans (1..10).
    pub plans_per_weekend: u32,
    /// Self builds started in one local day (1..10); one at a time always.
    pub builds_per_day: u32,
}

impl Default for SelfSection {
    fn default() -> Self {
        Self { enabled: false, day: Day::Saturday, at: "08:00".into(), plans_per_weekend: 10, builds_per_day: 3 }
    }
}

/// `HH:MM` with an hour of 0..23 and a minute of 0..59.
fn valid_at(at: &str) -> bool {
    let Some((h, m)) = at.split_once(':') else { return false };
    h.len() == 2 && m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60)
}

impl SelfSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "selfQueue".into(), message };
        if !valid_at(&self.at) {
            return Err(bad(format!("at must be HH:MM, not '{}'", self.at)));
        }
        if !(1..=10).contains(&self.plans_per_weekend) {
            return Err(bad(format!("plansPerWeekend must be between 1 and 10, not {}", self.plans_per_weekend)));
        }
        if !(1..=10).contains(&self.builds_per_day) {
            return Err(bad(format!("buildsPerDay must be between 1 and 10, not {}", self.builds_per_day)));
        }
        Ok(())
    }

    /// The schedule in the words of the tasks module's parser.
    pub fn schedule_text(&self) -> String {
        format!("every {} {}", self.day.word(), self.at)
    }
}

impl Settings {
    pub fn self_queue_config(&self) -> SelfSection {
        self.section::<SelfSection>("selfQueue").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_default_is_off_saturday_at_eight_ten_plans_three_builds_and_the_ranges_and_typos_are_refused() {
        assert_eq!(Settings::defaults().self_queue_config(), SelfSection { enabled: false, day: Day::Saturday, at: "08:00".into(), plans_per_weekend: 10, builds_per_day: 3 });
        for bad in [json!({"at": "8:00"}), json!({"at": "24:00"}), json!({"day": "friday"}), json!({"plansPerWeekend": 11}), json!({"plansPerWeekend": 0}), json!({"buildsPerDay": 0}), json!({"buildsPerDay": 11}), json!({"enable": true})] {
            assert!(Settings::defaults().patch(json!({"selfQueue": bad.clone()})).is_err(), "{bad}");
        }
        let mut ok = Settings::defaults();
        ok.patch(json!({"selfQueue": {"enabled": true, "day": "sunday", "at": "07:30", "plansPerWeekend": 4, "buildsPerDay": 1}})).unwrap();
        let c = ok.self_queue_config();
        assert_eq!((c.enabled, c.day, c.at.as_str(), c.plans_per_weekend, c.builds_per_day), (true, Day::Sunday, "07:30", 4, 1));
        assert_eq!(c.schedule_text(), "every sunday 07:30");
    }
}
