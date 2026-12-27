//! `settings.workflows` (config.md section 17): how many workflow runs are active at once.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

pub const DEFAULT_MAX_RUNS: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkflowsSection {
    /// 1..=4.
    pub max_runs: u32,
    /// A task parked for a usage limit goes on by itself after the reset (workflows.md section 13.3).
    pub continue_after_limit: bool,
    /// Evaluation sets and backtest (workflows.md section 32).
    pub backtest: BacktestSection,
    /// The push step (workflows.md section 30.3): off by default, the prefix and the protected branches.
    pub push: kagent_core::workflow::push_names::PushPolicy,
    /// Watching a pushed task's pull request, read only (pr-readiness.md section 3): off by default.
    pub pr_readiness: crate::readiness::settings::PrReadiness,
}

impl Default for WorkflowsSection {
    fn default() -> Self {
        Self { max_runs: DEFAULT_MAX_RUNS, continue_after_limit: true, backtest: Default::default(), push: Default::default(), pr_readiness: Default::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BacktestSection {
    /// The free space a replay needs, in GB: 10 to 500.
    pub min_free_gb: u32,
}

impl Default for BacktestSection {
    fn default() -> Self {
        Self { min_free_gb: 60 }
    }
}

impl WorkflowsSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        (1..=4).contains(&self.max_runs).then_some(()).ok_or_else(|| SectionError::Invalid { key: "workflows".into(), message: format!("maxRuns must be between 1 and 4, not {}", self.max_runs) })?;
        (10..=500).contains(&self.backtest.min_free_gb).then_some(()).ok_or_else(|| SectionError::Invalid { key: "workflows".into(), message: format!("backtest.minFreeGb must be between 10 and 500, not {}", self.backtest.min_free_gb) })?;
        self.push.validate().map_err(|message| SectionError::Invalid { key: "workflows".into(), message })?;
        self.pr_readiness.validate().map_err(|message| SectionError::Invalid { key: "workflows".into(), message })
    }
}

impl Settings {
    pub fn workflows_config(&self) -> WorkflowsSection {
        self.section::<WorkflowsSection>("workflows").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_has_a_default_and_a_range() {
        let mut s = Settings::defaults();
        assert_eq!(s.workflows_config().max_runs, 2);
        s.patch(serde_json::json!({"workflows": {"maxRuns": 4}})).unwrap();
        assert_eq!(s.workflows_config().max_runs, 4);
        assert!(s.workflows_config().continue_after_limit, "on by default");
        s.patch(serde_json::json!({"workflows": {"continueAfterLimit": false}})).unwrap();
        assert!(!s.workflows_config().continue_after_limit);
        for n in [0u32, 5] {
            assert_eq!(s.patch(serde_json::json!({"workflows": {"maxRuns": n}})).unwrap_err().to_string(), format!("invalid settings.workflows: maxRuns must be between 1 and 4, not {n}"));
        }
        assert!(s.patch(serde_json::json!({"workflows": {"maxRun": 2}})).unwrap_err().contains("did you mean \"maxRuns\"?"));
        assert!(s.validate_sections().is_ok());
    }

    #[test]
    fn the_free_space_floor_of_a_backtest_is_60_and_has_a_range() {
        let mut s = Settings::defaults();
        assert_eq!(s.workflows_config().backtest.min_free_gb, 60);
        s.patch(serde_json::json!({"workflows": {"backtest": {"minFreeGb": 200}}})).unwrap();
        assert_eq!(s.workflows_config().backtest.min_free_gb, 200);
        for n in [9u32, 501] {
            assert_eq!(s.patch(serde_json::json!({"workflows": {"backtest": {"minFreeGb": n}}})).unwrap_err().to_string(), format!("invalid settings.workflows: backtest.minFreeGb must be between 10 and 500, not {n}"));
        }
        assert!(s.patch(serde_json::json!({"workflows": {"backtest": {"minFree": 20}}})).is_err(), "an unknown key fails");
    }

    #[test]
    fn pushing_is_off_by_default_and_checked() {
        let mut s = Settings::defaults();
        let push = s.workflows_config().push;
        assert!(!push.enabled && push.prefix == "kagent/" && push.protected.is_empty());
        s.patch(serde_json::json!({"workflows": {"push": {"enabled": true, "protected": ["prod"]}}})).unwrap();
        let push = s.workflows_config().push;
        assert!(push.enabled && push.patterns().contains(&"main".to_string()) && push.patterns().contains(&"prod".to_string()));
        assert!(s.patch(serde_json::json!({"workflows": {"push": {"prefix": "main"}}})).unwrap_err().to_string().contains("push.prefix"));
        assert!(s.patch(serde_json::json!({"workflows": {"push": {"protected": ["a..b"]}}})).unwrap_err().to_string().contains("push.protected[0]"));
        assert!(s.patch(serde_json::json!({"workflows": {"push": {"force": true}}})).is_err(), "an unknown key fails");
    }
}
