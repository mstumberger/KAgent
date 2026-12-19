//! `settings.tickets.jiraMirror` (tickets.md section 16.1, config.md section 31c): whether the owner may mirror a ticket to a Jira issue, and
//! where. PROTECTED (`tickets.jiraMirror` in the `settings` tool's `PROTECTED_KEYS`): the agent can neither switch it on nor change the
//! project. Off by default.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct JiraMirror {
    /// The pane offers the mirror and the routes accept it. Off by default.
    pub enabled: bool,
    /// The Jira project key the issues are made in (`[A-Z][A-Z0-9]{1,9}`); required while enabled.
    pub project: String,
    /// The issue type's name.
    pub issue_type: String,
}

impl Default for JiraMirror {
    fn default() -> Self {
        Self { enabled: false, project: String::new(), issue_type: "Task".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TicketsSection {
    pub jira_mirror: JiraMirror,
}

/// A Jira project key: an upper-case letter, then 1 to 9 upper-case letters or digits.
pub fn project_key_ok(p: &str) -> bool {
    let b = p.as_bytes();
    (2..=10).contains(&b.len()) && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

impl TicketsSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: &str| Err(SectionError::Invalid { key: "tickets.jiraMirror".into(), message: message.into() });
        let m = &self.jira_mirror;
        if !m.project.is_empty() && !project_key_ok(&m.project) {
            return bad("project is a Jira project key like KA (an upper-case letter, then 1 to 9 upper-case letters or digits)");
        }
        if m.enabled && m.project.is_empty() {
            return bad("set the project before switching the mirror on");
        }
        let n = m.issue_type.chars().count();
        if !(1..=60).contains(&n) || m.issue_type.chars().any(char::is_control) || m.issue_type.trim() != m.issue_type {
            return bad("issueType is the name of an issue type: 1 to 60 characters, no control character, no leading or trailing space");
        }
        Ok(())
    }
}

impl Settings {
    /// The mirror's setting; the default (off) when the section cannot be read.
    pub fn jira_mirror(&self) -> JiraMirror {
        self.section::<TicketsSection>("tickets").map(|s| s.jira_mirror).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_mirror_is_off_by_default() {
        let s = Settings::defaults();
        assert_eq!(s.jira_mirror(), JiraMirror { enabled: false, project: String::new(), issue_type: "Task".into() });
        assert!(TicketsSection::default().validate().is_ok());
    }

    #[test]
    fn typos_bad_keys_and_an_empty_project_fail() {
        let mut s = Settings::defaults();
        assert!(s.patch(json!({"tickets": {"jiraMirror": {"enabeld": true}}})).is_err(), "a typo fails loudly");
        assert!(s.patch(json!({"tickets": {"jiraMiror": {}}})).is_err());
        assert!(s.patch(json!({"tickets": {"jiraMirror": {"enabled": true}}})).is_err(), "on without a project");
        for bad in ["ka", "K", "KA-1", "K A", "ABCDEFGHIJK", "1KA", "KA\""] {
            assert!(s.patch(json!({"tickets": {"jiraMirror": {"project": bad}}})).is_err(), "{bad}");
        }
        for bad in ["", " Task", "Ta\nsk", &"x".repeat(61)] {
            assert!(s.patch(json!({"tickets": {"jiraMirror": {"issueType": bad}}})).is_err(), "{bad:?}");
        }
        s.patch(json!({"tickets": {"jiraMirror": {"enabled": true, "project": "KA2", "issueType": "Story"}}})).unwrap();
        assert_eq!(s.jira_mirror(), JiraMirror { enabled: true, project: "KA2".into(), issue_type: "Story".into() });
    }
}
