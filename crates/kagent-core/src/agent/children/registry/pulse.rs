//! The pulse of a running child: a copy of what the daemon itself recorded of it, for the went-off signals of a ticket's worker
//! (tickets.md section 15.1). Only KAgent's own records are in it (times, counters, the paths the file tools named, the owner's notes), never
//! a word the child wrote. The two rows (the same call, the same error) are two integer compares at the end of a call; the hashes they
//! compare are made BEFORE the registry's lock is taken (`bounded_hash`: the first 64 KiB and the length).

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

/// The most bytes of an input or an output that are hashed for a row.
const HASH_BYTES: usize = 64 * 1024;

/// A hash of a tool and the first 64 KiB of a text and its length: the same tool and text give the same hash, and a text of
/// megabytes costs no more than 64 KiB. Made by the caller before it takes the registry's lock.
pub fn bounded_hash(tool: &str, text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tool.hash(&mut h);
    let bytes = text.as_bytes();
    bytes[..bytes.len().min(HASH_BYTES)].hash(&mut h);
    bytes.len().hash(&mut h);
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

    /// A call ended: an error, or a call KAgent refused (its refusal text is KAgent's own), with the same text as the last one makes
    /// the row longer, any other answer ends it. `hash` is the `bounded_hash` of the tool and its output.
    pub(in crate::agent::children) fn result(&mut self, tool: &str, status: ActionStatus, hash: u64) {
        if !matches!(status, ActionStatus::Error | ActionStatus::Refused) {
            self.error = None;
            self.errors = 0;
            return;
        }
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
    /// A coder (a program KAgent runs, not a session of its own): its record is only the times of the events KAgent saw arrive.
    /// Its calls, files, rows and the owner's notes are not a record of KAgent's own, so they are empty here.
    pub external: bool,
    pub started_at: Option<DateTime<Utc>>,
    /// Its last model request or tool call; its start before either. For a coder: the last event KAgent saw arrive from it.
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
        let external = c.view.tool.is_some();
        if external {
            // What a coder says it did (its calls, the paths it names) is its own report: nothing of it leaves the registry here.
            return Some(Pulse { status: c.view.status, external, started_at: c.view.started_at, active_at: c.watch.active_at, last_action: None, steering: Vec::new(), changed: Vec::new(), same_call: 0, same_call_tool: String::new(), same_error: 0, same_error_tool: String::new() });
        }
        Some(Pulse {
            status: c.view.status,
            external,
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
        let h = |t: &str| bounded_hash("shell", t);
        r.result("shell", ActionStatus::Error, h("boom"));
        r.result("shell", ActionStatus::Error, h("boom"));
        assert_eq!(r.errors, 2);
        r.result("shell", ActionStatus::Error, h("other"));
        assert_eq!(r.errors, 1);
        r.result("shell", ActionStatus::Done, h("fine"));
        assert_eq!(r.errors, 0);
    }

    #[test]
    fn the_same_refusal_three_times_is_looping() {
        let mut r = Rows::default();
        for _ in 0..3 {
            r.result("write_file", ActionStatus::Refused, bounded_hash("write_file", "outside the write set"));
        }
        assert_eq!((r.errors, r.error_tool.as_str()), (3, "write_file"), "a call KAgent refused counts like an error");
    }

    #[test]
    fn the_hash_reads_the_first_64_kib_and_the_length_only() {
        let a = "x".repeat(HASH_BYTES + 10);
        let b = format!("{}{}", "x".repeat(HASH_BYTES), "y".repeat(10));
        assert_eq!(bounded_hash("t", &a), bounded_hash("t", &b), "equal in the first 64 KiB and in length");
        assert_ne!(bounded_hash("t", &a), bounded_hash("t", &format!("{a}z")), "another length");
        assert_ne!(bounded_hash("t", "a"), bounded_hash("u", "a"), "another tool");
    }

    #[test]
    fn a_tool_name_is_one_bounded_line_of_plain_characters() {
        let n = plain_tool_name("sh\nell <b>\u{1b}[31m__x".repeat(10).as_str());
        assert!(n.chars().count() <= MAX_TOOL && !n.contains(['\n', '<', ' ', '\u{1b}']));
    }
}
