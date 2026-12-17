//! An action that may have worked is looked up before it is repeated (agent-loop.md B.4, OH-8). A call of a tool that creates something
//! outside the conversation whose run timed out (or whose tool said so) is answered `unknown_outcome` with the lookup that settles it and an
//! idempotency key; a repeat with the same key is refused until that lookup ran in the current turn.

use std::collections::HashMap;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use super::Agent;
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::{OutcomeLookup, ToolOutput};

/// Pending unknown outcomes kept per session.
const MAX_PENDING: usize = 20;

/// `ik_` and the first 12 hex characters of SHA-256 of the tool's name, a newline and the values that identify the thing.
pub fn key(tool: &str, identity: &str) -> String {
    let digest = Sha256::digest(format!("{tool}\n{identity}").as_bytes());
    let hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("ik_{hex}")
}

/// Does a call of `name` with `input` run one of `tools`: an exact name, `name:action` (the call's `action` is that word), or a prefix that
/// ends in `*`?
fn matches(tools: &[String], name: &str, input: &serde_json::Value) -> bool {
    tools.iter().any(|t| match (t.strip_suffix('*'), t.split_once(':')) {
        (Some(prefix), _) => name.starts_with(prefix),
        (None, Some((tool, action))) => tool == name && input.get("action").and_then(|a| a.as_str()) == Some(action),
        (None, None) => t == name,
    })
}

#[derive(Debug, Clone)]
struct Pending {
    key: String,
    tool: String,
    lookup: OutcomeLookup,
    /// The turn in which the lookup ran after the unknown outcome.
    looked_up: Option<String>,
}

#[derive(Default)]
pub(crate) struct Outcomes {
    sessions: Mutex<HashMap<String, Vec<Pending>>>,
}

impl Outcomes {
    /// The refusal of a repeat of `key` while its outcome is unknown and the lookup did not run in `turn`. A repeat after the lookup runs,
    /// and its pending entry is dropped.
    pub fn refusal(&self, session: &str, turn: &str, key: &str) -> Option<String> {
        let mut all = self.sessions.lock().unwrap();
        let list = all.get_mut(session)?;
        let at = list.iter().position(|p| p.key == key)?;
        if list[at].looked_up.as_deref() == Some(turn) {
            list.remove(at);
            return None;
        }
        let p = &list[at];
        Some(ToolOutput::not_done(&format!("this repeats {} with idempotency key {key}, whose outcome is unknown", p.tool), &format!("call {} first, in this turn; if it shows {}, do not create it again", p.lookup.lookup, p.lookup.what)).content)
    }

    pub fn record(&self, session: &str, tool: &str, key: &str, lookup: &OutcomeLookup) {
        let mut all = self.sessions.lock().unwrap();
        let list = all.entry(session.to_string()).or_default();
        list.retain(|p| p.key != key);
        if list.len() >= MAX_PENDING {
            list.remove(0);
        }
        list.push(Pending { key: key.to_string(), tool: tool.to_string(), lookup: lookup.clone(), looked_up: None });
    }

    /// A call of `name` with `input` answered in `turn`: it is the lookup of every pending entry it matches.
    pub fn looked_up(&self, session: &str, turn: &str, name: &str, input: &serde_json::Value) {
        if let Some(list) = self.sessions.lock().unwrap().get_mut(session) {
            for p in list.iter_mut().filter(|p| matches(&p.lookup.tools, name, input)) {
                p.looked_up = Some(turn.to_string());
            }
        }
    }

    pub fn forget(&self, session: &str) {
        self.sessions.lock().unwrap().remove(session);
    }
}

impl Agent {
    /// A repeat of a call whose outcome is unknown, refused before anything is asked or run.
    pub(super) fn outcome_refusal(&self, session_id: &str, turn_id: &str, lookup: Option<&OutcomeLookup>, call: &ToolCall) -> Option<String> {
        let l = lookup?;
        self.results.outcomes.refusal(session_id, turn_id, &key(&call.name, &l.identity))
    }

