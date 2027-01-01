//! Three ways the loop stops resending bulk the model does not need (context.md sections 4.7 to 4.9): a big tool result is saved to a
//! file and the model gets a preview and a pointer, a re-read of an unchanged file range answers "unchanged", and the third
//! identical read-only call of a turn that twice had the same answer is not run. Each has a switch in `settings.compaction`.

mod file;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use super::Agent;
use crate::protocol::{Message, Role, ToolCall};
use crate::tool::ToolContract;

pub use file::{preview, BIG_RESULT, HEAD, TAIL};

/// Tools that are asked again and again because the answer is expected to change: never answered with the repeat note.
const POLLING: [&str; 3] = ["task_output", "agent_wait", "agent_list"];
/// At most this many distinct calls are followed per session.
const MAX_TRACKED: usize = 300;

/// What a `read_file` of one range saw: the file's size and mtime, the call, and the length of the stored result.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ReadKey {
    path: String,
    start: usize,
    max: usize,
}

#[derive(Clone)]
struct ReadRecord {
    call_id: String,
    size: u64,
    mtime: SystemTime,
    len: usize,
}

/// The file as it was before the call read it.
pub(super) struct ReadProbe {
    key: ReadKey,
    size: u64,
    mtime: SystemTime,
}

/// The identical calls of the running turn: the last two (call id, hash of the output) of each.
#[derive(Default)]
struct Repeats {
    turn: String,
    runs: HashMap<String, Vec<(String, u64)>>,
}

#[derive(Default)]
pub(crate) struct ResultsState {
    dir: Mutex<Option<PathBuf>>,
    reads: Mutex<HashMap<String, HashMap<ReadKey, ReadRecord>>>,
    repeats: Mutex<HashMap<String, Repeats>>,
    /// The calls whose outcome is unknown (agent-loop.md B.4).
    pub(super) outcomes: super::outcome_guard::Outcomes,
}

