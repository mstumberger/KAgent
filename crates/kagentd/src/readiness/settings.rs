//! `settings.workflows.prReadiness` (pr-readiness.md section 3): off by default, and how many days a watch lasts. No interval, cap or
//! host is a setting: those are constants, so nothing can turn the pace up.

use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_DAYS: u32 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PrReadiness {
    /// Whether a watch may be started and whether watches are read. Off: no `gh` call at all.
    pub enabled: bool,
    /// 1..=30: a watch ends this many days after its start.
    pub max_days: u32,
}

impl Default for PrReadiness {
    fn default() -> Self {
        Self { enabled: false, max_days: DEFAULT_MAX_DAYS }
    }
}

impl PrReadiness {
    pub fn validate(&self) -> Result<(), String> {
        if (1..=30).contains(&self.max_days) {
            Ok(())
        } else {
            Err(format!("prReadiness.maxDays must be between 1 and 30, not {}", self.max_days))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::settings::Settings;

    #[test]
    fn off_by_default_and_seven_days() {
        let s = Settings::defaults();
        let r = s.workflows_config().pr_readiness;
        assert!(!r.enabled, "off by default");
        assert_eq!(r.max_days, 7);
    }

    #[test]
    fn max_days_is_checked() {
        let mut s = Settings::defaults();
        s.patch(serde_json::json!({"workflows": {"prReadiness": {"enabled": true, "maxDays": 30}}})).unwrap();
        let r = s.workflows_config().pr_readiness;
        assert!(r.enabled && r.max_days == 30);
        s.patch(serde_json::json!({"workflows": {"prReadiness": {"maxDays": 1}}})).unwrap();
        for n in [0u32, 31] {
            let e = s.patch(serde_json::json!({"workflows": {"prReadiness": {"maxDays": n}}})).unwrap_err().to_string();
            assert_eq!(e, format!("invalid settings.workflows: prReadiness.maxDays must be between 1 and 30, not {n}"));
        }
        assert_eq!(s.workflows_config().pr_readiness.max_days, 1, "a refused patch changes nothing");
    }

    #[test]
    fn an_unknown_key_fails() {
        let mut s = Settings::defaults();
        assert!(s.patch(serde_json::json!({"workflows": {"prReadiness": {"interval": 1}}})).is_err(), "no interval setting");
        assert!(s.patch(serde_json::json!({"workflows": {"prReadiness": {"host": "example.com"}}})).is_err(), "no host setting");
        assert!(!s.workflows_config().pr_readiness.enabled);
    }

    #[test]
    fn the_setting_is_protected_from_the_settings_tool() {
        use crate::settings_tool::keys::is_protected;
        assert!(is_protected("workflows.prReadiness"));
        assert!(is_protected("workflows.prReadiness.enabled"));
        assert!(is_protected("workflows.prReadiness.maxDays"));
    }
}
