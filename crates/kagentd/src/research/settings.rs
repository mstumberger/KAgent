//! `settings.research` (research.md section 7). A PROTECTED key of the `settings` tool: the agent can neither allow itself unattended
//! research nor raise what one may cost.

use kagent_core::research::Depth;
use kagent_providers::price::parse_micro;
use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ResearchSection {
    /// The depth of a research that names none.
    pub depth: Depth,
    /// The most one unattended research may cost, in the currency of `settings.spend`; "0": none is started.
    pub unattended_cost: String,
}

impl Default for ResearchSection {
    fn default() -> Self {
        Self { depth: Depth::Normal, unattended_cost: "0".into() }
    }
}

impl ResearchSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        parse_micro(&self.unattended_cost).map(|_| ()).map_err(|e| SectionError::Invalid { key: "research".into(), message: format!("unattendedCost: {e}") })
    }

    /// Micro-units; none while unattended work may not research.
    pub fn unattended_micro(&self) -> Option<i64> {
        parse_micro(&self.unattended_cost).ok().filter(|m| *m > 0)
    }
}

impl Settings {
    pub fn research_config(&self) -> ResearchSection {
        self.section::<ResearchSection>("research").unwrap_or_default()
    }
}
