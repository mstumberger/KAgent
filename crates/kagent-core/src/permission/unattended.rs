//! A turn nobody attends (a goal turn, session-goal.md section 6): its calls, and those of a conversation started from it, are judged by
//! the rules of `ask` whatever the permission mode is. The mark is in memory only and is set for the length of that turn.

use super::PermissionEngine;

/// The parent of a conversation, when it has one.
pub type ParentOf = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// A walk up from a conversation to an unattended one is bounded.
const UP_MOST: usize = 8;

impl PermissionEngine {
    /// Mark the running turn of `session_id` as one nobody attends, or take the mark off when it ended.
    pub fn set_unattended(&self, session_id: &str, unattended: bool) {
        let mut set = self.unattended.write().unwrap();
        if unattended {
            set.insert(session_id.to_string());
        } else {
            set.remove(session_id);
        }
    }

    /// How a conversation's parent is found (the agent's own table of them).
    pub fn set_parent_lookup(&self, parent_of: ParentOf) {
        *self.parent_of.write().unwrap() = Some(parent_of);
    }

    /// Whether `session_id`, or a conversation it was started from, runs a turn nobody attends.
    pub fn is_unattended(&self, session_id: &str) -> bool {
        let set = self.unattended.read().unwrap();
        if set.is_empty() {
            return false;
        }
        let parent_of = self.parent_of.read().unwrap().clone();
        let mut at = session_id.to_string();
        for _ in 0..UP_MOST {
            if set.contains(&at) {
                return true;
            }
            match parent_of.as_ref().and_then(|f| f(&at)) {
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    }
}
