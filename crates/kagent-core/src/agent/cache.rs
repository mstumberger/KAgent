//! What keeps the start of a conversation's requests the same, so a provider's prompt cache is read instead of the whole prompt
//! being paid again (context.md section 6): the declared tools only grow until a compaction, the previous request's end is known
//! to the cache markers, and the time of day is a note at the end instead of a clock in the system prompt.

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use chrono::{DateTime, Local};

use super::notes::NoteKind;
use super::Agent;
use crate::protocol::Message;
use crate::tool::ToolSpec;

/// Under this window (tokens) the declared set is the request's own, as before: a small model cannot afford tools that stay.
pub const GROW_FROM_WINDOW: usize = 32_000;
/// Within a turn, the time note comes again after this many seconds.
pub const CLOCK_EVERY_SECS: i64 = 15 * 60;
/// For a local model within a turn (its prompt cache is worth more): the time note comes again after this many seconds.
pub const CLOCK_EVERY_LOCAL_SECS: i64 = 60 * 60;

/// Per session: the tools declared so far, the previous request's length and its last message, the last time note.
#[derive(Default)]
pub(crate) struct CacheState {
    kept: Mutex<HashMap<String, BTreeSet<String>>>,
    ends: Mutex<HashMap<String, (usize, u64)>>,
    clock: Mutex<HashMap<String, i64>>,
    clock_on: AtomicBool,
    /// Whether a model ref is a local chat completions server (set by the daemon): its time note comes once per turn.
    local: Mutex<Option<LocalCheck>>,
}

/// Says whether a model ref (`<provider>::<model>`) is served by a local chat completions server (local-models.md section 13E.2b).
pub type LocalCheck = std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Whether the declared set of a model with this window grows (agent-loop.md D.1).
pub fn grows(context_tokens: usize) -> bool {
    context_tokens >= GROW_FROM_WINDOW
}

/// The time note: "Local time now: 14:32 (UTC+01:00)."
pub fn clock_text(now: DateTime<Local>) -> String {
    format!("Local time now: {} (UTC{}).", now.format("%H:%M"), now.format("%:z"))
}

/// Whether the time note is due at `at` (unix seconds), the last one given at `last`. A local model's server reuses the start of the prompt,
/// so for it a note comes at a turn's start and, within a turn, once an hour (`local`).
fn clock_due(last: Option<i64>, at: i64, turn_start: bool, local: bool) -> bool {
    match last {
        None => true,
        Some(t) => (turn_start && t / 60 != at / 60) || at - t >= if local { CLOCK_EVERY_LOCAL_SECS } else { CLOCK_EVERY_SECS },
    }
}

fn fingerprint(m: &Message) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(m).unwrap_or_default().hash(&mut h);
    h.finish()
}

impl Agent {
    /// The daemon gives the time of day as a note (context.md section 6.3). Off: no time at all (tests, a caller with its own).
    pub fn set_clock_notes(&self, on: bool) {
        self.cache.clock_on.store(on, Ordering::Relaxed);
    }

    /// Which model refs are local chat completions servers: their time note is said once per turn (local-models.md section 13E.2b).
    /// Unset: no model is local.
    pub fn set_local_check(&self, check: LocalCheck) {
        *self.cache.local.lock().unwrap() = Some(check);
    }

    /// Queue the time note when it is due: at the first request of a turn (unless one was given this minute), and after
    /// `CLOCK_EVERY_SECS` since the last one (not for a local model: at a turn's start only).
    pub(crate) fn clock_check(&self, session_id: &str, now: DateTime<Local>, turn_start: bool, model_ref: &str) {
        if !self.cache.clock_on.load(Ordering::Relaxed) {
            return;
        }
        let check = self.cache.local.lock().unwrap().clone();
        let local = check.is_some_and(|is_local| is_local(model_ref));
        let at = now.timestamp();
        let due = {
            let mut all = self.cache.clock.lock().unwrap();
            let due = clock_due(all.get(session_id).copied(), at, turn_start, local);
            if due {
                all.insert(session_id.to_string(), at);
            }
            due
        };
        if due {
            self.notes.push(session_id, NoteKind::Clock, "", clock_text(now));
        }
    }