fn hash_of(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The stored number (1-based) of the result of call `id`.
fn number_of(stored: &[Message], id: &str) -> Option<usize> {
    stored.iter().position(|m| m.role == Role::Tool && m.tool_call_id.as_deref() == Some(id)).map(|i| i + 1)
}

impl Agent {
    /// Where big results are saved (`<data>/task-out`). Unset: nothing is saved and a big result is cut as before.
    pub fn set_results_dir(&self, dir: impl Into<PathBuf>) {
        *self.results.dir.lock().unwrap() = Some(dir.into());
    }

    fn results_dir(&self) -> Option<PathBuf> {
        self.results.dir.lock().unwrap().clone()
    }

    /// Whether the result of this call is to be saved and shown as a preview (context.md section 4.7).
    pub(super) fn saves_result(&self, call: &ToolCall, contract: &ToolContract, len: usize) -> bool {
        len > BIG_RESULT
            && contract.max_output_bytes >= BIG_RESULT
            && !contract.keep_whole
            // A read is already a pointer to its file (read_file takes a range); and the saved file is read in ranges.
            && call.name != "read_file"
            && self.results_dir().is_some()
            && self.compaction_config().big_results_to_file
    }

    /// The preview of `full` (secrets already redacted), after saving it. A file that cannot be written: `None`.
    pub(super) fn save_result(&self, session_id: &str, call: &ToolCall, full: &str) -> Option<String> {
        let dir = self.results_dir()?;
        match file::save(&dir, session_id, &call.id, full) {
            Ok(path) => Some(preview(full, &path)),
            Err(e) => {
                tracing::warn!(session_id, "a big result was not saved, it is cut instead: {e}");
                None
            }
        }
    }

    /// The saved output of a session belongs to it and to its subagents (context.md section 4.7): `read_file` of another's is refused.
    pub(super) async fn read_refusal(&self, session_id: &str, call: &ToolCall) -> Option<String> {
        if call.name != "read_file" {
            return None;
        }
        let dir = self.results_dir()?;
        let path = crate::tools::files::expand(call.input.get("path")?.as_str()?);
        let owner = file::owner_of(&dir, Path::new(&path))?;
        let mut current = session_id.to_string();
        for _ in 0..8 {
            if file::folder(&current) == owner {
                return None;
            }
            match self.store.meta(&current).await.ok().and_then(|m| m.parent) {
                Some(parent) => current = parent,
                None => break,
            }
        }
        Some(format!("{path}: refused, this is the saved output of another conversation. Only that conversation and its subagents read it."))
    }

    /// The file range a `read_file` call reads, with the file as it is now.
    pub(super) fn read_probe(&self, call: &ToolCall) -> Option<ReadProbe> {
        if call.name != "read_file" {
            return None;
        }
        let input = &call.input;
        let path = crate::tools::files::expand(input.get("path")?.as_str().filter(|p| !p.is_empty())?);
        let start = input.get("start_line").and_then(|v| v.as_u64()).map_or(1, |n| (n as usize).max(1));
        let max = input.get("max_lines").and_then(|v| v.as_u64()).map_or(200, |n| (n as usize).clamp(1, 400));
        let path = std::fs::canonicalize(&path).map_or(path, |p| p.display().to_string());
        let meta = std::fs::metadata(&path).ok()?;
        Some(ReadProbe { key: ReadKey { path, start, max }, size: meta.len(), mtime: meta.modified().ok()? })
    }

    /// The read succeeded and `len` bytes were stored as its result: it is what a later read of the range may answer "unchanged" to.
    pub(super) fn note_read(&self, session_id: &str, probe: ReadProbe, call_id: &str, len: usize) {
        let mut reads = self.results.reads.lock().unwrap();
        let files = reads.entry(session_id.to_string()).or_default();
        if files.len() >= MAX_TRACKED {
            files.clear();
        }
        files.insert(probe.key, ReadRecord { call_id: call_id.to_string(), size: probe.size, mtime: probe.mtime, len });
    }

    /// `Unchanged since your read at message N (same range). The content is above.` when this read repeats one whose result is
    /// still in the request in full and the file is as it was. A compaction or the shortening of the old result ends it.
    pub(super) async fn unchanged_answer(&self, session_id: &str, probe: &ReadProbe) -> Option<String> {
        if !self.compaction_config().unchanged_reads {
            return None;
        }
        let record = self.results.reads.lock().unwrap().get(session_id)?.get(&probe.key)?.clone();
        if record.size != probe.size || record.mtime != probe.mtime {
            return None;
        }
        let state = self.state(session_id).await.ok()?;
        let number = number_of(&state.messages.lock().await, &record.call_id)?;
        // What the next request carries: after the summary, with the old payloads shortened.
        // The model of the running turn: its history rule decides what was shortened.
        let asked = state.asked.lock().unwrap().clone();
        let (visible, _, _) = self.next_history(&state, &asked, self.config().context_tokens).await;
        let whole = visible.iter().any(|m| m.role == Role::Tool && m.tool_call_id.as_deref() == Some(record.call_id.as_str()) && m.content.len() == record.len);
        whole.then(|| format!("Unchanged since your read at message {number} (same range). The content is above."))
    }

    /// A compaction ends what was read: the results are summarized away.
    pub(crate) fn clear_reads(&self, session_id: &str) {
        self.results.reads.lock().unwrap().remove(session_id);
    }

    fn repeat_key(call: &ToolCall) -> String {
        format!("{}\u{0}{}", call.name, call.input)
    }

    /// The note for a read-only call that already ran twice in this turn with the same output (context.md section 4.9).
    pub(super) async fn repeat_answer(&self, session_id: &str, turn_id: &str, call: &ToolCall, read_only: bool) -> Option<String> {
        // A read of a file has its own rule: the file may have changed between two reads (section 4.8).
        if !read_only || call.name == "read_file" || POLLING.contains(&call.name.as_str()) || !self.compaction_config().repeat_note {
            return None;
        }
        let (a, b) = {
            let repeats = self.results.repeats.lock().unwrap();
            let seen = repeats.get(session_id).filter(|r| r.turn == turn_id)?;
            match seen.runs.get(&Self::repeat_key(call))?.as_slice() {
                [first, second] if first.1 == second.1 => (first.0.clone(), second.0.clone()),
                _ => return None,
            }
        };
        let state = self.state(session_id).await.ok()?;
        let stored = state.messages.lock().await;
        let (n, m) = (number_of(&stored, &a)?, number_of(&stored, &b)?);
        Some(format!("Not run again: this exact call returned the same answer twice in this turn (messages {n} and {m}). Use that answer, or change the arguments."))
    }

    /// A read-only call ran and succeeded with this output: the turn's record of identical calls.
    pub(super) fn note_output(&self, session_id: &str, turn_id: &str, call: &ToolCall, content: &str) {
        let mut repeats = self.results.repeats.lock().unwrap();
        let seen = repeats.entry(session_id.to_string()).or_default();
        if seen.turn != turn_id {
            seen.turn = turn_id.to_string();
            seen.runs.clear();
        }
        if seen.runs.len() >= MAX_TRACKED {
            seen.runs.clear();
        }
        let runs = seen.runs.entry(Self::repeat_key(call)).or_default();
        runs.push((call.id.clone(), hash_of(content)));
        if runs.len() > 2 {
            runs.remove(0);
        }
    }

    /// Something was changed: what the identical calls answered before may be another answer now.
    pub(super) fn changed_something(&self, session_id: &str) {
        if let Some(seen) = self.results.repeats.lock().unwrap().get_mut(session_id) {
            seen.runs.clear();
        }
    }

    /// The session is gone: what it read and saved goes with it.
    pub(crate) fn forget_results(&self, session_id: &str) {
        self.clear_reads(session_id);
        self.results.repeats.lock().unwrap().remove(session_id);
        self.results.outcomes.forget(session_id);
    }

    /// The files a deleted session saved.
    pub(crate) fn remove_results(&self, session_id: &str) {
        if let Some(dir) = self.results_dir() {
            file::remove_session(&dir, session_id);
        }
    }
}
