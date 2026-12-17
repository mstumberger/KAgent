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

    /// Why a root action may not even be asked here: Telegram, an outside agent, read-only mode, or a session nobody
    /// watches (a task, a workflow, a subagent). `None` for every other call.
    pub(crate) async fn root_refusal(&self, session_id: &str, call: &ToolCall, root_action: bool, origin: Origin) -> Option<String> {
        if !root_action {
            return None;
        }
        if let RootConfirm::Refused(why) = root_confirmation(self.permissions.mode(), origin, false) {
            return Some(why);
        }
        if self.callers.get(&call.id).is_some() || session_id.starts_with("agent:") {
            return Some(crate::permission::root::unattended("an outside agent"));
        }
        if self.is_child(session_id) {
            return Some(crate::permission::root::unattended("a subagent"));
        }
        let place = self.store().meta(session_id).await.ok().and_then(|m| crate::permission::root::unattended_session(m.origin));
        place.map(crate::permission::root::unattended)
    }

    /// Refused before any card or spoken question: a root action from an unattended place, or what the tool refuses
    /// first (the root shell switched off). Also called by the live voice path before it asks out loud.
    pub async fn refusal_before_asking(&self, session_id: &str, call: &ToolCall, privilege: PrivilegeMethod, origin: Origin) -> Option<String> {
        let tool = self.tools.get(&call.name)?;
        let input = crate::util::normalize_input(&tool.contract().input_schema, call.input.clone());
        if let Some(why) = self.root_refusal(session_id, call, tool.assess(&input).root_action, origin).await {
            return Some(why);
        }
        let ctx = self.lookup_ctx(session_id, &call.id, privilege, Duration::from_secs(20));
        tokio::time::timeout(Duration::from_secs(20), tool.precheck(&input, &ctx)).await.ok().flatten()
    }

    /// The card's `rootAction` and `voiceOk` for this call.
    pub(crate) fn root_card(&self, assessment: &CallAssessment, origin: Origin) -> (bool, bool) {
        if !assessment.root_action {
            return (false, false);
        }
        (true, root_confirmation(self.permissions.mode(), origin, assessment.unsayable) == RootConfirm::Spoken)
    }
}
