//! `settings.desk` (factory.md section 5.2, config.md section 31): whether a ready ticket is planned at once, and the plan runs of a
//! day. Both are protected: the `settings` tool cannot change them (`settings_tool/keys.rs`).

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DeskSection {
    /// A ready ticket of kind `project` or `self` is planned at once; off: it waits for the Plan button.
    pub auto_plan: bool,
    /// Plan runs the desk starts in one local day.
    pub plans_per_day: u32,
}

impl Default for DeskSection {
    fn default() -> Self {
        Self { auto_plan: true, plans_per_day: 10 }
    }
}

impl DeskSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        if !(1..=100).contains(&self.plans_per_day) {
            return Err(SectionError::Invalid { key: "desk".into(), message: format!("plansPerDay must be between 1 and 100, not {}", self.plans_per_day) });
        }
        Ok(())
    }
}

impl Settings {
    pub fn desk_config(&self) -> DeskSection {
        self.section::<DeskSection>("desk").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_plan_at_once_ten_a_day_and_the_range_and_typos_are_refused() {
        let s = Settings::defaults();
        assert_eq!(s.desk_config(), DeskSection { auto_plan: true, plans_per_day: 10 });
        let mut bad = Settings::defaults();
        bad.patch(json!({"desk": {"plansPerDay": 0}})).unwrap_err();
        let mut typo = Settings::defaults();
        assert!(typo.patch(json!({"desk": {"autoPlann": false}})).is_err(), "a typo fails loudly");
        let mut ok = Settings::defaults();
        ok.patch(json!({"desk": {"autoPlan": false, "plansPerDay": 3}})).unwrap();
        assert_eq!(ok.desk_config(), DeskSection { auto_plan: false, plans_per_day: 3 });
    }
}
