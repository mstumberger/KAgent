//! `settings.coders` (config.md section 11): the default profile, the time limit of a run, the start cap, the login shell and
//! the binary of each tool. There is no key that skips a tool's own permission checks: that is a flag of a profile the owner made
//! on the screen (S36), and the `settings` tool cannot reach it (`settings_tool/keys.rs` classifies every key here).

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CodersSection {
    pub default_profile: String,
    pub timeout_min: u32,
    pub launches_per_minute: u32,
    pub login_shell: bool,
    pub claude_binary: String,
    pub agy_binary: String,
    pub opencode_binary: String,
    pub codex_binary: String,
    /// The switch of machine research by Claude Code (coders.md section 14.5).
    pub research: bool,
    /// Research runs in one local day, counted over restarts.
    pub research_per_day: u32,
    /// An edit run in a git repository gets its own worktree unless the call says (coders.md section 8.1).
    pub worktree: bool,
    /// The channels of the notice at a run's end (coders.md section 8.4).
    pub notify_desktop: bool,
    pub notify_telegram: bool,
    /// A run that ended `done` is noticed after at least this many minutes (0: always); a failure always.
    pub notify_after_min: u32,
    /// How many coder worktrees a project may have (coders.md section 8.1).
    pub max_worktrees: u32,
}

impl Default for CodersSection {
    fn default() -> Self {
        Self { default_profile: "claude-edit".into(), timeout_min: 60, launches_per_minute: 6, login_shell: false, claude_binary: String::new(), agy_binary: String::new(), opencode_binary: String::new(), codex_binary: String::new(), research: true, research_per_day: 10, worktree: true, notify_desktop: true, notify_telegram: false, notify_after_min: 2, max_worktrees: 10 }
    }
}

fn bad(message: String) -> SectionError {
    SectionError::Invalid { key: "coders".into(), message }
}

impl CodersSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        if !(1..=1440).contains(&self.timeout_min) {
            return Err(bad(format!("timeoutMin must be between 1 and 1440, not {}", self.timeout_min)));
        }
        if !(1..=30).contains(&self.launches_per_minute) {
            return Err(bad(format!("launchesPerMinute must be between 1 and 30, not {}", self.launches_per_minute)));
        }
        if !(1..=100).contains(&self.research_per_day) {
            return Err(bad(format!("researchPerDay must be between 1 and 100, not {}", self.research_per_day)));
        }
        if self.notify_after_min > 120 {
            return Err(bad(format!("notifyAfterMin must be between 0 and 120, not {}", self.notify_after_min)));
        }
        if !(1..=50).contains(&self.max_worktrees) {
            return Err(bad(format!("maxWorktrees must be between 1 and 50, not {}", self.max_worktrees)));
        }
        if self.default_profile == "in-place" {
            return Err(bad("defaultProfile `in-place` is reserved (the rule key of a run in your own checkout)".into()));
        }
        if !valid_profile_name(&self.default_profile) {
            return Err(bad(format!("defaultProfile '{}' is not a profile name (lower case letters, digits and hyphens)", self.default_profile)));
        }
        for (key, path) in [("claudeBinary", &self.claude_binary), ("agyBinary", &self.agy_binary), ("opencodeBinary", &self.opencode_binary), ("codexBinary", &self.codex_binary)] {
            if !path.is_empty() && !path.starts_with('/') {
                return Err(bad(format!("{key} must be empty (the command on PATH) or an absolute path, not '{path}'")));
            }
        }
        Ok(())
    }

    /// The binary the owner chose for a tool; empty: the command on `PATH`.
    pub fn binary(&self, tool: kagent_core::agent::children::CoderTool) -> &str {
        use kagent_core::agent::children::CoderTool::*;
        match tool {
            Claude => &self.claude_binary,
            Agy => &self.agy_binary,
            Opencode => &self.opencode_binary,
            Codex => &self.codex_binary,
        }
    }
}

