//! Work nobody attends (a goal turn, session-goal.md section 6): it is judged by the rules of `ask` whatever the permission mode is, so no
//! mode lets it run what the owner would have been asked about. Three marks, all in memory only:
//! - the conversation whose goal turn runs now, set by the goal's driver for the length of that turn;
//! - a conversation that was started by unattended work (a subagent, a coding agent's run): marked when it is made and for as long as the
//!   daemon runs, so it stays judged this way after the turn that started it has ended;
//! - a conversation whose running turn is not the owner's own and started after unattended work ran there: what such work left running
//!   (a child, a background command, a media job) wakes it, or the owner's Retry goes on with a goal turn that failed. Until the
//!   owner's next own turn in that conversation, every such turn is unattended too.
//!
//! A child's mark is never taken off while the daemon runs (its conversation is not reused); the marks are lost at a restart, where
//! no goal turn runs and no child is alive.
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
    /// The conversations whose running turn is not the owner's and started after unattended work ran there.
    reports: std::collections::HashSet<String>,
    /// The conversations where unattended work ran since the owner's last own turn.
    since: std::collections::HashSet<String>,
}

/// What starts a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnBy {
    /// The owner: his message, his voice.
    Owner,
    /// Something that reports back to the conversation: a child, a background command, a media job (`Via::Agent`).
    Report,
    /// A task, a schedule, a watch, a turn that is tried again and was none of the owner's.
    Other,
}

impl PermissionEngine {
    /// Mark the running turn of `session_id` as one nobody attends, or take the mark off when it ended.
    pub fn set_unattended(&self, session_id: &str, unattended: bool) {
        let mut marks = self.unattended.write().unwrap();
        if unattended {
            marks.turns.insert(session_id.to_string());
            marks.since.insert(session_id.to_string());
        } else {
            // The turn ended: between turns nothing runs, and the next turn is marked anew when it starts.
            marks.turns.remove(session_id);
            marks.reports.remove(session_id);
        }
    }

    /// `child` is being started by `parent`: when the parent's work is unattended now, so is the child, to its end. Called before the
    /// child's first request.
    pub fn child_starts(&self, parent: &str, child: &str) {
        if self.is_unattended(parent) {
            self.unattended.write().unwrap().born.insert(child.to_string(), parent.to_string());
        }
    }

    /// A turn of `session_id` starts. One that is not the owner's own is unattended when unattended work ran in this conversation since
    /// his last own turn: what such work left running (a child, a background command, a media job) does not bring the owner back when
    /// it ends, and a goal turn he tries again stays a goal turn. So is the turn a report starts in a conversation that unattended
    /// work started a child of. The owner's own turn takes that off.
    pub fn turn_starts(&self, session_id: &str, by: TurnBy) {
        let mut marks = self.unattended.write().unwrap();
        if by == TurnBy::Owner {
            marks.since.remove(session_id);
        }
        let after = by != TurnBy::Owner && marks.since.contains(session_id);
        if after || (by == TurnBy::Report && marks.born.values().any(|parent| parent == session_id)) {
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
