//! The pulse of a running child: a copy of what the daemon itself recorded of it, for the went-off signals of a ticket's worker
//! (tickets.md section 15.1). Only KAgent's own records are in it (times, counters, the paths the file tools named, the owner's notes), never
//! a word the child wrote. The two rows (the same call, the same error) are two integer compares at the end of a call.

use chrono::{DateTime, Utc};

use super::Children;
use crate::agent::children::live::{ActionStatus, LastAction, Steering};
use crate::agent::children::ChildStatus;

/// The longest tool name kept for a row.
const MAX_TOOL: usize = 40;

/// How many times in a row the same call was made, and the same error returned.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::agent::children) struct Rows {
    call: Option<u64>,
    calls: u64,
    call_tool: String,
    error: Option<u64>,
    errors: u64,
    error_tool: String,
}

/// A tool name as one bounded line of plain characters (letters, digits and `_ - . :`), for words that name it.
pub fn plain_tool_name(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')).take(MAX_TOOL).collect()
}

fn text_hash(tool: &str, text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tool.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

impl Rows {
    /// A call started: `hash` is the hash of its tool and input.
    pub(in crate::agent::children) fn call(&mut self, tool: &str, hash: u64) {
        if self.call == Some(hash) {
            self.calls += 1;
        } else {
            self.call = Some(hash);
            self.calls = 1;
            self.call_tool = plain_tool_name(tool);
        }
    }

    /// A call ended: an error with the same text as the last one makes the row longer, any other answer ends it.
    pub(in crate::agent::children) fn result(&mut self, tool: &str, status: ActionStatus, text: &str) {
        if status != ActionStatus::Error {
            self.error = None;
            self.errors = 0;
            return;
        }
        let hash = text_hash(tool, text);
        if self.error == Some(hash) {
            self.errors += 1;
        } else {
            self.error = Some(hash);
            self.errors = 1;
            self.error_tool = plain_tool_name(tool);
        }
    }
}

/// A copy of a running child's record, taken in one short look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulse {
    pub status: ChildStatus,
    pub started_at: Option<DateTime<Utc>>,
    /// Its last model request or tool call; its start before either.
    pub active_at: Option<DateTime<Utc>>,
    pub last_action: Option<LastAction>,
    pub steering: Vec<Steering>,
    /// The paths its file tools changed (`write_file`, `edit_file`), in the order first seen.
    pub changed: Vec<String>,
    pub same_call: u64,
    pub same_call_tool: String,
    pub same_error: u64,
    pub same_error_tool: String,
}

impl Children {
    /// The pulse of child `id` of `parent`; none when it is unknown, belongs to another parent, or has ended.
    pub(crate) fn pulse(&self, parent: &str, id: &str) -> Option<Pulse> {
        let inner = self.lock();
        let c = inner.children.get(id).filter(|c| c.parent == parent && !c.view.status.ended())?;
        Some(Pulse {
            status: c.view.status,
            started_at: c.view.started_at,
            active_at: c.watch.active_at,
            last_action: c.view.last_action.clone(),
            steering: c.view.steering.clone(),
            changed: c.view.files.iter().filter(|f| f.changed).map(|f| f.path.clone()).collect(),
            same_call: c.rows.calls,
            same_call_tool: c.rows.call_tool.clone(),
            same_error: c.rows.errors,
            same_error_tool: c.rows.error_tool.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_call_in_a_row_counts_and_another_call_starts_the_row_again() {
        let mut r = Rows::default();
        for _ in 0..3 {
            r.call("edit_file", 7);
        }
        assert_eq!((r.calls, r.call_tool.as_str()), (3, "edit_file"));
        r.call("read_file", 8);
        assert_eq!((r.calls, r.call_tool.as_str()), (1, "read_file"));
    }

    #[test]
    fn the_same_error_counts_and_an_answer_that_is_not_an_error_ends_the_row() {
        let mut r = Rows::default();
        r.result("shell", ActionStatus::Error, "boom");
        r.result("shell", ActionStatus::Error, "boom");
        assert_eq!(r.errors, 2);
        r.result("shell", ActionStatus::Error, "other");
        assert_eq!(r.errors, 1);
        r.result("shell", ActionStatus::Done, "fine");
        assert_eq!(r.errors, 0);
    }

    #[test]
    fn a_tool_name_is_one_bounded_line_of_plain_characters() {
        let n = plain_tool_name("sh\nell <b>\u{1b}[31m__x".repeat(10).as_str());
        assert!(n.chars().count() <= MAX_TOOL && !n.contains(['\n', '<', ' ', '\u{1b}']));
    }
}