/// `^[a-z0-9][a-z0-9-]{0,63}$`
pub fn valid_profile_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64 && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Settings {
    pub fn coders_config(&self) -> CodersSection {
        self.section::<CodersSection>("coders").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_section_has_its_defaults_ranges_and_typo_suggestion() {
        let mut s = Settings::defaults();
        assert_eq!(s.coders_config(), CodersSection::default(), "a missing section has the defaults");
        s.patch(json!({"coders": {"timeoutMin": 90, "claudeBinary": "/opt/claude"}})).unwrap();
        assert_eq!((s.coders_config().timeout_min, s.coders_config().claude_binary.as_str()), (90, "/opt/claude"));
        for (patch, why) in [
            (json!({"timeoutMin": 0}), "timeoutMin must be between 1 and 1440, not 0"),
            (json!({"timeoutMin": 1441}), "timeoutMin must be between 1 and 1440, not 1441"),
            (json!({"launchesPerMinute": 31}), "launchesPerMinute must be between 1 and 30, not 31"),
            (json!({"defaultProfile": "Claude Edit"}), "is not a profile name"),
            (json!({"agyBinary": "agy"}), "agyBinary must be empty"),
            (json!({"researchPerDay": 0}), "researchPerDay must be between 1 and 100, not 0"),
            (json!({"researchPerDay": 101}), "researchPerDay must be between 1 and 100, not 101"),
            (json!({"notifyAfterMin": 121}), "notifyAfterMin must be between 0 and 120, not 121"),
            (json!({"notifyAfterMin": -1}), "expected u32"),
            (json!({"worktree": "yes"}), "expected a boolean"),
            (json!({"notifyDesktop": 1}), "expected a boolean"),
            (json!({"maxWorktrees": 0}), "maxWorktrees must be between 1 and 50, not 0"),
            (json!({"defaultProfile": "in-place"}), "`in-place` is reserved"),
            (json!({"maxWorktrees": 51}), "maxWorktrees must be between 1 and 50, not 51"),
        ] {
            let err = s.patch(json!({ "coders": patch })).unwrap_err().to_string();
            assert!(err.contains(why), "{err}");
        }
        assert_eq!(s.coders_config().timeout_min, 90, "a rejected patch changes nothing");
        assert!(s.coders_config().research && s.coders_config().research_per_day == 10, "machine research is on, 10 a day, by default");
        s.patch(json!({"coders": {"research": false, "researchPerDay": 3}})).unwrap();
        assert!(!s.coders_config().research && s.coders_config().research_per_day == 3);
        assert!(crate::settings_tool::keys::is_protected("coders.research") && crate::settings_tool::keys::is_protected("coders.researchPerDay"), "the agent cannot switch it or raise the cap");
        assert!(s.patch(json!({"coders": {"timeoutMins": 5}})).unwrap_err().contains("did you mean \"timeoutMin\"?"));
        // S38 (coders.md section 8): a worktree for edit runs, the notice after 2 minutes on the desktop, not on Telegram.
        let d = CodersSection::default();
        assert_eq!((d.worktree, d.notify_desktop, d.notify_telegram, d.notify_after_min), (true, true, false, 2));
        s.patch(json!({"coders": {"worktree": false, "notifyAfterMin": 0, "notifyTelegram": true}})).unwrap();
        assert_eq!((s.coders_config().worktree, s.coders_config().notify_after_min, s.coders_config().notify_telegram), (false, 0, true));
        s.patch(json!({"coders": {"notifyAfterMin": 120}})).unwrap();
        assert!(s.patch(json!({"coders": {"notifyAfterMins": 5}})).unwrap_err().contains("did you mean \"notifyAfterMin\"?"));
        assert_eq!(d.max_worktrees, 10, "ten worktrees per project by default");
        s.patch(json!({"coders": {"maxWorktrees": 50}})).unwrap();
        for key in ["coders.maxWorktrees", "coders.worktree", "coders.notifyAfterMin", "coders.notifyDesktop", "coders.notifyTelegram"] {
            assert!(crate::settings_tool::keys::is_protected(key), "{key}");
        }
        let keys = serde_json::to_value(CodersSection::default()).unwrap();
        assert!(keys.as_object().unwrap().keys().all(|k| !k.to_lowercase().contains("skip") && !k.to_lowercase().contains("danger")), "no key skips the tool's checks: {keys}");
        assert!(s.patch(json!({"coders": 4})).unwrap_err().contains("settings.coders must be an object"));
    }

    #[test]
    fn a_value_out_of_range_is_refused_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, json!({"coders": {"launchesPerMinute": 99}}).to_string()).unwrap();
        assert!(Settings::load(&path).unwrap_err().to_string().ends_with("invalid settings.coders: launchesPerMinute must be between 1 and 30, not 99"));
    }
}
