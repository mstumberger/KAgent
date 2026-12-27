//! The audit log says which Paired device is behind a tool call (remote.md section 13): the device whose message started the turn, though
//! the turn runs in a task of its own; and nothing for a turn of the window.

mod common;
use common::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::audit::AuditLog;
use kagent_core::model::ModelResponse;
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;

#[tokio::test]
async fn a_turn_keeps_the_device_that_started_it_and_a_card_names_who_answered() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, mut events) = broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::mut_("probe_c", &Arc::new(Mutex::new(Spans::default())))));
    let broker = PermissionBroker::new(etx.clone(), Duration::from_secs(30));
    let step = |id: &str| ModelResponse { tool_calls: vec![call(id, "probe_c")], ..Default::default() };
    let done = || ModelResponse { text: "done".into(), ..Default::default() };
    let audit = dir.path().join("audit.jsonl");
    let cfg = config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(Arc::new(AuditLog::open(&audit).unwrap())),
        model: Arc::new(ScriptedModel::new(vec![step("1"), done(), step("2"), done()])),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: broker.clone(),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let phone = RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), remote_session: Some("rs_5e6f7a8b".into()), ..Default::default() };
    // The phone starts a turn and the window answers its card; then the other way round.
    for (starts, answers) in [(Some(phone.clone()), None), (None, Some(phone.clone()))] {
        scope(starts, async { agent.send(&session, "go".into(), Default::default()).await }).await.unwrap();
        let card = wait_event(&mut events, 30, |e| matches!(e, AgentEvent::ApprovalRequested(_))).await;
        let AgentEvent::ApprovalRequested(card) = card else { panic!() };
        assert!(scope(answers, async { broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click) }).await);
        wait_event(&mut events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await;
    }
    let text = std::fs::read_to_string(&audit).unwrap();
    let records: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let of = |kind: &str| records.iter().filter(|r| r["kind"] == kind).map(|r| (r["data"]["remote"].clone(), r["data"]["stepUp"].clone())).collect::<Vec<_>>();
    assert_eq!(of("toolCall"), [(json!(phone), Value::Null), (Value::Null, Value::Null)]);
    assert_eq!(of("approval"), [(Value::Null, Value::Null), (json!(phone), json!(false))]);
}