    /// The tools declared so far in the conversation (agent-loop.md D.1).
    pub(crate) fn kept_tools(&self, session_id: &str) -> BTreeSet<String> {
        self.cache.kept.lock().unwrap().get(session_id).cloned().unwrap_or_default()
    }

    /// The tools of a request that went: declared from now on, until a compaction. A small window keeps nothing.
    pub(crate) fn keep_declared(&self, session_id: &str, tools: &[ToolSpec], context_tokens: usize) {
        if !grows(context_tokens) {
            return;
        }
        let mut all = self.cache.kept.lock().unwrap();
        all.entry(session_id.to_string()).or_default().extend(tools.iter().map(|t| t.name.clone()));
    }

    /// The declared tools of a request: those of this request and those kept, of the tools the session may use now, by name.
    pub(crate) fn with_kept(&self, session_id: &str, available: Vec<ToolSpec>, now: &[ToolSpec]) -> Vec<ToolSpec> {
        let kept = self.kept_tools(session_id);
        let mut out: Vec<ToolSpec> = available.into_iter().filter(|s| kept.contains(&s.name) || now.iter().any(|n| n.name == s.name)).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// A compaction (or a session dropped) starts the prefix again: nothing is kept.
    pub(crate) fn clear_cache_state(&self, session_id: &str) {
        self.cache.kept.lock().unwrap().remove(session_id);
        self.cache.ends.lock().unwrap().remove(session_id);
        self.cache.clock.lock().unwrap().remove(session_id);
    }

    /// The index in `messages` of the previous request's last message, when the history up to it is that of then (the same
    /// length before it and the same last message); then this request is remembered.
    pub(crate) fn previous_end(&self, session_id: &str, messages: &[Message]) -> Option<usize> {
        let found = self.known_end(session_id, messages);
        let mut all = self.cache.ends.lock().unwrap();
        match messages.last() {
            Some(last) => {
                all.insert(session_id.to_string(), (messages.len(), fingerprint(last)));
            }
            None => {
                all.remove(session_id);
            }
        }
        found
    }

    /// Where the previous request ended in `messages`, only read (a side question must not move it, side-question.md section 3).
    pub(crate) fn known_end(&self, session_id: &str, messages: &[Message]) -> Option<usize> {
        let all = self.cache.ends.lock().unwrap();
        all.get(session_id).and_then(|&(len, print)| (len > 0 && len <= messages.len() && fingerprint(&messages[len - 1]) == print).then_some(len - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_note_says_the_time_and_the_offset() {
        let now = chrono::TimeZone::with_ymd_and_hms(&Local, 2026, 12, 12, 14, 32, 5).unwrap();
        let text = clock_text(now);
        assert!(text.starts_with("Local time now: 14:32 (UTC") && text.ends_with(")."), "{text}");
    }

    #[test]
    fn the_time_note_comes_at_a_turns_start_and_every_15_minutes_within_a_turn() {
        assert!(clock_due(None, 1_000_000, false, false), "the first request of a session that never had one");
        let t = 60 * 1_000;
        assert!(!clock_due(Some(t), t + 30, true, false), "a retry of the first request in the same minute: no second note");
        assert!(clock_due(Some(t), t + 60, true, false), "a new turn a minute later");
        assert!(!clock_due(Some(t), t + 14 * 60, false, false), "within a turn, before 15 minutes");
        assert!(clock_due(Some(t), t + 15 * 60, false, false), "within a turn, after 15 minutes");
    }

    #[test]
    fn a_local_model_gets_the_time_note_at_a_turns_start_only() {
        let t = 60 * 1_000;
        assert!(clock_due(None, t, false, true), "a session that never had one");
        assert!(clock_due(Some(t), t + 60, true, true), "a new turn a minute later");
        assert!(!clock_due(Some(t), t + 20 * 60, false, true), "a 20-minute turn: no repeat between its requests");
        assert!(!clock_due(Some(t), t + 30, true, true), "not twice in a minute");
        assert!(!clock_due(Some(t), t + 59 * 60, false, true) && clock_due(Some(t), t + 60 * 60, false, true), "within a turn: once an hour");
    }

    #[test]
    fn a_window_under_32k_does_not_grow() {
        assert!(!grows(0) && !grows(16_384) && !grows(31_999));
        assert!(grows(32_000) && grows(1_000_000));
    }
}
