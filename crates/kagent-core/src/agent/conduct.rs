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
/// Identical results in a row after which the next identical call is not run.
pub const SAME_CALL_LIMIT: u32 = 3;
/// How every refusal of I.3 starts: a refusal is not a result of the call.
pub const SAME_CALL_LEAD: &str = "Not run: this exact call";
/// Polling and bookkeeping tools: asked again and again on purpose.
const EXEMPT: [&str; 8] = ["task_output", "agent_wait", "agent_list", "workflow_status", "todo_read", "todo_write", "time", "usage"];
/// The call as the refusal names it, at most this many characters.
const NAMED_CHARS: usize = 160;
/// At most this many shapes are followed in a turn.
const MAX_SHAPES: usize = 300;

/// The `quiet` note (I.1).
pub fn quiet_note(rounds: usize) -> String {
    format!("You have made {rounds} rounds of tool calls in a row without a word to the owner. Before your next tool call, say in one or two sentences what you are doing and why.")
}

/// A shell command as one shape: the spaces collapsed and the duration of `timeout` as `#`, so `timeout 1 X` and `timeout 3 X` are
/// one shape while `rm file1` and `rm file2`, `kill 123` and `kill 456`, `sleep 1` and `sleep 100` stay different calls.
fn shell_shape(cmd: &str) -> String {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        out.push(words[i].to_string());
        if words[i].rsplit('/').next() == Some("timeout") {
            i += 1;
            // Its options (`-s KILL`, `-k 5`, `--preserve-status`), then the duration.
            while let Some(w) = words.get(i).filter(|w| w.starts_with('-')) {
                out.push(w.to_string());
                let takes = matches!(*w, "-s" | "-k" | "--signal" | "--kill-after");
                i += 1;
                if takes {
                    if let Some(v) = words.get(i) {
                        out.push(v.to_string());
                        i += 1;
                    }
                }
            }
            if words.get(i).is_some_and(|d| d.trim_end_matches(['s', 'm', 'h', 'd']).parse::<f64>().is_ok()) {
                out.push("#".into());
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out.join(" ")
}

/// The shape of a call (I.3): the tool and its input, for `shell` as `shell_shape`. `None` for an exempt tool.
pub fn shape(call: &ToolCall) -> Option<String> {
    if EXEMPT.contains(&call.name.as_str()) {
        return None;
    }
    let mut input = call.input.clone();
    if call.name == "shell" {
        if let Some(cmd) = input.get("command").and_then(|c| c.as_str()) {
            input["command"] = serde_json::Value::String(shell_shape(cmd));
        }
    }
    Some(format!("{}\u{0}{input}", call.name))
}

/// The daemon's own time-out trailers, whose number is not new information (I.3): `timed out after N ms` (`calls.rs`) and
/// `killed, after N s]` (a background task).
const TRAILERS: [(&str, &str); 2] = [("timed out after ", " ms"), ("killed, after ", " s]")];

/// A result as compared (I.3, security review 2 of #309): its EXACT text, hashed, with only the number of the daemon's own time-out
/// trailers taken out. A build whose output changes (`45%`, `60%`) is another result each time.
fn result_key(content: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut text = content.to_string();
    for (lead, tail) in TRAILERS {
        let mut at = 0;
        while let Some(i) = text[at..].find(lead).map(|i| i + at + lead.len()) {
            let digits = text[i..].chars().take_while(char::is_ascii_digit).count();
            if digits > 0 && text[i + digits..].starts_with(tail) {
                text.replace_range(i..i + digits, "#");
            }
            at = i;
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The refusal (I.3), naming what repeated: the call and the kind of its result.
fn refusal(call: &ToolCall, status: ToolCallStatus) -> String {
    let what = match call.input.get("command").and_then(|c| c.as_str()) {
        Some(cmd) if call.name == "shell" => format!("shell `{}`", crate::util::truncate_str(cmd, NAMED_CHARS)),
        _ => format!("{} {}", call.name, crate::util::truncate_str(&call.input.to_string(), NAMED_CHARS)),
    };
    let kind = format!("{status:?}").to_lowercase();
    format!("{SAME_CALL_LEAD} ({what}) already ran {SAME_CALL_LIMIT} times in this turn with the same result ({kind}, the same output). Do something else, or tell the owner what blocks you.")
}

/// Per shape: the kind of the last result, its key, and how many in a row had both.
struct Seen {
    status: ToolCallStatus,
    result: u64,
    count: u32,
}

/// One session's counts in its running turn.
#[derive(Default)]
struct Turn {
    id: String,
    silent: usize,
    shapes: HashMap<String, Seen>,
    /// The calls checked and not yet ended: whether each only reads.
    pending: HashMap<String, bool>,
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
    /// Where each session's running turn came from (`attended.rs`).
    pub(super) places: super::attended::Places,
    /// The note mark of each session (`note_mark.rs`).
    pub(super) marks: super::note_mark::Marks,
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

    /// The refusal of a call whose shape had `SAME_CALL_LIMIT` identical results in a row in this turn (I.3). `read_only`: the call
    /// only reads (one that changes something and succeeds makes the turn's other calls new work).
    pub(super) fn same_call_refusal(&self, session_id: &str, turn_id: &str, call: &ToolCall, read_only: bool) -> Option<String> {
        if turn_id == "live" {
            return None;
        }
        let key = shape(call)?;
        let mut all = self.conduct.turns.lock().unwrap();
        let turn = all.get_mut(session_id).filter(|t| t.id == turn_id)?;
        match turn.shapes.get(&key).filter(|seen| seen.count >= SAME_CALL_LIMIT) {
            Some(seen) => Some(refusal(call, seen.status)),
            None => {
                turn.pending.insert(call.id.clone(), read_only);
                None
            }
        }
    }

    /// A call of the turn ended with `status` (its own refusal by this rule is not a result). Only a turn of the loop counts: one whose
    /// first answer `conduct_round` saw; the owner's own calls from the page (`ui`), an outside agent's and live voice have no turn.
    pub(super) fn conduct_record(&self, session_id: &str, turn_id: &str, call: &ToolCall, status: ToolCallStatus, content: &str) {
        // The call's own refusal never got an entry (`same_call_refusal`), so `pending` tells it apart; a tool output that starts
        // with the refusal's words is a result like any other (security review 2 of #309).
        if turn_id == "live" {
            return;
        }
        let mut all = self.conduct.turns.lock().unwrap();
        let Some(turn) = all.get_mut(session_id).filter(|t| t.id == turn_id) else { return };
        // A call this rule never checked (refused before it) is no result; one that was checked says whether it only reads.
        let Some(read_only) = turn.pending.remove(&call.id) else { return };
        let Some(key) = shape(call) else { return };
        // A change that worked (an edit, `sed -i`, `git checkout`, `make`) makes every other call new work.
        if status == ToolCallStatus::Ok && !read_only {
            turn.shapes.retain(|k, _| *k == key);
        }
        if turn.shapes.len() >= MAX_SHAPES && !turn.shapes.contains_key(&key) {
            turn.shapes.clear();
        }
        let result = result_key(content);
        let seen = turn.shapes.entry(key).or_insert(Seen { status, result, count: 0 });
        if seen.status == status && seen.result == result {
            seen.count += 1;
        } else {
            *seen = Seen { status, result, count: 1 };
        }
    }

    /// The session is gone.
    /// The session is gone: its kept results (`results.rs`), its turn's counts, its note mark and what was relayed to it.
    pub(crate) fn forget_conduct(&self, session_id: &str) {
        self.forget_results(session_id);
        self.conduct.turns.lock().unwrap().remove(session_id);
        self.forget_mark(session_id);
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
    fn only_the_duration_of_timeout_is_one_shape() {
        let a = shape(&call("shell", json!({"command": "timeout 3 /b/App < /dev/null 2>&1; echo \"exit: $?\""}))).unwrap();
        let b = shape(&call("shell", json!({"command": "timeout 1  /b/App < /dev/null 2>&1;  echo \"exit: $?\""}))).unwrap();
        let c = shape(&call("shell", json!({"command": "timeout -k 2 12s /b/App < /dev/null 2>&1; echo \"exit: $?\""}))).unwrap();
        assert!(a == b, "{a} {b}");
        assert_ne!(a, c, "another kill-after is another call");
        assert_eq!(shell_shape("timeout -k 2 12s /b/App"), "timeout -k 2 # /b/App");
        // Security review 1 of #309 (S3): numbers elsewhere make different calls.
        for (x, y) in [("rm file1", "rm file2"), ("kill 123", "kill 456"), ("sleep 1", "sleep 100"), ("sed -n 1,50p f", "sed -n 51,100p f")] {
            assert_ne!(shape(&call("shell", json!({"command": x}))), shape(&call("shell", json!({"command": y}))), "{x} / {y}");
        }
        assert_ne!(a, shape(&call("shell", json!({"command": "timeout 3 /b/Other"}))).unwrap());
        assert_ne!(a, shape(&call("shell", json!({"command": "timeout 3 /b/App < /dev/null 2>&1; echo \"exit: $?\"", "background": true}))).unwrap());
        assert_eq!(shape(&call("read_it", json!({"path": "/a1"}))), Some(format!("read_it\u{0}{}", json!({"path": "/a1"}))), "only shell drops numbers");
        assert!(shape(&call("task_output", json!({"id": "t1"}))).is_none(), "polling is exempt");
    }

    #[test]
    fn a_result_is_its_exact_text_but_for_the_daemons_time_out_trailer() {
        assert_eq!(result_key("timed out after 30000 ms"), result_key("timed out after 5000 ms"));
        assert_eq!(result_key("[Task t1 killed, after 3 s]"), result_key("[Task t1 killed, after 90 s]"));
        assert_ne!(result_key("ok"), result_key("not found"));
        // A build polled while it runs is new each time (security review 2 of #309).
        for (a, b) in [("building 45%", "building 60%"), ("[exit code: 1]", "[exit code: 2]"), ("wrote build-1.log", "wrote build-2.log"), ("pid 4242 after 3 s", "pid 17 after 10 s")] {
            assert_ne!(result_key(a), result_key(b), "{a} / {b}");
        }
        let r = refusal(&call("shell", json!({"command": "timeout 3 ./App"})), ToolCallStatus::Error);
        assert_eq!(r, "Not run: this exact call (shell `timeout 3 ./App`) already ran 3 times in this turn with the same result (error, the same output). Do something else, or tell the owner what blocks you.");
    }
}
