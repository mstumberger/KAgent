//! settings.agents (agent-integration.md section 6): the default of what an outside agent's token may read and propose.

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AllowSection {
    /// Tool groups an agent may call (read-only calls). Empty: `settings.mcpToolGroups`, else the built-in default.
    pub read: Vec<String>,
    /// Tool groups an agent may propose changes in. Empty: the built-in default.
    pub propose: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentsSection {
    /// Protected: only the screen changes it.
    pub allow: AllowSection,
}

impl AgentsSection {
    pub fn validate(&self) -> Result<(), crate::sections::SectionError> {
        Ok(())
    }
}

impl Settings {
    pub fn agents_config(&self) -> AgentsSection {
        self.section::<AgentsSection>("agents").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_section_has_a_default_and_a_typo_check() {
        let mut s = Settings::defaults();
        assert_eq!(s.agents_config(), AgentsSection::default());
        s.patch(json!({"agents": {"allow": {"propose": ["services"]}}})).unwrap();
        assert_eq!(s.agents_config().allow.propose, ["services"]);
        for bad in [json!({"agents": {"alow": {}}}), json!({"agents": {"allow": {"read": "files"}}}), json!({"agents": 5})] {
            assert!(Settings::defaults().patch(bad.clone()).is_err(), "{bad}");
        }
    }
}
