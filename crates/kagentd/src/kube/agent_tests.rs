//! The `kube` tool in the REAL agent (kubernetes.md section 1): off it is offered to no model and refused; on it reads without a card, also
//! where nobody watches, never for the live voice model; the audit file holds no secret.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{ToolCall, ToolCallStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::fake::{rig, Rig, MARKER};
use super::tool::NAME;

struct World {
    r: Rig,
    agent: Arc<Agent>,
    session: String,
}

async fn world(enabled: bool, mode: PermissionMode) -> World {
    let r = rig(enabled);
    r.answer("get_pods", include_str!("testdata/pods.json"));
    r.answer("logs", &format!("password={MARKER}\n"));
    let store = SessionStore::new(r.dir.path().join("sessions")).unwrap();
    let session = store.create("kube").await.unwrap().id;
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(super::tool::KubeTool::new(r.kube.clone())));
    registry.register(Arc::new(kagent_core::tools::shell::Shell::new()));
    let (events, _) = broadcast::channel(64);
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(Arc::new(kagent_core::audit::AuditLog::open(&r.dir.path().join("audit.jsonl")).unwrap())),
        model: Arc::new(crate::home::agent_tests::Script::default()),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_millis(200)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_tool_groups(Some(crate::settings::DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect()));
    super::gate(&agent, r.kube.clone());
    World { r, agent, session }
}

impl World {
    async fn call(&self, turn: &str, input: serde_json::Value) -> (ToolCallStatus, String) {
        self.tool(NAME, turn, input).await
    }

    async fn tool(&self, name: &str, turn: &str, input: serde_json::Value) -> (ToolCallStatus, String) {
        let call = ToolCall { id: uuid::Uuid::new_v4().to_string(), name: name.into(), input };
        let (msg, status) = self.agent.execute_call(&self.session, turn, &call, &CancellationToken::new(), PrivilegeMethod::None).await;
        (status, msg.content)
    }

    fn offered(&self) -> bool {
        self.agent.advertised_specs().iter().any(|s| s.name == NAME)
    }
}

fn pods() -> serde_json::Value {
    json!({"action": "list", "kind": "pod", "namespace": "shop"})
}

#[tokio::test]
async fn off_hides_and_refuses() {
    let w = world(false, PermissionMode::Full).await;
    assert!(!w.offered(), "off: offered to no model");
    let (status, text) = w.call("turn", pods()).await;
    assert_eq!(status, ToolCallStatus::Denied, "{text}");
    w.r.patch(json!({"kube": {"enabled": true}}));
    assert!(w.offered(), "the switch counts from the next look on");
    assert_eq!(w.call("turn", pods()).await.0, ToolCallStatus::Ok);
    w.r.patch(json!({"kube": {"enabled": false}}));
    let before = w.r.calls().len();
    assert_eq!((w.offered(), w.call("turn", pods()).await.0, w.r.calls().len()), (false, ToolCallStatus::Denied, before));
}

#[tokio::test]
async fn a_read_has_no_card_in_any_mode_and_runs_unattended() {
    for mode in [PermissionMode::ReadOnly, PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let w = world(true, mode).await;
        let logs = json!({"action": "logs", "name": "web", "namespace": "shop", "cluster": "prod"});
        assert_eq!(w.call("turn", logs.clone()).await.0, ToolCallStatus::Ok, "{mode:?}");
        for source in [CallSource::Task, CallSource::Subagent] {
            assert_eq!(CALL_SOURCE.scope(source, w.call("turn", logs.clone())).await.0, ToolCallStatus::Ok, "{mode:?} {source:?}");
        }
    }
}

#[tokio::test]
async fn the_live_voice_model_is_not_given_it_and_is_refused() {
    use crate::live::brain::select_tools;
    use crate::sections::VoiceBrain;
    let w = world(true, PermissionMode::Full).await;
    for mode in [VoiceBrain::Live, VoiceBrain::Auto, VoiceBrain::Routed] {
        assert!(!select_tools(w.agent.advertised_specs(), mode, &["kube".to_string()]).iter().any(|t| t.name == NAME), "{mode:?}");
    }
    let (status, text) = w.call("live", pods()).await;
    assert!(status == ToolCallStatus::Denied && text.contains("not for the live voice") && w.r.calls().is_empty(), "{text}");
}

#[tokio::test]
async fn the_marker_is_in_no_audit_line_and_in_no_conversation() {
    let w = world(true, PermissionMode::Full).await;
    for input in [pods(), json!({"action": "logs", "name": "web", "namespace": "shop"}), json!({"action": "clusters"}), json!({"action": "list", "kind": "node", "cluster": "cloud"})] {
        w.call("turn", input).await;
    }
    let audit = std::fs::read_to_string(w.r.dir.path().join("audit.jsonl")).unwrap();
    assert!(audit.lines().count() >= 4 && !audit.contains(MARKER), "{audit}");
    let folder = w.r.dir.path().join("sessions");
    for e in std::fs::read_dir(folder).unwrap().flatten().filter(|e| e.path().is_file()) {
        assert!(!std::fs::read_to_string(e.path()).unwrap_or_default().contains(MARKER));
    }
}

/// Section 8, with Kubernetes switched off: nobody is asked in a task or a subagent, the line is refused; in a chat it waits for a card.
#[tokio::test]
async fn a_raw_cluster_command_is_refused_unattended_also_while_it_is_off() {
    let w = world(false, PermissionMode::Full).await;
    // No such program: were the guard gone, the line would end with an error of the shell, never at a cluster.
    let line = json!({"command": "/nonexistent-kagent-folder/kubectl get pods"});
    for source in [CallSource::Task, CallSource::Subagent] {
        let (status, text) = CALL_SOURCE.scope(source, w.tool("shell", "turn", line.clone())).await;
        assert!(status == ToolCallStatus::Denied && text.contains("a cluster command"), "{source:?}: {text}");
    }
    let (status, text) = w.tool("shell", "turn", line).await;
    assert!(status != ToolCallStatus::Ok && !text.contains("exit code"), "nobody answered the card, so nothing ran: {text}");
}
