//! `settings.desk` (factory.md section 5.2, config.md section 31): whether a ready ticket is planned at once, and the plan runs of a
//! day. Both are protected: the `settings` tool cannot change them (`settings_tool/keys.rs`).

use std::collections::BTreeMap;

use kagent_core::workflow::definition::valid_coder_model;
use serde::{Deserialize, Serialize};

use super::auto::AutoProject;
use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DeskSection {
    /// A ready ticket of kind `project` or `self` is planned at once; off: it waits for the Plan button.
    pub auto_plan: bool,
    /// Plan runs the desk starts in one local day.
    pub plans_per_day: u32,
    /// What Go starts when the owner does not pick (factory.md section 7.1); a go by voice always follows it.
    pub build: Build,
    /// The workflow of a team build: it must have a team (workflows.md section 26).
    pub team_workflow: String,
    /// The model a plan run asks for (`claude --model`, coders.md section 3.2); empty: none is named.
    pub plan_model: String,
    /// The model the implementer of a single build asks for; `auto`: the one the plan recommends; empty: the workflow's own.
    pub build_model: String,
    /// The same for a ticket marked security.
    pub security_build_model: String,
    /// A project's folder to its switch: the owner's move of a ready ticket to `todo` starts the plan (factory.md section 12.2). Default: none.
    pub auto: BTreeMap<String, AutoProject>,
}

const MAX_AUTO: usize = 100;

/// `desk.buildModel` that takes the model the plan recommends.
pub const AUTO_MODEL: &str = "auto";

/// Claude Code alone (the build of factory.md section 5.6), or the team of a workflow with a roster (section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Build {
    #[default]
    Single,
    Team,
}

impl Default for DeskSection {
    fn default() -> Self {
        Self { auto_plan: true, plans_per_day: 10, build: Build::Single, team_workflow: super::go::TEAM_WORKFLOW.into(), plan_model: "fable".into(), build_model: AUTO_MODEL.into(), security_build_model: "opus".into(), auto: BTreeMap::new() }
    }
}

impl DeskSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        if !(1..=100).contains(&self.plans_per_day) {
            return Err(SectionError::Invalid { key: "desk".into(), message: format!("plansPerDay must be between 1 and 100, not {}", self.plans_per_day) });
        }
        if !kagent_core::workflow::definition::valid_name(&self.team_workflow) {
            return Err(SectionError::Invalid { key: "desk".into(), message: "teamWorkflow must be a workflow name (lower case letters, digits and hyphens)".into() });
        }
        if self.auto.len() > MAX_AUTO {
            return Err(SectionError::Invalid { key: "desk".into(), message: format!("auto holds at most {MAX_AUTO} folders, not {}", self.auto.len()) });
        }
        if let Some(p) = self.auto.keys().find(|p| !p.starts_with('/')) {
            return Err(SectionError::Invalid { key: "desk".into(), message: format!("auto: {p:?} is not an absolute folder") });
        }
        for (name, model) in [("planModel", &self.plan_model), ("buildModel", &self.build_model), ("securityBuildModel", &self.security_build_model)] {
            if model == AUTO_MODEL && name != "buildModel" {
                return Err(SectionError::Invalid { key: "desk".into(), message: format!("{name} cannot be `auto`: only buildModel follows the plan's recommendation") });
            }
            if !model.is_empty() && !valid_coder_model(model) {
                return Err(SectionError::Invalid { key: "desk".into(), message: format!("{name} must be a model name of a coding agent (letters, digits and . _ : / @ + - only, at most 100, starting with a letter or digit) or empty") });
            }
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
        assert_eq!(s.desk_config(), DeskSection { auto_plan: true, plans_per_day: 10, build: Build::Single, team_workflow: "team-ticket".into(), plan_model: "fable".into(), build_model: "auto".into(), security_build_model: "opus".into(), auto: BTreeMap::new() });
        let mut bad = Settings::defaults();
        bad.patch(json!({"desk": {"plansPerDay": 0}})).unwrap_err();
        let mut typo = Settings::defaults();
        assert!(typo.patch(json!({"desk": {"autoPlann": false}})).is_err(), "a typo fails loudly");
        let mut ok = Settings::defaults();
        ok.patch(json!({"desk": {"autoPlan": false, "plansPerDay": 3}})).unwrap();
        assert_eq!(ok.desk_config(), DeskSection { auto_plan: false, plans_per_day: 3, ..Default::default() });
        let mut team = Settings::defaults();
        team.patch(json!({"desk": {"build": "team", "teamWorkflow": "my-crew"}})).unwrap();
        assert_eq!((team.desk_config().build, team.desk_config().team_workflow.as_str()), (Build::Team, "my-crew"));
        assert!(Settings::defaults().patch(json!({"desk": {"build": "crowd"}})).is_err());
        assert!(Settings::defaults().patch(json!({"desk": {"teamWorkflow": "../x"}})).is_err());
    }
}
