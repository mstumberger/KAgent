//! The D5 rule in the REAL agent (permission engine, broker): the card is asked in every mode, no rule or allowance covers it, it is
//! refused where nobody is, and a denied card changes nothing. The model is a script.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::audit::AuditLog;
use kagent_core::model::{CallSource, ModelClient, ModelDelta, ModelRequest, ModelResponse, CALL_SOURCE};
use kagent_core::permission::{AllowRule, ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode, ToolOverride};
use kagent_core::protocol::{AgentEvent, Role, ToolCall, ToolCallStatus, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::REASON;
use crate::sections::TasksSection;
use crate::tasks::store::policy::{Missed, Policy};
use crate::tasks::store::TaskStore;
use crate::tasks::TasksTool;

#[derive(Default)]
struct Script(Mutex<VecDeque<Vec<ToolCall>>>);

#[async_trait]
impl ModelClient for Script {
    async fn complete(&self, _r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        Ok(match self.0.lock().unwrap().pop_front() {
            Some(calls) => ModelResponse { tool_calls: calls, ..Default::default() },
            None => ModelResponse { text: "done".into(), ..Default::default() },
        })
    }
}

struct Rig {
    agent: Arc<Agent>,
    store: Arc<TaskStore>,
    events: broadcast::Sender<AgentEvent>,
    model: Arc<Script>,
    session: String,
    task: String,
    _dir: tempfile::TempDir,
}

fn call_of(input: Value) -> ToolCall {
    ToolCall { id: format!("c{}", uuid::Uuid::new_v4().simple()), name: "tasks".into(), input }
}

async fn rig(mode: PermissionMode) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let audit = Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    let (events, _) = broadcast::channel(1024);
    let store = TaskStore::load(dir.path(), events.clone(), TasksSection::default());
    let task = store.add(crate::tasks::store::TaskInput::parse(json!({"title": "Backup", "what": "x", "kind": "remind", "schedule": "daily 09:00"})).unwrap(), chrono::Local::now()).unwrap().id;
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(TasksTool::new(store.clone())));
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = sessions.create("tasks").await.unwrap().id;
    let model = Arc::new(Script::default());
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(audit),
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: sessions,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let r = Rig { agent, store, events, model, session, task, _dir: dir };
    let hello = TurnOpts { by_owner: true, ..Default::default() };
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "hello".into(), Via::Text, hello).await.unwrap() else { panic!("nothing runs") };
    handle.wait().await;
    r
}

struct Done {
    cards: Vec<ApprovalRequest>,
    status: ToolCallStatus,
    text: String,
}

impl Rig {
    fn set(&self) -> Value {
        json!({"action": "update", "id": self.task, "policy": {"missed": "catch_up_one"}})
    }

    fn policy(&self) -> Policy {
        self.store.get(&self.task).unwrap().policy
    }

    /// Answer every card with `answer` until `over`.
    async fn answer(&self, over: impl Fn() -> bool, mut rx: broadcast::Receiver<AgentEvent>, answer: &ApprovalDecision) -> Vec<ApprovalRequest> {
        let mut cards = Vec::new();
        while !over() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(r))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                self.agent.broker().resolve(&r.request_id, answer.clone(), ApprovalVia::Click);
                cards.push(r);
            }
        }
        cards
    }

    async fn call_from(&self, input: Value, source: CallSource, answer: ApprovalDecision) -> Done {
        let (a, s, call) = (self.agent.clone(), self.session.clone(), call_of(input));
        let rx = self.events.subscribe();
        let running = tokio::spawn(CALL_SOURCE.scope(source, async move { a.execute_call(&s, "turn", &call, &CancellationToken::new(), PrivilegeMethod::None).await }));
        let cards = self.answer(|| running.is_finished(), rx, &answer).await;
        let (msg, status) = running.await.unwrap();
        Done { cards, status, text: msg.content }
    }

    async fn call(&self, input: Value, answer: ApprovalDecision) -> Done {
        self.call_from(input, CallSource::Chat, answer).await
    }

    /// A whole turn of `session` started by a message, the model asking for one call.
    async fn turn(&self, session: &str, via: Via, input: Value) -> (Vec<ApprovalRequest>, Vec<String>) {
        self.model.0.lock().unwrap().push_back(vec![call_of(input)]);
        let rx = self.events.subscribe();
        let opts = TurnOpts { by_owner: true, ..Default::default() };
        let SendOutcome::Started { handle, .. } = self.agent.send_with(session, "go".into(), via, opts).await.unwrap() else { panic!("nothing runs") };
        let waiting = tokio::spawn(async move { handle.wait().await });
        let cards = self.answer(|| waiting.is_finished(), rx, &ApprovalDecision::AllowOnce).await;
        waiting.await.unwrap();
        let messages = self.agent.store().load_messages(session).await.unwrap();
        (cards, messages.iter().filter(|m| m.role == Role::Tool).map(|m| m.content.clone()).collect())
    }
}

fn no() -> ApprovalDecision {
    ApprovalDecision::Deny { reason: None }
}

