//! Actions offered only where the owner is (security review 1 of #309, V1). A session nobody watches (a task, a workflow, a subagent), an
//! outside agent's and a turn the owner sent from Telegram are not offered them: the action is taken out of the tool's schema and
//! description there. It is refused there too when it runs (`owner_only`). The list is EMPTY: `ui voice_start` was the one entry, and the
//! tool no longer has it at all (voice-audio.md section 4, rule 2). The machinery stays for the next such action, and its tests set a list.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use super::Agent;
use crate::protocol::Via;
use crate::tool::ToolSpec;

/// `(tool, action)`: offered only where the owner is. Empty in the daemon; a test sets it.
static ATTENDED_ACTIONS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Set the actions that are offered only where the owner is. A test hook: it exists only in a test build or with the `testkit` feature, never
/// in a release build, and it is hidden from the docs (the daemon sets none).
#[doc(hidden)]
#[cfg(any(test, feature = "testkit"))]
pub fn set_attended_actions(list: &[(&str, &str)]) {
    *ATTENDED_ACTIONS.lock().unwrap() = list.iter().map(|(t, a)| (t.to_string(), a.to_string())).collect();
}

/// The sessions whose running turn came from Telegram, and the ones whose turn the daemon started, with what started it.
#[derive(Default)]
pub(crate) struct Places(Mutex<HashSet<String>>, Mutex<HashMap<String, &'static str>>);

/// What the first message of an alert's session starts with (alerts.md section 1): its turn was started by the alert, not by the owner.
pub const ALERT_TASK: &str = "[Starting task of this alert session]";

/// What started a turn with this input when it was not the owner. A subagent's and a task's turn are known by their source already.
fn started_by(text: &str, via: Via) -> Option<&'static str> {
    if text.starts_with(ALERT_TASK) {
        return Some("a turn an alert started");
    }
    (via == Via::Watch).then_some("a turn the screen watch started")
}

/// `spec` without `action`: out of the `action` enum, and out of the description (`voice_start / voice_stop` reads `voice_stop`).
pub fn without_action(mut spec: ToolSpec, action: &str) -> ToolSpec {
    if let Some(values) = spec.input_schema.pointer_mut("/properties/action/enum").and_then(|v| v.as_array_mut()) {
        values.retain(|v| v.as_str() != Some(action));
    }
    for form in [format!("{action} / "), format!(" / {action}"), format!("{action}, "), format!(", {action}"), action.to_string()] {
        spec.description = spec.description.replace(&form, "");
    }
    spec
}

impl Agent {
    /// The call `Tool::assess_for` is asked about.
    pub(crate) fn site<'a>(&self, session_id: &'a str, call_id: &'a str, origin: crate::permission::Origin) -> crate::tool::CallSite<'a> {
        // A call from voice is the owner's session, whatever ran in the conversation before it.
        let started_by = if origin == crate::permission::Origin::Voice { None } else { self.conduct.places.1.lock().unwrap().get(session_id).copied() };
        crate::tool::CallSite { session_id, call_id, origin, started_by }
    }

    /// A turn starts: where it came from is kept, and a new turn of the owner with a task file gets the file first, then his message,
    /// read last (agent-loop.md I.2). Whether the task note was given.
    pub(crate) async fn turn_opening(&self, session_id: &str, state: &super::state::SessionState, input: &super::state::TurnInput) -> anyhow::Result<bool> {
        self.mark_place(session_id, input.via);
        self.mark_starter(session_id, input);
        Ok(!input.resume && self.task_note_before(session_id, state, &input.text, input.via).await?)
    }

    /// A turn of `session_id` starts with an input that came `via`.
    pub(crate) fn mark_place(&self, session_id: &str, via: Via) {
        let mut remote = self.conduct.places.0.lock().unwrap();
        if via == Via::Telegram {
            remote.insert(session_id.to_string());
        } else {
            remote.remove(session_id);
        }
    }

    /// What started the turn that opens now. A turn tried again is still what it was: its text is the last message that started one, and
    /// what is known of it stays when that text does not say.
    fn mark_starter(&self, session_id: &str, input: &super::state::TurnInput) {
        let mut started = self.conduct.places.1.lock().unwrap();
        match started_by(&input.text, input.via) {
            Some(what) => {
                started.insert(session_id.to_string(), what);
            }
            None if input.resume => {}
            None => {
                started.remove(session_id);
            }
        }
    }

    /// Whether the owner is where `session_id` runs: not a task, a workflow, a subagent, an outside agent or a Telegram turn.
    pub(crate) fn attended_here(&self, session_id: &str) -> bool {
        !self.unattended_now(session_id) && !session_id.starts_with("agent:") && !self.conduct.places.0.lock().unwrap().contains(session_id)
    }

    /// `spec` as `session_id` is offered it.
    pub(crate) fn offer(&self, session_id: &str, spec: ToolSpec) -> ToolSpec {
        let hidden: Vec<String> = ATTENDED_ACTIONS.lock().unwrap().iter().filter(|(t, _)| *t == spec.name).map(|(_, a)| a.clone()).collect();
        if hidden.is_empty() || self.attended_here(session_id) {
            return spec;
        }
        hidden.iter().fold(spec, |s, a| without_action(s, a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The daemon offers no action to the owner alone: `voice_start` is not in the `ui` tool at all (voice-audio.md section 4).
    #[test]
    fn the_list_of_actions_for_the_owner_alone_is_empty_until_a_test_sets_one() {
        assert!(ATTENDED_ACTIONS.lock().unwrap().is_empty());
    }

    #[test]
    fn an_action_is_taken_out_of_the_schema_and_the_description() {
        let spec = ToolSpec {
            name: "ui".into(),
            description: "show: switch the view; voice_start / voice_stop; theme: dark".into(),
            input_schema: json!({"type": "object", "properties": {"action": {"type": "string", "enum": ["show", "voice_start", "voice_stop"]}}}),
        };
        let got = without_action(spec, "voice_start");
        assert_eq!(got.description, "show: switch the view; voice_stop; theme: dark");
        assert_eq!(got.input_schema["properties"]["action"]["enum"], json!(["show", "voice_stop"]));
    }
}
