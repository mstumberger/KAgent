//! Root actions in the agent's call path (priv-ops.md section 8): refused from places
//! nobody watches before anything else happens, the tool's own refusal before any card,
//! and what the card says about who may answer it.

use std::time::Duration;

use super::Agent;
use crate::permission::{root_confirmation, Origin, RootConfirm};
use crate::protocol::ToolCall;
use crate::tool::{CallAssessment, PrivilegeMethod, ToolContext};

impl Agent {
    /// A context for a lookup before the call (`prime_with`, `precheck`): the call's services, a short time limit.
    pub(crate) fn lookup_ctx(&self, session_id: &str, call_id: &str, privilege: PrivilegeMethod, timeout: Duration) -> ToolContext {
        ToolContext {
            cancel: tokio_util::sync::CancellationToken::new(),
            timeout,
            privilege,
            max_output_bytes: 256 * 1024,
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            services: self.services.clone(),
        }
    }

    /// This call's card is answered by a click only, whatever the mode (a live guard call the owner did not name himself,
    /// network-guard.md section 13.5): set by the live voice path before the call runs, taken when its card is made.
    pub fn click_only(&self, call_id: &str) {
        let mut set = self.click_only.lock().unwrap();
        if set.len() > 64 {
            set.clear();
        }
        set.insert(call_id.to_string());
    }

    pub(crate) fn take_click_only(&self, call_id: &str) -> bool {
        self.click_only.lock().unwrap().remove(call_id)
    }

    /// Why a root action may not even be asked here: Telegram, an outside agent, read-only mode, or a session nobody
    /// watches (a task, a workflow, a subagent). `None` for every other call.
    /// The same places for a call that is `owner_only` (home-assistant.md section 6.2), with its own sentence, and for one that is
    /// `attended_only` (section 6.5), except Telegram, where the owner writes.
    pub(crate) async fn root_refusal(&self, session_id: &str, call: &ToolCall, a: &CallAssessment, origin: Origin) -> Option<String> {
        if !a.root_action && !a.owner_only && !a.attended_only {
            return None;
        }
        let sentence = |place: &str| {
            if a.root_action {
                crate::permission::root::unattended(place)
            } else if a.owner_only {
                crate::permission::root::owner_only(place, a.ask_reason.as_deref())
            } else {
                crate::permission::root::attended_only(place, a.ask_reason.as_deref())
            }
        };
        // Work nobody attends (a goal turn, what it started, a turn its report woke): no card of a root action goes up.
        if a.root_action && self.permissions.is_unattended(session_id) {
            return Some(sentence("a turn nobody attends"));
        }
        // Telegram is the owner writing: only a root or an owner-only call is refused there (an `attended_only` one is asked as usual).
        let strict = a.root_action || a.owner_only;
        if a.root_action {
            if let RootConfirm::Refused(why) = root_confirmation(self.permissions.mode_for(session_id), origin) {
                return Some(why);
            }
        }
        match origin {
            Origin::Telegram if strict => return Some(sentence("Telegram")),
            Origin::Agent => return Some(sentence("an outside agent")),
            _ => {}
        }
        if self.callers.get(&call.id).is_some() || session_id.starts_with("agent:") {
            return Some(sentence("an outside agent"));
        }
        if self.is_child(session_id) {
            return Some(sentence("a subagent"));
        }
        // A call of an unattended turn whatever its session says (`unattended_now`): only for these calls, the root path is as it was.
        if !a.root_action {
            match crate::model::current_source() {
                crate::model::CallSource::Subagent => return Some(sentence("a subagent")),
                crate::model::CallSource::Task => return Some(sentence("a task or schedule")),
                _ => {}
            }
        }
        let place = self.store().meta(session_id).await.ok().and_then(|m| crate::permission::root::unattended_session(m.origin));
        place.filter(|p| strict || *p != "Telegram").map(sentence)
    }

    /// Refused before any card or spoken question: a root action from an unattended place, or what the tool refuses
    /// first (the root shell switched off). Also called by the live voice path before it asks out loud.
    pub async fn refusal_before_asking(&self, session_id: &str, call: &ToolCall, privilege: PrivilegeMethod, origin: Origin) -> Option<String> {
        let tool = self.tools.get(&call.name)?;
        let input = crate::util::normalize_input(&tool.contract().input_schema, call.input.clone());
        if let Some(why) = self.root_refusal(session_id, call, &tool.assess(&input), origin).await {
            return Some(why);
        }
        let ctx = self.lookup_ctx(session_id, &call.id, privilege, Duration::from_secs(20));
        tokio::time::timeout(Duration::from_secs(20), tool.precheck(&input, &ctx)).await.ok().flatten()
    }

    /// The card's `rootAction` and `voiceOk` for this call. A change of the network guard asked from voice is carded as a root
    /// action (network-guard.md section 13.4): a click, or in `full` the owner's spoken yes; from chat it is a plain card.
    /// `voiceOk` is also set on a rule's card asked from voice in `full` (`ruled`, routes.md section 12.12.2).
    pub(crate) fn root_card(&self, assessment: &CallAssessment, origin: Origin, ruled: bool) -> (bool, bool) {
        let spoken = root_confirmation(self.permissions.mode(), origin) == RootConfirm::Spoken;
        if !assessment.root_action && !(assessment.guard_action && origin == Origin::Voice) {
            return (false, spoken && ruled);
        }
        (true, spoken)
    }
}

/// Whether a card may offer "always" or "for this conversation": not a call that asks every time (`always_ask`, `full_asks`), a root,
/// destructive or root action, one that widens with a phone behind it (remote.md section 9.2), one a hook or a project's rule asks for (`asked`), nor one from an outside agent or Telegram.
pub(crate) fn rememberable(call: &ToolCall, a: &CallAssessment, asked: bool, origin: Origin) -> bool {
    !a.always_ask
        && !a.full_asks
        && !a.privileged
        && !a.destructive
        && !a.root_action
        && !(a.signed_from_phone() && crate::audit::remote::current().is_some())
        && !asked
        && origin != Origin::Agent
        && origin != Origin::Telegram
        && super::listed::shell_rememberable(call)
}
