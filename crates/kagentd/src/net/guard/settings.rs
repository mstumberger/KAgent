//! `settings.netguard` (docs/specs/network-guard.md section 9, config.md section 28). The whole section is a protected key of the
//! `settings` tool: the agent cannot switch blocking on or raise a cap. Keys arrive with the stage that reads them; N1 has `blocking`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sections::SectionError;
use crate::settings::Settings;

/// Hard caps in code: no setting goes past them.
pub const HARD_MAX_DAYS: u32 = 30;
pub const HARD_MAX_ENTRIES: u32 = 1000;
pub const HARD_PER_MINUTE: u32 = 20;
pub const HARD_PER_HOUR: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockingConfig {
    /// The kill switch (S-07): off refuses every block, quarantine and lockdown before any request.
    pub enabled: bool,
    pub default_minutes: u32,
    pub max_days: u32,
    pub max_entries: u32,
    pub per_minute: u32,
    pub per_hour: u32,
}

impl Default for BlockingConfig {
    fn default() -> Self {
        Self { enabled: false, default_minutes: 60, max_days: 7, max_entries: 200, per_minute: 5, per_hour: 30 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NetguardSection {
    pub blocking: BlockingConfig,
}

impl NetguardSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        self.blocking.check().map_err(|message| SectionError::Invalid { key: "netguard".into(), message })
    }
}

impl BlockingConfig {
    fn check(&self) -> Result<(), String> {
        if !(1..=HARD_MAX_DAYS).contains(&self.max_days) {
            return Err(format!("blocking.maxDays is 1 to {HARD_MAX_DAYS}"));
        }
        if !(1..=self.max_days * 1440).contains(&self.default_minutes) {
            return Err("blocking.defaultMinutes is 1 to maxDays * 1440".into());
        }
        if !(1..=HARD_MAX_ENTRIES).contains(&self.max_entries) {
            return Err(format!("blocking.maxEntries is 1 to {HARD_MAX_ENTRIES}"));
        }
        if !(1..=HARD_PER_MINUTE).contains(&self.per_minute) {
            return Err(format!("blocking.perMinute is 1 to {HARD_PER_MINUTE}"));
        }
        if !(self.per_minute..=HARD_PER_HOUR).contains(&self.per_hour) {
            return Err(format!("blocking.perHour is perMinute to {HARD_PER_HOUR}"));
        }
        Ok(())
    }
}

/// The blocking settings the guard runs with. G5: the old `mikrotik.containment`, read nowhere before, is the default of
/// `blocking.enabled` when it is true and the new key is absent. A section that does not validate counts as blocking off.
pub fn blocking(s: &Settings) -> BlockingConfig {
    let Ok(section) = s.section::<NetguardSection>("netguard") else { return BlockingConfig::default() };
    if section.validate().is_err() {
        return BlockingConfig::default();
    }
    let mut b = section.blocking;
    let set = s.extra.get("netguard").and_then(|n| n.get("blocking")).and_then(|b| b.get("enabled")).is_some();
    if !set && s.extra.get("mikrotik").and_then(|m| m.get("containment")).and_then(Value::as_bool) == Some(true) {
        b.enabled = true;
    }
    b
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn with(v: Value) -> Settings {
        let mut s = Settings::defaults();
        s.patch(v).unwrap();
        s
    }

    #[test]
    fn off_by_default_and_the_old_containment_key_is_its_default() {
        assert_eq!(blocking(&Settings::defaults()), BlockingConfig::default());
        assert!(!blocking(&Settings::defaults()).enabled);
        assert!(blocking(&with(json!({"mikrotik": {"containment": true}}))).enabled);
        assert!(!blocking(&with(json!({"mikrotik": {"containment": true}, "netguard": {"blocking": {"enabled": false}}}))).enabled);
        assert!(blocking(&with(json!({"netguard": {"blocking": {"enabled": true}}}))).enabled);
    }

    #[test]
    fn caps_past_the_hard_caps_and_unknown_keys_are_refused() {
        let mut s = Settings::defaults();
        for bad in [
            json!({"netguard": {"blocking": {"maxDays": 31}}}),
            json!({"netguard": {"blocking": {"maxEntries": 1001}}}),
            json!({"netguard": {"blocking": {"perMinute": 21}}}),
            json!({"netguard": {"blocking": {"perHour": 201}}}),
            json!({"netguard": {"blocking": {"perMinute": 10, "perHour": 5}}}),
            json!({"netguard": {"blocking": {"defaultMinutes": 0}}}),
            json!({"netguard": {"blocking": {"autoTemporary": true}}}),
        ] {
            assert!(s.patch(bad.clone()).is_err(), "{bad}");
        }
        assert!(s.patch(json!({"netguard": {"blocking": {"maxDays": 30, "maxEntries": 1000}}})).is_ok());
    }
}