    /// After the call: a timed-out run (or the tool's own `unknown_outcome`) of a listed tool becomes `unknown_outcome` and is kept as
    /// pending; an answered call that only reads is the lookup of what it matches.
    pub(super) fn outcome_after(&self, session_id: &str, turn_id: &str, lookup: Option<&OutcomeLookup>, call: &ToolCall, (status, content): (ToolCallStatus, String), read_only: bool) -> (ToolCallStatus, String) {
        // The engine's own time-out (`execute_call_from`): the tool may have done it before the answer was lost.
        let timed_out = status == ToolCallStatus::Error && content.starts_with("timed out after ");
        // Only a call that reads is a lookup.
        if read_only && matches!(status, ToolCallStatus::Ok | ToolCallStatus::Incomplete) {
            self.results.outcomes.looked_up(session_id, turn_id, &call.name, &call.input);
        }
        let Some(l) = lookup else { return (status, content) };
        if !(timed_out || status == ToolCallStatus::UnknownOutcome) {
            return (status, content);
        }
        let k = key(&call.name, &l.identity);
        self.results.outcomes.record(session_id, &call.name, &k, l);
        (ToolCallStatus::UnknownOutcome, ToolOutput::unknown_outcome(&format!("{} ({})", l.what, if timed_out { "the call timed out" } else { content.trim() }), &l.lookup, &k).content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup() -> OutcomeLookup {
        OutcomeLookup { what: "the ticket \"Fix it\"".into(), lookup: "tickets list with text \"Fix it\"".into(), tools: vec!["tickets:list".into()], identity: "p\nnote\nFix it".into() }
    }

    #[test]
    fn the_key_is_stable_and_names_the_tool_and_the_thing() {
        let a = key("tickets", "p\nnote\nFix it");
        assert_eq!((a.len(), a.starts_with("ik_")), (15, true));
        assert_eq!(a, key("tickets", "p\nnote\nFix it"));
        assert_ne!(a, key("tickets", "p\nnote\nFix that"));
        assert_ne!(a, key("calendar_change", "p\nnote\nFix it"));
    }

    #[test]
    fn a_repeat_waits_for_a_lookup_in_the_same_turn() {
        let o = Outcomes::default();
        let k = key("tickets", &lookup().identity);
        o.record("s", "tickets", &k, &lookup());
        let why = o.refusal("s", "t1", &k).unwrap();
        assert_eq!(why, format!("not done: this repeats tickets with idempotency key {k}, whose outcome is unknown. Next: call tickets list with text \"Fix it\" first, in this turn; if it shows the ticket \"Fix it\", do not create it again."));
        assert!(o.refusal("s", "t1", "ik_other").is_none(), "another key is not refused");
        assert!(o.refusal("other", "t1", &k).is_none(), "another session is not refused");
        // A lookup of an earlier turn does not count.
        let list = serde_json::json!({"action": "list"});
        o.looked_up("s", "t1", "tickets", &list);
        assert!(o.refusal("s", "t2", &k).is_some());
        // Another action of the same tool is no lookup.
        o.looked_up("s", "t2", "tickets", &serde_json::json!({"action": "add"}));
        assert!(o.refusal("s", "t2", &k).is_some());
        // Of this turn it does, once: the repeat runs and the entry is gone.
        o.looked_up("s", "t2", "tickets", &list);
        assert!(o.refusal("s", "t2", &k).is_none());
        assert!(o.refusal("s", "t3", &k).is_none());
    }

    #[test]
    fn a_prefix_names_every_tool_of_a_server() {
        let none = serde_json::json!({});
        assert!(matches(&["mcp__files__*".into()], "mcp__files__list", &none));
        assert!(!matches(&["mcp__files__*".into()], "mcp__tracker__list", &none));
        assert!(matches(&["router_lists".into()], "router_lists", &none) && !matches(&["router_lists".into()], "router_lists2", &none));
        assert!(matches(&["tickets:list".into()], "tickets", &serde_json::json!({"action": "list"})) && !matches(&["tickets:list".into()], "tickets", &none));
    }
}
