//! Conduct with a weak model (agent-loop.md section I, #309): words after silent rounds (I.1) and no fourth identical call (I.3).
//! Per session, per turn: a turn id that changes starts the counts again. The owner's newest message after the task note (I.2) is in
//! `task_file.rs` and `notes.rs`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::Agent;
use crate::protocol::{ToolCall, ToolCallStatus};

/// `settings.silentRounds` when the daemon sets no source.
pub const DEFAULT_SILENT_ROUNDS: usize = 8;
/// Where `settings.silentRounds` is read before each answer is counted (0: off).
pub type SilentRoundsSource = Arc<dyn Fn() -> usize + Send + Sync>;
/// Results of the same kind in a row after which the next identical call is not run.
pub const SAME_CALL_LIMIT: u32 = 3;
/// The answer to that call (I.3).
pub const SAME_CALL_REFUSAL: &str = "Not run: you already ran this 3 times in this turn with the same result. Do something else, or tell the owner what blocks you.";
/// Polling and bookkeeping tools: asked again and again on purpose.
const EXEMPT: [&str; 8] = ["task_output", "agent_wait", "agent_list", "workflow_status", "todo_read", "todo_write", "time", "usage"];
/// A successful file change makes a build or a test run new work.
const EDITS: [&str; 4] = ["write_file", "write", "edit_file", "undo_change"];
/// At most this many shapes are followed in a turn.
const MAX_SHAPES: usize = 300;

/// The `quiet` note (I.1).
pub fn quiet_note(rounds: usize) -> String {
    format!("You have made {rounds} rounds of tool calls in a row without a word to the owner. Before your next tool call, say in one or two sentences what you are doing and why.")
}

/// The shape of a call (I.3): the tool and its input; for `shell` the command with every run of digits as `#` and the spaces
/// collapsed, so `timeout 1 X` and `timeout 3 X` are one shape. `None` for an exempt tool.
pub fn shape(call: &ToolCall) -> Option<String> {
    if EXEMPT.contains(&call.name.as_str()) {
        return None;
    }
    let mut input = call.input.clone();
    if call.name == "shell" {
        if let Some(cmd) = input.get("command").and_then(|c| c.as_str()) {
            let mut out = String::with_capacity(cmd.len());
            let mut prev_digit = false;
            for c in cmd.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
                if c.is_ascii_digit() {
                    if !prev_digit {
                        out.push('#');
                    }
                    prev_digit = true;
                } else {
                    out.push(c);
                    prev_digit = false;
                }
            }
            input["command"] = serde_json::Value::String(out);
        }
    }
    Some(format!("{}\u{0}{input}", call.name))
}

/// One session's counts in its running turn.
#[derive(Default)]
struct Turn {
    id: String,
    silent: usize,
    /// Per shape: the kind of the last result and how many in a row had it.
    shapes: HashMap<String, (ToolCallStatus, u32)>,
}

impl Turn {
    fn at(&mut self, turn_id: &str) -> &mut Self {
        if self.id != turn_id {
            *self = Turn { id: turn_id.to_string(), ..Default::default() };
        }
        self
    }
}

#[derive(Default)]
pub(crate) struct ConductState {
    turns: Mutex<HashMap<String, Turn>>,
    source: Mutex<Option<SilentRoundsSource>>,
}

impl Agent {
    /// Where `settings.silentRounds` is read (agent-loop.md I.1). Unset: `DEFAULT_SILENT_ROUNDS`.
    pub fn set_silent_rounds_source(&self, source: SilentRoundsSource) {
        *self.conduct.source.lock().unwrap() = Some(source);
    }

    fn silent_rounds(&self) -> usize {
        let source = self.conduct.source.lock().unwrap().clone();
        source.map_or(DEFAULT_SILENT_ROUNDS, |read| read())
    }

