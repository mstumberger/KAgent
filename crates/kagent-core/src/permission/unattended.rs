//! Work nobody attends (a goal turn, session-goal.md section 6): it is judged by the rules of `ask` whatever the permission mode is, so no
//! mode lets it run what the owner would have been asked about. Three marks, all in memory only:
//! - the conversation whose goal turn runs now, set by the goal's driver for the length of that turn;
//! - a conversation that was started by unattended work (a subagent, a coding agent's run): marked when it is made and for as long as the
//!   daemon runs, so it stays judged this way after the turn that started it has ended;
//! - a conversation whose running turn was started by the report of such a child.
//!
//! Every reader of the permission mode that decides about a call asks `mode_for`, never `mode`.

use super::{PermissionEngine, PermissionMode};

/// Why a call that widens what runs later asks in unattended work.
pub const STARTS_LATER: &str = "this starts or changes work that runs later: in a turn nobody attends it needs the owner";

#[derive(Default)]
pub(super) struct Marks {
    /// The conversations whose goal turn runs.
    turns: std::collections::HashSet<String>,
    /// A conversation started by unattended work, with the conversation that started it.
    born: std::collections::HashMap<String, String>,
    /// The conversations whose running turn a report of such a child started.
    reports: std::collections::HashSet<String>,
}

impl PermissionEngine {
    /// Mark the running turn of `session_id` as one nobody attends, or take the mark off when it ended.
    pub fn set_unattended(&self, session_id: &str, unattended: bool) {
        let mut marks = self.unattended.write().unwrap();
        if unattended {
            marks.turns.insert(session_id.to_string());
        } else {
            marks.turns.remove(session_id);
        }
    }

    /// `child` is being started by `parent`: when the parent's work is unattended now, so is the child, to its end. Called before the
    /// child's first request.
    pub fn child_starts(&self, parent: &str, child: &str) {
        if self.is_unattended(parent) {
            self.unattended.write().unwrap().born.insert(child.to_string(), parent.to_string());
        }
    }

    /// A turn of `session_id` starts. `by_report`: a report of a child started it. Such a turn is unattended when a child of this
    /// conversation was started by unattended work; any other turn takes that mark off.
    pub fn turn_starts(&self, session_id: &str, by_report: bool) {
        let mut marks = self.unattended.write().unwrap();
        if by_report && marks.born.values().any(|parent| parent == session_id) {
            marks.reports.insert(session_id.to_string());
        } else {
            marks.reports.remove(session_id);
        }
    }

    /// Whether the work of `session_id` is unattended now.
    pub fn is_unattended(&self, session_id: &str) -> bool {
        let marks = self.unattended.read().unwrap();
        marks.turns.contains(session_id) || marks.born.contains_key(session_id) || marks.reports.contains(session_id)
    }

    /// The permission mode a call of `session_id` is judged by: the mode, and `ask` in place of `trusted` and `full` for unattended work.
    pub fn mode_for(&self, session_id: &str) -> PermissionMode {
        match self.mode() {
            PermissionMode::Trusted | PermissionMode::Full if self.is_unattended(session_id) => PermissionMode::Ask,
            mode => mode,
        }
    }
}
