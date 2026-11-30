//! `settings.tracker.evidence` (time-tracker.md section 11.3): one switch per collector, all off, and two limits.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceSection {
    pub git: bool,
    pub shell: bool,
    pub ide: bool,
    pub browser: bool,
    pub agents: bool,
    pub huddles: bool,
    pub gh: bool,
    pub microphone: bool,
    /// At most this many items a day per collector (10..=2000).
    pub max_items: u32,
    /// A program a collector starts gets this many seconds (1..=60).
    pub timeout_sec: u32,
}

impl Default for EvidenceSection {
    fn default() -> Self {
        Self { git: false, shell: false, ide: false, browser: false, agents: false, huddles: false, gh: false, microphone: false, max_items: 200, timeout_sec: 10 }
    }
}

impl EvidenceSection {
    /// Whether the collector of that name is switched on.
    pub fn on(&self, name: &str) -> bool {
        match name {
            "git" => self.git,
            "shell" => self.shell,
            "ide" => self.ide,
            "browser" => self.browser,
            "agents" => self.agents,
            "huddles" => self.huddles,
            "gh" => self.gh,
            "microphone" => self.microphone,
            _ => false,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if !(10..=2000).contains(&self.max_items) {
            return Err(format!("evidence.maxItems must be between 10 and 2000, not {}", self.max_items));
        }
        if !(1..=60).contains(&self.timeout_sec) {
            return Err(format!("evidence.timeoutSec must be between 1 and 60, not {}", self.timeout_sec));
        }
        Ok(())
    }
}