    /// A model answer of the turn was stored: with tool calls and no text it is a silent round. At the limit the `quiet` note is
    /// queued for the next request and the count starts again; text resets it.
    pub(super) fn conduct_round(&self, session_id: &str, turn_id: &str, spoke: bool, called: bool) {
        let limit = self.silent_rounds();
        let due = {
            let mut all = self.conduct.turns.lock().unwrap();
            let turn = all.entry(session_id.to_string()).or_default().at(turn_id);
            if spoke || !called {
                turn.silent = 0;
                false
            } else {
                turn.silent += 1;
                let due = limit > 0 && turn.silent >= limit;
                if due {
                    turn.silent = 0;
                }
                due
            }
        };
        if due {
            self.notes.push(session_id, super::notes::NoteKind::Quiet, "", quiet_note(limit));
        }
    }

    /// The refusal of a call whose shape had `SAME_CALL_LIMIT` results of the same kind in a row in this turn (I.3).
    pub(super) fn same_call_refusal(&self, session_id: &str, turn_id: &str, call: &ToolCall) -> Option<&'static str> {
        if turn_id == "live" {
            return None;
        }
        let key = shape(call)?;
        let mut all = self.conduct.turns.lock().unwrap();
        let turn = all.get_mut(session_id)?;
        (turn.id == turn_id && turn.shapes.get(&key).is_some_and(|(_, n)| *n >= SAME_CALL_LIMIT)).then_some(SAME_CALL_REFUSAL)
    }

    /// A call of the turn ended with `status` (its own refusal by this rule is not a result). Only a turn of the loop counts: one whose
    /// first answer `conduct_round` saw; the owner's own calls from the page (`ui`), an outside agent's and live voice have no turn.
    pub(super) fn conduct_record(&self, session_id: &str, turn_id: &str, call: &ToolCall, status: ToolCallStatus, content: &str) {
        if turn_id == "live" || content == SAME_CALL_REFUSAL {
            return;
        }
        let mut all = self.conduct.turns.lock().unwrap();
        let Some(turn) = all.get_mut(session_id).filter(|t| t.id == turn_id) else { return };
        if status == ToolCallStatus::Ok && EDITS.contains(&call.name.as_str()) {
            turn.shapes.clear();
            return;
        }
        let Some(key) = shape(call) else { return };
        if turn.shapes.len() >= MAX_SHAPES && !turn.shapes.contains_key(&key) {
            turn.shapes.clear();
        }
        let entry = turn.shapes.entry(key).or_insert((status, 0));
        if entry.0 == status {
            entry.1 += 1;
        } else {
            *entry = (status, 1);
        }
    }

    /// The session is gone.
    pub(crate) fn forget_conduct(&self, session_id: &str) {
        self.conduct.turns.lock().unwrap().remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, input: serde_json::Value) -> ToolCall {
        ToolCall { id: "c".into(), name: name.into(), input }
    }

    #[test]
    fn a_shell_command_differing_only_in_a_number_has_one_shape() {
        let a = shape(&call("shell", json!({"command": "timeout 3 /b/App < /dev/null 2>&1; echo \"exit: $?\""}))).unwrap();
        let b = shape(&call("shell", json!({"command": "timeout 1  /b/App < /dev/null 2>&1;  echo \"exit: $?\""}))).unwrap();
        let c = shape(&call("shell", json!({"command": "timeout 12 /b/App < /dev/null 2>&1; echo \"exit: $?\""}))).unwrap();
        assert!(a == b && b == c);
        assert_ne!(a, shape(&call("shell", json!({"command": "timeout 3 /b/Other"}))).unwrap());
        assert_ne!(a, shape(&call("shell", json!({"command": "timeout 3 /b/App < /dev/null 2>&1; echo \"exit: $?\"", "background": true}))).unwrap());
        assert_eq!(shape(&call("read_it", json!({"path": "/a1"}))), Some(format!("read_it\u{0}{}", json!({"path": "/a1"}))), "only shell drops numbers");
        assert!(shape(&call("task_output", json!({"id": "t1"}))).is_none(), "polling is exempt");
    }
}