#[tokio::test]
async fn the_card_is_asked_in_every_mode_past_any_rule_and_a_denied_one_changes_nothing() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let r = rig(mode).await;
        let rule = || AllowRule { tool: "tasks".into(), prefix: String::new() };
        r.agent.permissions().add_rule(rule());
        r.agent.permissions().add_session_rule(&r.session, rule());
        r.agent.permissions().set_overrides([("tasks".to_string(), ToolOverride::Allow)].into());
        let done = r.call(r.set(), no()).await;
        let card = done.cards.first().unwrap_or_else(|| panic!("{mode:?}: no card ({})", done.text));
        assert_eq!((done.status, card.reason.as_str(), card.can_remember), (ToolCallStatus::Denied, REASON, false), "{mode:?}");
        assert_eq!(card.summary, r#"tasks: change the task "Backup", with the schedule policy: missed time: run once when possible; last run still going: skip this time; no pause between runs"#);
        assert!(r.policy().is_default(), "{mode:?}: a denied card changes nothing");
        let done = r.call(r.set(), ApprovalDecision::AllowOnce).await;
        assert_eq!((done.cards.len(), done.status), (1, ToolCallStatus::Ok), "{}", done.text);
        assert_eq!(r.policy().missed, Missed::CatchUpOne);
    }
}

#[tokio::test]
async fn a_session_allowance_does_not_cover_the_next_call() {
    let r = rig(PermissionMode::Ask).await;
    let first = r.call(r.set(), ApprovalDecision::AllowSession).await;
    assert_eq!(first.cards.len(), 1);
    let again = r.call(r.set(), no()).await;
    assert_eq!((again.cards.len(), again.status), (1, ToolCallStatus::Denied), "asked again: {}", again.text);
}

#[tokio::test]
async fn an_unattended_call_is_refused_before_any_card() {
    let r = rig(PermissionMode::Full).await;
    let refused = |text: &str, place: &str| assert!(text.starts_with("not executed: this is never done from") && text.contains(place), "{place}: {text}");
    for (source, place) in [(CallSource::Task, "a task or schedule"), (CallSource::Subagent, "a subagent")] {
        let done = r.call_from(r.set(), source, ApprovalDecision::AllowOnce).await;
        assert!(done.cards.is_empty() && done.status == ToolCallStatus::Denied);
        refused(&done.text, place);
    }
    let task_session = r.agent.store().create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    let (cards, results) = r.turn(&task_session, Via::Task, r.set()).await;
    assert!(cards.is_empty(), "{results:?}");
    refused(results.last().unwrap(), "a task");
    let (cards, results) = r.turn(&r.session, Via::Telegram, r.set()).await;
    assert!(cards.is_empty(), "{results:?}");
    refused(results.last().unwrap(), "Telegram");
    let (a, s, call) = (r.agent.clone(), r.session.clone(), call_of(r.set()));
    let rx = r.events.subscribe();
    let running = tokio::spawn(async move { a.execute_agent_call(&s, &call, &CancellationToken::new(), PrivilegeMethod::None).await });
    let cards = r.answer(|| running.is_finished(), rx, &ApprovalDecision::AllowOnce).await;
    let (msg, status) = running.await.unwrap();
    assert!(cards.is_empty() && status == ToolCallStatus::Denied);
    refused(&msg.content, "an outside agent");
    assert!(r.policy().is_default(), "nothing changed");
}

#[tokio::test]
async fn add_with_a_policy_asks_and_reading_it_does_not() {
    let r = rig(PermissionMode::Ask).await;
    let add = json!({"action": "add", "what": "check", "kind": "remind", "schedule": "daily 10:00", "policy": {"overlap": "queue_one", "cooldown_sec": 600}});
    let done = r.call(add.clone(), no()).await;
    assert_eq!((done.cards.len(), r.store.list().len()), (1, 1), "denied: no task is added");
    let done = r.call(add, ApprovalDecision::AllowOnce).await;
    assert!(done.status == ToolCallStatus::Ok && done.text.contains("policy: missed time: skip it; last run still going: run once after it; pause 10 min from the last start"), "{}", done.text);
    for input in [json!({"action": "list"}), json!({"action": "history", "id": r.task}), json!({"action": "add", "what": "plain"})] {
        let done = r.call(input.clone(), no()).await;
        assert!(done.cards.is_empty() && done.status == ToolCallStatus::Ok, "{input}: {}", done.text);
    }
}

#[tokio::test]
async fn a_policy_that_would_be_refused_is_refused_before_the_card() {
    let r = rig(PermissionMode::Ask).await;
    for (input, needle) in [
        (json!({"action": "update", "id": r.task, "policy": {"cooldown_sec": 604801}}), "cooldownSec must be between"),
        (json!({"action": "update", "id": r.task, "policy": {"sometimes": 1}}), "invalid policy"),
        (json!({"action": "update", "id": "nope", "policy": {}}), "no task nope"),
    ] {
        let done = r.call(input.clone(), ApprovalDecision::AllowOnce).await;
        assert!(done.cards.is_empty() && done.text.contains(needle), "{input}: {}", done.text);
    }
    assert!(r.policy().is_default());
}
