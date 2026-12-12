//! Scenarios of tools.md section 19b: the model asks the owner through `ask_owner`, the
//! card is a question with its options, and the owner's answer (or dismissal) comes back
//! as the result of the call. The rig is the one of `common/`.

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::ask::{AskAccess, AskOwner, ASK_SUMMARY, ASK_TOOL};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;

struct Rig {
    agent: Arc<Agent>,
    broker: Arc<PermissionBroker>,
    store: SessionStore,
    events: broadcast::Receiver<AgentEvent>,
    session: String,
    _dir: tempfile::TempDir,
}

async fn rig(responses: Vec<ModelResponse>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, erx) = broadcast::channel(256);
    let access = AskAccess::default();
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(AskOwner::new(access.clone())));
    let model = common::ScriptedModel::new(responses);
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    Rig { broker: agent.broker().clone(), agent, store, events: erx, session, _dir: dir }
}

fn calls(input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: "call_ask".into(), name: ASK_TOOL.into(), input }], ..Default::default() }
}

fn says(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

async fn next_card(events: &mut broadcast::Receiver<AgentEvent>) -> ApprovalRequest {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let AgentEvent::ApprovalRequested(request) = events.recv().await.expect("event channel open") {
                break request;
            }
        }
    })
    .await
    .expect("the card was raised")
}

#[tokio::test]
async fn the_answer_of_the_owner_is_the_result_of_the_call() {
    let question = json!({"questions": [{"question": "Which engine type?", "header": "Engine type",
        "options": [{"label": "Hybrid", "description": "samples plus synthesis"}, {"label": "Synthesis"}], "multiSelect": false}]});
    let r = rig(vec![calls(question.clone()), says("done")]).await;
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "ask me".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };

    // The card (tools.md section 19b): a question, its options in `input` (parsed, so
    // `multiSelect` and the empty fields are there).
    let card = next_card(&mut events).await;
    assert_eq!((card.kind, card.tool.as_str(), card.summary.as_str(), card.can_remember), (ApprovalKind::Question, ASK_TOOL, ASK_SUMMARY, false));
    assert_eq!(card.input, json!({"questions": [{"question": "Which engine type?", "header": "Engine type",
        "options": [{"label": "Hybrid", "description": "samples plus synthesis", "preview": ""}, {"label": "Synthesis", "description": "", "preview": ""}], "multiSelect": false}]}), "the card carries the questions");

    assert!(r.broker.resolve(&card.request_id, ApprovalDecision::Answer { answer: json!({"Which engine type?": "Hybrid"}) }, ApprovalVia::Click));
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let answer = stored.iter().find(|m| m.tool_name.as_deref() == Some(ASK_TOOL)).expect("the result of ask_owner");
    assert_eq!(answer.content, "{\"answers\":{\"Which engine type?\":\"Hybrid\"}}");
    assert!(!answer.is_error, "an answer is not an error");
}

#[tokio::test]
async fn a_dismissed_question_tells_the_model_to_go_on() {
    let question = json!({"questions": [{"question": "A or B?", "header": "Pick", "options": [{"label": "A"}, {"label": "B"}]}]});
    let r = rig(vec![calls(question.clone()), says("done")]).await;
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "ask".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let card = next_card(&mut events).await;
    assert!(r.broker.resolve(&card.request_id, ApprovalDecision::Deny { reason: Some("never mind".into()) }, ApprovalVia::Click));
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let answer = stored.iter().find(|m| m.tool_name.as_deref() == Some(ASK_TOOL)).expect("the result of ask_owner");
    assert_eq!(answer.content, "the owner did not answer (never mind); go on without it");
    assert!(!answer.is_error, "a dismissal is an answer, not a failure");
}

#[tokio::test]
async fn a_bad_input_is_an_error_the_model_can_fix() {
    let r = rig(vec![calls(json!({"questions": [{"question": "only one option", "header": "Pick", "options": [{"label": "A"}]}]})), says("done")]).await;
    let outcome = r.agent.send_with(&r.session, "ask".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let answer = stored.iter().find(|m| m.tool_name.as_deref() == Some(ASK_TOOL)).expect("the result of ask_owner");
    assert!(answer.is_error && answer.content.contains("2 to 4 options"), "{answer:?}");
    assert!(r.broker.pending().is_empty(), "no card for a call that was refused");
}
