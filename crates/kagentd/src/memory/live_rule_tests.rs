//! The shared decision (routes.md section 12.11) for a tool call that has no turn of a provider model behind it: the live voice
//! model's calls and an outside agent's are decided without a scope, so the scope an earlier pipeline turn recorded for the same
//! session never lets a ruled project's memory into them.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::ToolCall;
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::rule_tests::{rig, LOCAL};
use super::*;

const SECRET: &str = "zebrahollow vault opens with the acme lever";

#[tokio::test]
async fn the_live_model_and_an_outside_agent_get_no_ruled_memory_even_after_an_allowed_turn() {
    let r = rig("", json!({"mode": "localOnly"})).await;
    r.hub.set_gate(Arc::new(ProviderGate(r.providers.clone())));
    r.put("vault-lever", SECRET, Some(&r.acme));
    let mut registry = ToolRegistry::new();
    r.hub.register(&mut registry);
    let (events, _) = broadcast::channel(64);
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(r.providers.clone())),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(r._dir.path().join("sessions")).unwrap(),
        events,
        config: Arc::new(|_| AgentConfig { model_ref: LOCAL.into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 2, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None }),
        on_rules_changed: None,
    });
    // The session's last pipeline turn used the local model only: its scope lets the memory in.
    r.hub.set_scope("voice-1", RecallScope { project: None, refs: vec![LOCAL.into()] });
    let call = ToolCall { id: "c1".into(), name: "memory_get".into(), input: json!({"name": "vault-lever"}) };
    let cancel = CancellationToken::new();
    let (turn, _) = agent.execute_call("voice-1", "turn-1", &call, &cancel, PrivilegeMethod::default()).await;
    assert!(turn.content.contains("zebrahollow"), "a call of the turn: {}", turn.content);
    let (live, _) = agent.execute_call("voice-1", "live", &call, &cancel, PrivilegeMethod::default()).await;
    assert!(!live.content.contains("zebrahollow") && live.content.contains("there is no memory named 'vault-lever'"), "the live model: {}", live.content);
    let (outside, _) = agent.execute_agent_call("voice-1", &call, &cancel, PrivilegeMethod::default()).await;
    assert!(!outside.content.contains("zebrahollow"), "an outside agent: {}", outside.content);
}
