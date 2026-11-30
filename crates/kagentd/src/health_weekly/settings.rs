//! `settings.health.weekly` (health.md section 9.2, config.md section 25).

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Day {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    #[default]
    Sunday,
}

impl Day {
    pub fn word(self) -> &'static str {
        match self {
            Self::Monday => "monday",
            Self::Tuesday => "tuesday",
            Self::Wednesday => "wednesday",
            Self::Thursday => "thursday",
            Self::Friday => "friday",
            Self::Saturday => "saturday",
            Self::Sunday => "sunday",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WeeklySection {
    pub enabled: bool,
    pub day: Day,
    pub hour: u32,
    pub crashes_per_week: u32,
    pub failed_units: u32,
    pub disk_free_percent: u32,
    pub journal_errors_per_day: u32,
    pub clean_own_temp: bool,
}

impl Default for WeeklySection {
    fn default() -> Self {
        Self { enabled: false, day: Day::Sunday, hour: 10, crashes_per_week: 3, failed_units: 1, disk_free_percent: 10, journal_errors_per_day: 200, clean_own_temp: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthSection {
    pub weekly: WeeklySection,
}

impl WeeklySection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let ranges = [
            ("hour", self.hour, 0, 23),
            ("crashesPerWeek", self.crashes_per_week, 1, 1000),
            ("failedUnits", self.failed_units, 1, 1000),
            ("diskFreePercent", self.disk_free_percent, 1, 90),
            ("journalErrorsPerDay", self.journal_errors_per_day, 1, 1_000_000),
        ];
        for (key, value, lo, hi) in ranges {
            if !(lo..=hi).contains(&value) {
                return Err(SectionError::Invalid { key: format!("health.weekly.{key}"), message: format!("must be between {lo} and {hi}, not {value}") });
            }
        }
        Ok(())
    }

    pub fn thresholds(&self) -> kagent_core::health::weekly::Thresholds {
        kagent_core::health::weekly::Thresholds {
            crashes_per_week: self.crashes_per_week,
            failed_units: self.failed_units,
            disk_free_percent: self.disk_free_percent,
            journal_errors_per_day: self.journal_errors_per_day,
        }
    }

    /// The schedule in words, as the task parser takes it: `every sunday 10:00`.
    pub fn schedule_text(&self) -> String {
        format!("every {} {:02}:00", self.day.word(), self.hour)
    }
}

impl HealthSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        self.weekly.validate()
    }
}

impl Settings {
    /// settings.health.
    pub fn health_config(&self) -> HealthSection {
        self.section::<HealthSection>("health").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_the_ranges_and_the_words() {
        let d = WeeklySection::default();
        assert!(!d.enabled && d.day == Day::Sunday && d.hour == 10 && d.clean_own_temp);
        assert_eq!((d.crashes_per_week, d.failed_units, d.disk_free_percent, d.journal_errors_per_day), (3, 1, 10, 200));
        assert_eq!(d.schedule_text(), "every sunday 10:00");
        assert!(d.validate().is_ok());
        for (key, bad) in [("hour", 24), ("crashesPerWeek", 0), ("failedUnits", 0), ("diskFreePercent", 91), ("diskFreePercent", 0), ("journalErrorsPerDay", 0), ("journalErrorsPerDay", 1_000_001)] {
            let mut s = Settings::defaults();
            s.extra.insert("health".into(), json!({"weekly": {key: bad}}));
            let e = s.validate_sections().unwrap_err().to_string();
            assert!(e.contains(&format!("health.weekly.{key}")) && e.contains("must be between"), "{key}={bad}: {e}");
        }
        for ok in [json!({"hour": 0}), json!({"hour": 23, "day": "friday"}), json!({"diskFreePercent": 90, "crashesPerWeek": 1000})] {
            let mut s = Settings::defaults();
            s.extra.insert("health".into(), json!({"weekly": ok}));
            assert!(s.validate_sections().is_ok(), "{ok}");
        }
    }

    #[test]
    fn a_misspelt_key_a_bad_day_and_a_wrong_type_are_refused() {
        for bad in [json!({"hours": 3}), json!({"day": "someday"}), json!({"hour": "ten"}), json!({"enabled": "yes"})] {
            let mut s = Settings::defaults();
            s.extra.insert("health".into(), json!({"weekly": bad}));
            assert!(s.validate_sections().is_err(), "{bad}");
        }
        let mut s = Settings::defaults();
        s.extra.insert("health".into(), json!({"weeky": {}}));
        assert!(s.validate_sections().unwrap_err().to_string().contains("did you mean \"weekly\"?"));
    }
}
