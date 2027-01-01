//! The tool in the REAL agent (permission engine, broker) on the rig's folders; the model is a script.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::model::{CallSource, ModelClient, ModelDelta, ModelRequest, ModelResponse, CALL_SOURCE};
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::test_rig::{rig, Rig};
use super::tests_runs::repo;
use super::tool::{all_local, SecCell, SecurityCheckTool, NAME};

pub(super) struct Script(pub Mutex<VecDeque<Vec<ToolCall>>>);

#[async_trait]
impl ModelClient for Script {
    async fn complete(&self, _r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        Ok(match self.0.lock().unwrap().pop_front() {
            Some(calls) => ModelResponse { tool_calls: calls, ..Default::default() },
            None => ModelResponse { text: "done".into(), ..Default::default() },
        })
    }
}

pub(super) struct Desk {
    pub r: Rig,
    pub agent: Arc<Agent>,
    pub events: broadcast::Sender<AgentEvent>,
    pub session: String,
    pub model: Arc<Script>,
}

pub(super) fn call(input: Value) -> ToolCall {
    ToolCall { id: format!("c{}", uuid::Uuid::new_v4().simple()), name: NAME.into(), input }
}

pub(super) async fn desk(local: bool) -> Desk {
    let r = rig();
    let cell: SecCell = Default::default();
    let _ = cell.set(r.sec.clone());
    let mut registry = ToolRegistry::new();
    let store = SessionStore::new(r.dir.path().join("sessions")).unwrap();
    registry.register(Arc::new(SecurityCheckTool::new(cell, Arc::new(move |_| local)).with_sessions(store.clone())));
    let session = store.create("checks").await.unwrap().id;
    let (events, _) = broadcast::channel(1024);
    let model = Arc::new(Script(Mutex::default()));
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let settings = r.settings.clone();
    agent.set_group_gate(super::tool::GROUP, Arc::new(move || settings.read().unwrap().seccheck_config().enabled));
    let d = Desk { r, agent, events, session, model };
    // The owner wrote here.
    let SendOutcome::Started { handle, .. } = d.agent.send_with(&d.session, "hello".into(), Via::Text, TurnOpts { by_owner: true, ..Default::default() }).await.unwrap() else { panic!() };
    handle.wait().await;
    d
}

impl Desk {
    /// One call from `source`; every card is answered yes.
    pub async fn run(&self, session: &str, turn: &str, source: CallSource, input: Value) -> (Vec<ApprovalRequest>, ToolCallStatus, String) {
        let (a, s, t, c) = (self.agent.clone(), session.to_string(), turn.to_string(), call(input));
        let mut rx = self.events.subscribe();
        let running = tokio::spawn(CALL_SOURCE.scope(source, kagent_core::audit::remote::scope(kagent_core::audit::remote::current(), async move { a.execute_call(&s, &t, &c, &CancellationToken::new(), PrivilegeMethod::None).await })));
        let mut cards = Vec::new();
        while !running.is_finished() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(q))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                self.agent.broker().resolve(&q.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click);
                cards.push(q);
            }
        }
        let (message, status) = running.await.unwrap();
        (cards, status, message.content)
    }

    pub async fn chat(&self, input: Value) -> (Vec<ApprovalRequest>, ToolCallStatus, String) {
        self.run(&self.session, "turn", CallSource::Chat, input).await
    }

    fn started(&self) -> usize {
        self.r.records.kept.lock().unwrap().len()
    }
}

#[tokio::test]
async fn run_asks_every_time_in_full_mode_and_offers_no_always() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    for _ in 0..2 {
        let (cards, status, text) = d.chat(json!({"action": "run", "target": t.id, "check": "files"})).await;
        assert_eq!(cards.len(), 1, "{text}");
        assert!(!serde_json::to_value(&cards[0]).unwrap()["rememberable"].as_bool().unwrap_or(false), "no Always");
        assert!(cards[0].summary.contains("files") && status == ToolCallStatus::Ok && text.contains(".env"), "{text}");
    }
    let (cards, _, text) = d.chat(json!({"action": "report"})).await;
    assert!(cards.is_empty() && text.contains(".env") && text.contains("No findings is not proof of safety."), "{text}");
    let (cards, _, text) = d.chat(json!({"action": "list"})).await;
    assert!(cards.is_empty() && text.contains(&t.id) && text.contains("proven"), "{text}");
}

