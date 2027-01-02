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

/// The sessions whose running turn came from Telegram, and who started the last turn of each: `None` the owner, else what did.
#[derive(Default)]
pub(crate) struct Places(Mutex<HashSet<String>>, Mutex<HashMap<String, Option<&'static str>>>);

/// What the first message of an alert's session starts with (alerts.md section 1): its turn was started by the alert, not by the owner.
pub const ALERT_TASK: &str = "[Starting task of this alert session]";

/// Every turn nobody marked as the owner's (`TurnOpts::by_owner`): a captured page, a comment on a diff, KRunner, whatever comes next.
const NOT_THE_OWNERS: &str = "a turn that no message of the owner started";

/// A turn the owner typed that then read a message he did not type at the machine.
const TOOK_IN: &str = "a turn that took in a message the owner did not type at the machine";

/// What started a turn with this input; `None` only for the owner's own message. Not on this list is refused, never allowed.
fn started_by(input: &super::state::TurnInput) -> Option<&'static str> {
    match input.via {
        _ if input.text.starts_with(ALERT_TASK) => Some("a turn an alert started"),
        Via::Watch => Some("a turn the screen watch started"),
        Via::Agent => Some("a turn a report started"),
        Via::Text | Via::Voice | Via::Telegram if input.by_owner => None,
        _ => Some(NOT_THE_OWNERS),
    }
}

/// What starts a turn with this input, for the marks of unattended work (permission/unattended.rs).
fn turn_by(input: &super::state::TurnInput) -> crate::permission::TurnBy {
    use crate::permission::TurnBy;
    match input.via {
        Via::Agent => TurnBy::Report,
        // Only a turn that is marked as the owner's own message (`TurnOpts::by_owner`) is his: a comment on a diff, a captured page
        // and whatever comes next are not, and a turn that is tried again is what it was, whatever message stands last in it (a
        // message steered into a goal turn is typed text).
        Via::Text | Via::Voice | Via::Telegram if input.by_owner => TurnBy::Owner,
        Via::Text | Via::Voice | Via::Telegram | Via::Task | Via::Watch | Via::Note => TurnBy::Other,
    }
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
        let started_by = if origin == crate::permission::Origin::Voice { None } else { self.not_typed_because(session_id) };
        crate::tool::CallSite { session_id, call_id, origin, started_by }
    }

    /// Why the turn of `session_id` is not one the owner typed at the machine, as it stands now; none: it is one.
    pub fn not_typed_because(&self, session_id: &str) -> Option<&'static str> {
        self.conduct.places.1.lock().unwrap().get(session_id).copied().unwrap_or(Some(NOT_THE_OWNERS))
    }

    /// A turn starts: where it came from is kept, and a new turn of the owner with a task file gets the file first, then his message,
    /// read last (agent-loop.md I.2). Whether the task note was given.
    pub(crate) async fn turn_opening(&self, session_id: &str, state: &super::state::SessionState, input: &super::state::TurnInput) -> anyhow::Result<bool> {
        self.mark_place(session_id, input.via);
        // What unattended work left running does not bring the owner back when it reports (permission/unattended.rs).
        let by = turn_by(input);
        {
            let mut meta = state.meta.lock().await;
            if meta.after_unattended {
                self.permissions.remember_unattended(session_id);
            }
            self.permissions.turn_starts(session_id, by);
            let after = self.permissions.after_unattended(session_id);
            if meta.after_unattended != after {
                meta.after_unattended = after;
                // Not stored: the mark in memory holds until the daemon stops, and a turn does not fail for it.
                if let Err(e) = self.store.save_meta(&meta).await {
                    tracing::warn!(session_id, "the mark of unattended work could not be stored: {e:#}");
                }
            }
        }
        self.conduct.places.1.lock().unwrap().insert(session_id.to_string(), started_by(input));
        Ok(!input.resume && self.task_note_before(session_id, state, &input.text, input.via).await?)
    }

    /// The running turn of `session_id` reads an input that was queued into it. One that the owner did not type at the machine
    /// (Telegram, a paired phone, his voice, a comment on a diff) makes the rest of the turn no longer his own typed turn: what
    /// is offered only there (a card for a secret) is not offered after it.
    pub(crate) fn took_in(&self, session_id: &str, input: &super::state::TurnInput) {
        if !(input.by_owner && input.via == Via::Text && input.remote.is_none()) {
            self.took_in_outside(session_id);
        }
    }

    /// The same for words that reach a conversation beside its queue: spoken words and the results of the live voice's tools
    /// (`append_external`), and the note that tells a running turn of a queued message before the turn reads it.
    pub(crate) fn took_in_outside(&self, session_id: &str) {
        self.conduct.places.1.lock().unwrap().insert(session_id.to_string(), Some(TOOK_IN));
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

    /// A turn tried again that was not the owner's own is not his because a typed message stands last in it.
    #[test]
    fn a_turn_tried_again_is_the_owners_only_when_it_was() {
        use crate::permission::TurnBy;
        let input = |via, resume, by_owner| crate::agent::state::TurnInput { text: "x".into(), via, system_suffix: None, images: Vec::new(), resume, after_limit: false, by_owner, remote: None, words: None };
        assert_eq!(turn_by(&input(Via::Text, true, false)), TurnBy::Other);
        assert_eq!(turn_by(&input(Via::Text, true, true)), TurnBy::Owner);
        assert_eq!(turn_by(&input(Via::Text, false, false)), TurnBy::Other, "text nobody marked as the owner's message");
        assert_eq!(turn_by(&input(Via::Telegram, false, true)), TurnBy::Owner);
        assert_eq!(turn_by(&input(Via::Agent, true, true)), TurnBy::Report);
        assert_eq!(turn_by(&input(Via::Task, false, false)), TurnBy::Other);
    }
}
