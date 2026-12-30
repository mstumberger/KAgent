//! `ack_alerts` in the REAL agent (permission engine, broker, audit log) on a temporary folder; the model is a script, the alerts are made here.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, ToolHooks, TurnOpts};
use kagent_core::audit::AuditLog;
use kagent_core::model::{CallSource, ModelClient, ModelDelta, ModelRequest, ModelResponse, CALL_SOURCE};
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message, Role, ToolCall, ToolCallStatus, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{PrivilegeMethod, ToolRegistry, ToolServices};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::super::{AlertManager, AlertStatus, Hit, ListAlerts, Severity};
use super::{AckAlerts, NAME};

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

pub const YES: ApprovalDecision = ApprovalDecision::AllowOnce;

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub alerts: Arc<AlertManager>,
    pub agent: Arc<Agent>,
    pub events: broadcast::Sender<AgentEvent>,
    model: Arc<Script>,
    pub session: String,
}

pub struct Done {
    pub cards: Vec<ApprovalRequest>,
    pub status: ToolCallStatus,
    pub text: String,
}

pub fn ack(input: Value) -> ToolCall {
    ToolCall { id: format!("c{}", uuid::Uuid::new_v4().simple()), name: NAME.into(), input }
}

pub async fn rig(mode: PermissionMode) -> Rig {
    rig_with(mode, None).await
}

pub async fn rig_with(mode: PermissionMode, hooks: Option<Arc<dyn ToolHooks>>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let audit = Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    let (events, _) = broadcast::channel(1024);
    let alerts = AlertManager::new(dir.path().join("alerts.json"), events.clone(), Some(audit.clone()), false);
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(ListAlerts::new(alerts.clone())));
    registry.register(Arc::new(AckAlerts::new(alerts.clone())));
    let services = hooks.map(|h| {
        let journal = Arc::new(kagent_core::journal::ChangeJournal::new(dir.path().join("changes")).unwrap());
        let services = Arc::new(ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
        *services.hooks.write().unwrap() = Some(h);
        services
    });
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("alerts").await.unwrap().id;
    let model = Arc::new(Script::default());
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services,
        hooks: None,
        audit: Some(audit),
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let r = Rig { dir, alerts, agent, events, model, session };
    // The owner wrote here: what is called next is asked in a turn of theirs.
    let hello = TurnOpts { by_owner: true, ..Default::default() };
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "hello".into(), Via::Text, hello).await.unwrap() else { panic!("nothing runs") };
    handle.wait().await;
    r
}

impl Rig {
    pub fn raise(&self, rule: &'static str, severity: Severity, title: &str) -> String {
        self.raise_key(rule, severity, title, title)
    }

    pub fn raise_key(&self, rule: &'static str, severity: Severity, title: &str, key: &str) -> String {
        self.alerts
            .hit(Hit { rule, key: key.into(), severity, title: title.into(), cause: "c".into(), evidence: "e".into(), proposal: "p".into(), threshold: None, cooldown: Duration::from_secs(3600) })
            .unwrap()
            .id
    }

    /// The owner's mix: 2 high persistence, 2 review persistence, 2 ordinary.
    pub fn typical(&self) -> [String; 6] {
        [
            self.raise("persist-unit", Severity::High, "Systemd unit new: /home/me/.config/systemd/user/hermes-gateway.service"),
            self.raise("persist-unit", Severity::High, "Systemd unit new: /home/me/.config/systemd/user/other.service"),
            self.raise("persist-unit", Severity::Review, "Systemd unit changed: /etc/systemd/system/cups.service"),
            self.raise("persist-shell-rc", Severity::Info, "Shell startup file changed: /home/me/.config/fish/config.fish"),
            self.raise("oom-kill", Severity::Review, "Out of memory: whoopsie was killed"),
            self.raise("disk-space", Severity::Info, "Disk / is 91% full"),
        ]
    }

    pub fn status(&self, id: &str) -> AlertStatus {
        self.alerts.get(id).unwrap().status
    }

    pub fn open(&self) -> usize {
        self.alerts.open_count()
    }

