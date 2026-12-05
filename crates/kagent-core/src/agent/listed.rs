//! The allow list in the agent's call path (allow-list.md sections 1 and 5): which shell call may be matched here, the
//! match itself, and the card's Always that makes the narrowest entry.

use serde_json::Value;

use super::Agent;
use crate::allowlist::{literal_entry, match_command, ListedRun};
use crate::permission::{Origin, LISTED_REASON};
use crate::protocol::ToolCall;
use crate::tool::CallAssessment;

fn expand_tilde(p: &str) -> String {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::Path::new(&home).join(rest).to_string_lossy().to_string(),
        _ => p.to_string(),
    }
}

/// A shell call the list could allow at all: no `sudo`, no `background`, nothing that asks in every mode.
fn plain_shell(call: &ToolCall, a: &CallAssessment) -> bool {
    let flag = |k: &str| call.input.get(k).and_then(Value::as_bool) == Some(true);
    call.name == "shell" && !flag("sudo") && !flag("background") && !a.privileged && !a.root_action && !a.destructive && !a.always_ask
}

impl Agent {
    /// The place may use the list: the owner's chat or voice, not an outside agent, not a subagent or workflow worker.
    /// The session's own origin (a task, Telegram, a workflow run) is checked by `listed_match`.
    fn listed_place(&self, session_id: &str, call: &ToolCall, origin: Origin) -> bool {
        matches!(origin, Origin::Chat | Origin::Voice)
            && self.callers.get(&call.id).is_none()
            && !session_id.starts_with("agent:")
            && !self.is_child(session_id)
    }

    /// The match of a call, without the session's origin (the live voice gate, whose session is the owner's voice).
    pub(crate) fn listed_sync(&self, session_id: &str, call: &ToolCall, a: &CallAssessment, origin: Origin) -> Option<ListedRun> {
        if !self.listed_place(session_id, call, origin) || !plain_shell(call, a) {
            return None;
        }
        let command = call.input.get("command").and_then(Value::as_str)?;
        let cwd = call.input.get("cwd").and_then(Value::as_str).map(expand_tilde);
        let entries = self.permissions.allow_list().entries();
        match_command(&entries, command, cwd.as_deref()).ok().map(|m| ListedRun { entry: m.id, command: command.to_string(), argv: m.argv })
    }

    /// The entry of the allow list this shell call matches, where the list applies (allow-list.md section 1.1).
    pub(crate) async fn listed_match(&self, session_id: &str, call: &ToolCall, a: &CallAssessment, origin: Origin) -> Option<ListedRun> {
        let run = self.listed_sync(session_id, call, a, origin)?;
        let unattended = self.store().meta(session_id).await.ok().and_then(|m| crate::permission::root::unattended_session(m.origin));
        unattended.is_none().then_some(run)
    }

    /// Whether the engine's answer was the list's (then the run is noted for the audit record and counted).
    pub(crate) fn listed_allowed(&self, call: &ToolCall, reason: &str, listed: Option<&ListedRun>) -> bool {
        match listed {
            Some(run) if reason == format!("{LISTED_REASON}{}", run.entry) => {
                self.permissions.allow_list().note_run(&call.id, &run.entry);
                true
            }
            _ => false,
        }
    }
}

/// The card of a shell call offers Always only when the narrowest entry can be made from it (allow-list.md section 5).
pub(crate) fn shell_rememberable(call: &ToolCall) -> bool {
    let flag = |k: &str| call.input.get(k).and_then(Value::as_bool) == Some(true);
    call.name != "shell" || (!flag("sudo") && !flag("background") && call.input.get("command").and_then(Value::as_str).is_some_and(|c| literal_entry(c).is_ok()))
}
