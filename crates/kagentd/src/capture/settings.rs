//! settings.extension (extension.md section 3, config.md section 11): whether the browser extension may reach the daemon.

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionSection {
    /// Off: pairing and every capture route answer 403 `disabled`. Protected: the agent cannot open the door.
    pub enabled: bool,
}

impl Default for ExtensionSection {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl ExtensionSection {
    pub fn validate(&self) -> Result<(), crate::sections::SectionError> {
        Ok(())
    }
}

impl Settings {
    pub fn extension_config(&self) -> ExtensionSection {
        self.section::<ExtensionSection>("extension").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_section_has_a_default_and_a_typo_check() {
        let mut s = Settings::defaults();
        assert!(s.extension_config().enabled, "a missing section is on: no key exists until the owner pairs");
        s.patch(json!({"extension": {"enabled": false}})).unwrap();
        assert!(!s.extension_config().enabled);
        for bad in [json!({"extension": {"enabeld": false}}), json!({"extension": {"enabled": "no"}}), json!({"extension": 5})] {
            assert!(Settings::defaults().patch(bad.clone()).is_err(), "{bad}");
        }
    }
}
