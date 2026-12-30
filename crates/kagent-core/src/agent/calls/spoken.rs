//! How a call that comes from voice is judged before it runs.

use std::time::Duration;

use super::super::rule_doors::DoorGate;
use super::super::Agent;
use crate::permission::{Decision, Origin};
use crate::protocol::ToolCall;
use crate::tool::{CallAssessment, PrivilegeMethod};
use crate::util::normalize_input;

impl Agent {
    /// Let the tool look up what its question will say (`Tool::prime`), before `voice_gate`.
    pub async fn prime_call(&self, call: &ToolCall) {
        self.prime_call_as("", call, PrivilegeMethod::Sudo).await
    }

    /// `prime_call` with the context of the call (a lookup through the root helper uses `privilege`).
    pub async fn prime_call_as(&self, session_id: &str, call: &ToolCall, privilege: PrivilegeMethod) {
        let Some(tool) = self.tools.get(&call.name) else { return };
        // Nothing is looked up for a call that will be refused.
        self.load_left_out(session_id).await;
        if self.left_out_refusal(session_id, &call.name, &call.input).is_some() {
            return;
        }
        // Not behind a project's door before the owner's click (routes.md section 12.12).
        if !session_id.is_empty() && !matches!(self.door_gate(session_id, call, true).await, DoorGate::Pass) {
            return;
        }
        let input = normalize_input(&tool.contract().input_schema, call.input.clone());
        let ctx = self.lookup_ctx(session_id, &call.id, privilege, Duration::from_secs(20));
        let _ = tokio::time::timeout(Duration::from_secs(20), tool.prime_with(&input, &ctx)).await;
    }

    /// How a call that comes from voice is judged, without running anything: its
    /// assessment, and whether it must be confirmed first. That is when the permission
    /// engine would ask (a card), and also when the tool is `always_ask`: `full` lets
    /// those through in chat, but a voice model must never type into a terminal or
    /// change a setting on its own word (voice.md section 12). Hooks are not
    /// consulted: a hook that asks still raises its card when the call runs.
    pub fn voice_gate(&self, session_id: &str, call: &ToolCall) -> Option<(CallAssessment, bool)> {
        let tool = self.tools.get(&call.name)?;
        let input = normalize_input(&tool.contract().input_schema, call.input.clone());
        let assessment = self.named(session_id, tool.assess_for(&input, &self.site(session_id, &call.id, Origin::Voice)));
        // Every entry of the allow list applies from voice (allow-list.md section 9): a matched call is not asked out loud.
        let listed = self.listed_sync(session_id, call, &assessment, Origin::Voice);
        let engine_asks = matches!(self.permissions.evaluate_listed(session_id, &call.name, &assessment, Origin::Voice, listed.as_ref().map(|l| l.entry.as_str())), Decision::Ask { .. });
        // What is refused in every mode is not asked out loud first: the call goes on and gets its refusal.
        let refused = assessment.refuse.is_some() || self.left_out_refusal(session_id, &call.name, &input).is_some();
        let ask = !refused && (engine_asks || (assessment.always_ask && !assessment.read_only));
        Some((assessment, ask))
    }
}
