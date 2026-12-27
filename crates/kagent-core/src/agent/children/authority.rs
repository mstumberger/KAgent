//! A child never holds more than its parent (agents.md section 2c, security work): what a session, a profile and a coding agent
//! hold, and the test made before a subagent, a coder run or a workflow exists. Enforced by `start_child_in`,
//! `start_coder_tagged` and the engine's `start_run_from`; the child's own restriction is enforced on every call as before.

use std::collections::BTreeSet;

use super::super::Agent;
use super::{CoderMode, CoderProfile, Profile};

/// What somebody may use: the tool groups and whether only to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authority {
    /// `None` = every enabled group. An empty set is no group at all, never "every".
    pub groups: Option<BTreeSet<String>>,
    pub read_only: bool,
}

impl Authority {
    /// The groups of a list where an empty list means every enabled group (a profile's `toolGroups`).
    fn listed(groups: &[String], read_only: bool) -> Self {
        Self { groups: (!groups.is_empty()).then(|| groups.iter().cloned().collect()), read_only }
    }

    fn words(&self) -> String {
        match &self.groups {
            None => "every enabled tool group".into(),
            Some(groups) if groups.is_empty() => "no tool group".into(),
            Some(groups) => groups.iter().map(String::as_str).collect::<Vec<_>>().join(", "),
        }
    }
}

/// Whether `child` holds nothing that `parent` does not; `Err` is the end of a sentence that names the profile.
pub fn within(parent: &Authority, child: &Authority) -> Result<(), String> {
    let inside = match (&parent.groups, &child.groups) {
        (None, _) => true,
        // Every enabled group is more than any list.
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child.is_subset(parent),
    };
    if !inside {
        return Err(format!("holds {} and this conversation holds only {}: use a profile within them", child.words(), parent.words()));
    }
    if parent.read_only && !child.read_only {
        return Err("may change things and this conversation is read-only: use a read-only profile".into());
    }
    Ok(())
}

impl Profile {
    pub fn authority(&self) -> Authority {
        Authority::listed(&self.tool_groups, self.read_only)
    }
}

impl CoderProfile {
    /// A coding agent has its own shell and file tools, which KAgent does not see. A research run instead reads through KAgent's
    /// read-only tools of any group.
    pub fn authority(&self) -> Authority {
        let groups = (self.mode != CoderMode::Research).then(|| ["files", "shell"].map(str::to_string).into());
        Authority { groups, read_only: self.mode.reads_only() && !self.skip_permissions }
    }
}

impl Agent {
    /// What `session_id` holds: every enabled group unless it is restricted.
    pub(crate) fn authority(&self, session_id: &str) -> Authority {
        self.restriction(session_id).map_or_else(Authority::default, |r| Authority { groups: r.groups.map(|g| g.into_iter().collect()), read_only: r.read_only })
    }

    /// The refusal of a child of `parent` with the profile `name`, before the child exists.
    pub(super) fn check_within(&self, parent: &str, name: &str, child: &Authority) -> anyhow::Result<()> {
        within(&self.authority(parent), child).map_err(|why| anyhow::anyhow!("not started: profile '{name}' {why}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::CoderTool;
    use super::*;

    fn some(groups: &[&str], read_only: bool) -> Authority {
        Authority { groups: Some(groups.iter().map(|g| g.to_string()).collect()), read_only }
    }

    fn all(read_only: bool) -> Authority {
        Authority { groups: None, read_only }
    }

    #[test]
    fn a_child_is_within_only_when_groups_and_writing_are() {
        for (parent, child, ok) in [
            (all(false), all(false), true),
            (all(false), all(true), true),
            (all(false), some(&["files"], false), true),
            (some(&["files", "web"], false), some(&["files"], false), true),
            (some(&["files", "web"], false), some(&["files", "web"], true), true),
            (some(&["files", "web"], false), some(&["files", "shell"], false), false),
            // No list is every enabled group, so it never fits under a list, read-only or not.
            (some(&["files", "web"], false), all(false), false),
            (some(&["files", "web"], false), all(true), false),
            // An empty set is nothing, not everything.
            (some(&[], false), some(&["files"], false), false),
            (some(&[], false), all(false), false),
            (all(true), all(false), false),
            (all(true), some(&["files"], false), false),
            (all(true), all(true), true),
            (some(&["files"], true), some(&["files"], false), false),
        ] {
            assert_eq!(within(&parent, &child).is_ok(), ok, "{parent:?} starts {child:?}");
        }
    }

    #[test]
    fn the_refusal_names_what_both_hold() {
        assert_eq!(within(&some(&["web", "files"], false), &all(false)).unwrap_err(), "holds every enabled tool group and this conversation holds only files, web: use a profile within them");
        assert_eq!(within(&all(true), &all(false)).unwrap_err(), "may change things and this conversation is read-only: use a read-only profile");
    }

    #[test]
    fn what_the_profiles_hold() {
        assert_eq!(Profile::general().authority(), all(false));
        assert_eq!(Profile::explore().authority(), all(true));
        assert_eq!(Profile { tool_groups: vec!["web".into()], ..Profile::general() }.authority(), some(&["web"], false));
        let coder = |mode, skip_permissions| CoderProfile { name: "c".into(), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions }.authority();
        assert_eq!(coder(CoderMode::Edit, false), some(&["files", "shell"], false));
        assert_eq!(coder(CoderMode::Plan, false), some(&["files", "shell"], true));
        assert_eq!(coder(CoderMode::Plan, true), some(&["files", "shell"], false), "without the tool's own checks nothing says it only reads");
        assert_eq!(coder(CoderMode::Research, false), all(true));
    }
}