#[tokio::test]
async fn run_is_refused_before_a_card_where_the_owner_did_not_ask() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    let input = json!({"action": "run", "target": t.id, "check": "files"});
    // A task or workflow, a subagent or worker, the live voice model.
    for (turn, source) in [("turn", CallSource::Task), ("turn", CallSource::Subagent), ("live", CallSource::Voice)] {
        let (cards, status, text) = d.run(&d.session, turn, source, input.clone()).await;
        assert!(cards.is_empty() && status == ToolCallStatus::Denied, "{source:?}: {text}");
    }
    // A session nobody of the owner's wrote in: a task, a hook, screen watch, a captured page, an outside agent's run.
    for origin in [SessionOrigin::Task, SessionOrigin::Subagent] {
        let other = d.agent.store().create_with("s", origin, None).await.unwrap().id;
        let (cards, status, text) = d.run(&other, "turn", CallSource::Chat, input.clone()).await;
        assert!(cards.is_empty() && status != ToolCallStatus::Ok, "{origin:?}: {text}");
    }
    let unmarked = d.agent.store().create("s").await.unwrap().id;
    d.model.0.lock().unwrap().push_back(vec![call(input.clone())]);
    let SendOutcome::Started { handle, .. } = d.agent.send_with(&unmarked, "from an alert or an outside agent".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!() };
    handle.wait().await;
    let (cards, _, text) = d.run(&unmarked, "turn", CallSource::Chat, input.clone()).await;
    assert!(cards.is_empty() && text.contains("not executed"), "{text}");
    // A paired device behind.
    let phone = kagent_core::audit::remote::RemoteOrigin { device: "d_1".into(), name: "phone".into(), ..Default::default() };
    let (cards, status, text) = kagent_core::audit::remote::scope(Some(phone), d.chat(input)).await;
    assert!(cards.is_empty() && status != ToolCallStatus::Ok && text.contains("paired device"), "{text}");
    assert_eq!(d.started(), 0, "nothing ran");
}

#[tokio::test]
async fn switched_off_an_extra_parameter_and_a_free_address_are_refused_without_a_card() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    for input in [json!({"action": "run", "target": "https://example.org", "check": "files"}), json!({"action": "run", "target": t.id, "check": "files", "args": "-x"}), json!({"action": "list", "target": t.id}), json!({"action": "run", "target": t.id, "check": "proof"}), json!({"action": "scan"})] {
        let (cards, status, text) = d.chat(input.clone()).await;
        assert!(cards.is_empty() && status != ToolCallStatus::Ok, "{input}: {text}");
    }
    d.r.owner_sets(json!({"enabled": false}));
    let (cards, status, text) = d.chat(json!({"action": "list"})).await;
    assert!(cards.is_empty() && status == ToolCallStatus::Denied, "{text}");
    assert_eq!(d.started(), 0);
}

#[tokio::test]
async fn a_model_that_is_not_local_gets_counts_and_no_path_unless_the_owner_allowed_it() {
    let d = desk(false).await;
    let t = repo(&d.r, "work", &[".env"]);
    let (_, _, ran) = d.chat(json!({"action": "run", "target": t.id, "check": "files"})).await;
    let (_, _, report) = d.chat(json!({"action": "report"})).await;
    for text in [&ran, &report] {
        assert!(!text.contains(".env") && !text.contains(&t.value) && text.contains("1 medium") && text.contains("on the page"), "{text}");
    }
    d.r.owner_sets(json!({"cloudReports": true}));
    let (_, _, report) = d.chat(json!({"action": "report", "target": t.id})).await;
    assert!(report.contains(".env"), "{report}");
}

#[tokio::test]
async fn selftest_passes_and_touches_no_target() {
    let d = desk(true).await;
    let (cards, status, text) = d.chat(json!({"action": "selftest"})).await;
    assert!(cards.is_empty() && status == ToolCallStatus::Ok && !text.contains("FAILED"), "{text}");
    assert!(text.contains("proof: positive ok, negative ok") && text.contains("inventory: positive ok, negative ok") && text.contains("attack signs: positive ok, negative ok") && text.contains("files: positive ok, negative ok"), "{text}");
    for check in ["server-listen", "server-ssh", "server-updates", "server-services", "server-files", "server-logs"] {
        assert!(text.contains(&format!("{check}: positive ok, negative ok")), "{text}");
    }
    assert_eq!(d.started(), 0);
}

#[test]
fn a_turn_with_no_known_model_is_not_local() {
    let r = rig();
    let providers = kagent_providers::ProviderStore::load(r.dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    assert!(!all_local(&providers, None));
    assert!(!all_local(&providers, Some(&kagent_core::content_rule::TurnScope { project: None, refs: vec!["nowhere::model".into()] })));
}

#[test]
fn the_tool_is_small_and_in_its_group() {
    let tool = SecurityCheckTool::new(Default::default(), Arc::new(|_| false));
    let contract = kagent_core::tool::Tool::contract(&tool);
    let size = contract.description.len() + serde_json::to_string(&contract.input_schema).unwrap().len();
    println!("security_check description+schema: {size}");
    assert!(size <= 1800, "{size}");
    assert_eq!(kagent_core::tools::group_of(NAME), "seccheck");
}