    /// One call of the chat; the card is answered with `answer`.
    pub async fn call(&self, input: Value, answer: ApprovalDecision) -> Done {
        self.run(ack(input), "turn", CallSource::Chat, answer, |_| {}).await
    }

    /// One call as `turn` ("live": the live voice model) of a turn from `source`; `before` runs while the card waits.
    pub async fn run(&self, call: ToolCall, turn: &str, source: CallSource, answer: ApprovalDecision, before: impl Fn(&ApprovalRequest)) -> Done {
        let (a, s, t) = (self.agent.clone(), self.session.clone(), turn.to_string());
        let rx = self.events.subscribe();
        let running = tokio::spawn(CALL_SOURCE.scope(source, async move { a.execute_call(&s, &t, &call, &CancellationToken::new(), PrivilegeMethod::None).await }));
        self.finish(running, rx, answer, before).await
    }

    pub async fn finish(&self, running: tokio::task::JoinHandle<(Message, ToolCallStatus)>, rx: broadcast::Receiver<AgentEvent>, answer: ApprovalDecision, before: impl Fn(&ApprovalRequest)) -> Done {
        let cards = self.answer_until(|| running.is_finished(), rx, answer, before).await;
        let (msg, status) = running.await.unwrap();
        Done { cards, status, text: msg.content }
    }

    async fn answer_until(&self, over: impl Fn() -> bool, mut rx: broadcast::Receiver<AgentEvent>, answer: ApprovalDecision, before: impl Fn(&ApprovalRequest)) -> Vec<ApprovalRequest> {
        let mut cards = Vec::new();
        while !over() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(r))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                before(&r);
                self.agent.broker().resolve(&r.request_id, answer.clone(), ApprovalVia::Click);
                cards.push(r);
            }
        }
        cards
    }

    pub async fn session_of(&self, origin: SessionOrigin) -> String {
        self.agent.store().create_with("s", origin, None).await.unwrap().id
    }

    /// A whole turn of `session` started by the message `text`, the model asking for one call; the cards and the tool results.
    pub async fn turn(&self, session: &str, text: &str, via: Via, input: Value) -> (Vec<ApprovalRequest>, Vec<String>) {
        self.turn_with(session, text, via, TurnOpts { by_owner: true, ..Default::default() }, input).await
    }

    pub async fn turn_with(&self, session: &str, text: &str, via: Via, opts: TurnOpts, input: Value) -> (Vec<ApprovalRequest>, Vec<String>) {
        self.model.0.lock().unwrap().push_back(vec![ack(input)]);
        let rx = self.events.subscribe();
        let SendOutcome::Started { handle, .. } = self.agent.send_with(session, text.into(), via, opts).await.unwrap() else { panic!("nothing runs") };
        self.results(session, handle, rx).await
    }

    /// The last turn of `session` tried again, the model asking for one call.
    pub async fn retry(&self, session: &str, input: Value) -> (Vec<ApprovalRequest>, Vec<String>) {
        self.model.0.lock().unwrap().push_back(vec![ack(input)]);
        let rx = self.events.subscribe();
        let Ok(SendOutcome::Started { handle, .. }) = self.agent.retry(session).await else { panic!("nothing runs") };
        self.results(session, handle, rx).await
    }

    async fn results(&self, session: &str, handle: kagent_core::agent::TurnHandle, rx: broadcast::Receiver<AgentEvent>) -> (Vec<ApprovalRequest>, Vec<String>) {
        let waiting = tokio::spawn(async move { handle.wait().await });
        let cards = self.answer_until(|| waiting.is_finished(), rx, YES, |_| {}).await;
        waiting.await.unwrap();
        let messages = self.agent.store().load_messages(session).await.unwrap();
        (cards, messages.iter().filter(|m| m.role == Role::Tool).map(|m| m.content.clone()).collect())
    }

    /// The audit records of an acknowledge.
    pub fn records(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.path().join("audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|r| r["data"]["action"] == json!("acknowledged")).collect()
    }
}
