//! A change of the network guard asked from voice (network-guard.md sections 13.4, 13.7): carded as a root action, the spoken
//! confirm counts only in `full` from a live call, never from a Brain turn of voice or for a call the live path marked click only;
//! from chat it stays a plain card. Each of these fails before N7.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::root_tests::agent_with;
use crate::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, Origin, PermissionMode};
use crate::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use crate::tool::{CallAssessment, PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput};

struct GuardProbe;

#[async_trait::async_trait]
impl Tool for GuardProbe {
    fn contract(&self) -> &ToolContract {
        static C: std::sync::OnceLock<ToolContract> = std::sync::OnceLock::new();
        C.get_or_init(|| ToolContract::read_only("router_block_ip", "test", json!({"type": "object"})).mutating(crate::tool::SideEffect::Network, crate::tool::Risk::High))
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let mut a = CallAssessment::from_contract(self.contract(), "block 203.0.113.9 at the router for 1 hour".into(), "router_block_ip".into());
        a.always_ask = true;
        a.guard_action = true;
        a.unsayable = input.get("unsayable").and_then(Value::as_bool).unwrap_or(false);
        a
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok("ran"))
    }
}

/// One call with `turn` from `origin`, its card answered by `via` (a refused answer is then denied by a click). A spoken answer goes
/// through `resolve_spoken` with the mode of the moment, as the daemon does.
async fn run(agent: &Arc<crate::agent::Agent>, events: &tokio::sync::broadcast::Sender<AgentEvent>, session: &str, call: ToolCall, turn: &str, origin: Origin, via: ApprovalVia) -> (Option<ApprovalRequest>, ToolCallStatus) {
    let mut rx = events.subscribe();
    let (a, s, t) = (agent.clone(), session.to_string(), turn.to_string());
    let running = tokio::spawn(async move { a.execute_call_from(&s, &t, &call, &CancellationToken::new(), PrivilegeMethod::None, origin).await });
    let mut card = None;
    while !running.is_finished() {
        if let Ok(Ok(AgentEvent::ApprovalRequested(r))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
            let taken = if via == ApprovalVia::Voice { agent.broker().resolve_spoken(&r.request_id, ApprovalDecision::AllowOnce, agent.permissions().mode() == crate::permission::PermissionMode::Full) } else { agent.broker().resolve(&r.request_id, ApprovalDecision::AllowOnce, via) };
            if !taken {
                agent.broker().resolve(&r.request_id, ApprovalDecision::Deny { reason: Some("test".into()) }, ApprovalVia::Click);
            }
            card = Some(r);
        }
    }
    (card, running.await.unwrap().1)
}

fn call(id: &str, unsayable: bool) -> ToolCall {
    ToolCall { id: id.into(), name: "router_block_ip".into(), input: json!({"unsayable": unsayable}) }
}

#[tokio::test]
async fn a_guard_change_from_voice_is_confirmed_like_a_root_action() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let dir = tempfile::tempdir().unwrap();
        let (agent, events) = agent_with(dir.path(), mode, vec![Arc::new(GuardProbe)], None);
        let s = agent.store().create("voice").await.unwrap().id;
        let full = mode == PermissionMode::Full;
        // A live call: the card is a root card, the voice answers it only in full.
        let (card, status) = run(&agent, &events, &s, call("c1", false), "live", Origin::Voice, ApprovalVia::Voice).await;
        let card = card.expect("a card in every mode");
        assert!(card.root_action && !card.privileged && !card.can_remember, "{mode:?}");
        assert_eq!((card.voice_ok, status), (full, if full { ToolCallStatus::Ok } else { ToolCallStatus::Denied }), "{mode:?}");
        // Not sayable (a prefix, an ambiguous name), marked click only by the live path, or a Brain turn of voice: a click outside
        // full; in full the owner's plain spoken yes (his decision of 2026-12-16; KAgent says its summary).
        let want = |c: Option<ApprovalRequest>, status| assert_eq!((c.unwrap().voice_ok, status), (full, if full { ToolCallStatus::Ok } else { ToolCallStatus::Denied }), "{mode:?}");
        let (card, status) = run(&agent, &events, &s, call("c2", true), "live", Origin::Voice, ApprovalVia::Voice).await;
        want(card, status);
        agent.click_only("c3");
        let (card, status) = run(&agent, &events, &s, call("c3", false), "live", Origin::Voice, ApprovalVia::Voice).await;
        want(card, status);
        let (card, status) = run(&agent, &events, &s, call("c4", false), "turn", Origin::Voice, ApprovalVia::Voice).await;
        want(card, status);
        // From chat: the plain card of an always_ask call as before (full in chat lets it through), never a root card.
        let (card, status) = run(&agent, &events, &s, call("c5", false), "turn", Origin::Chat, ApprovalVia::Click).await;
        assert!(card.is_none_or(|c| !c.root_action && !c.voice_ok) && status == ToolCallStatus::Ok, "{mode:?}");
    }
}
