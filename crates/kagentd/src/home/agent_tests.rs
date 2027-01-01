//! The `home` tool in the REAL agent (home-assistant.md sections 1 and 6): the group gate (off: not offered, refused at execution), the
//! permission engine and the places nobody watches. The model is a script that asks for the calls a test names; Home Assistant is the fake.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{AllowRule, ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::tool_tests::{rig, Rig};

/// A model that asks for the calls of its script, one batch per request, then answers "done". It keeps the names of the tools each
/// request declared.
#[derive(Default)]
pub struct Script {
    pub batches: Mutex<VecDeque<Vec<ToolCall>>>,
    pub declared: Mutex<Vec<Vec<String>>>,
}

#[async_trait]
impl ModelClient for Script {
    async fn complete(&self, r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.declared.lock().unwrap().push(r.tools.iter().map(|t| t.name.clone()).collect());
        Ok(match self.batches.lock().unwrap().pop_front() {
            Some(calls) => ModelResponse { tool_calls: calls, ..Default::default() },
            None => ModelResponse { text: "done".into(), ..Default::default() },
        })
    }
}

pub struct World {
    pub r: Rig,
    pub agent: Arc<Agent>,
    pub events: broadcast::Sender<AgentEvent>,
    pub model: Arc<Script>,
    pub session: String,
}

/// The agent with the `home` tool only, behind its gate, in `mode`, with `rules` remembered.
pub async fn world(enabled: bool, mode: PermissionMode, rules: Vec<AllowRule>) -> World {
    world_with(enabled, mode, rules, None).await
}

/// `world` with the daemon's `PreToolUse` hooks.
pub async fn world_with(enabled: bool, mode: PermissionMode, rules: Vec<AllowRule>, hooks: Option<Arc<dyn kagent_core::agent::ToolHooks>>) -> World {
    let r = rig(enabled).await;
    let services = hooks.map(|h| {
        let journal = Arc::new(kagent_core::journal::ChangeJournal::new(r._dir.path().join("changes")).unwrap());
        let services = Arc::new(kagent_core::tool::ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
        *services.hooks.write().unwrap() = Some(h);
        services
    });
    let store = SessionStore::new(r._dir.path().join("sessions")).unwrap();
    let session = store.create("home").await.unwrap().id;
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(super::tool::HomeTool::new(r.home.clone()).with_sessions(store.clone())));
    let (events, _) = broadcast::channel(256);
    let model = Arc::new(Script::default());
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, rules)),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_tool_groups(Some(crate::settings::DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect()));
    super::gate(&agent, r.home.clone());
    World { r, agent, events, model, session }
}

pub fn act(id: &str, ids: &[&str], command: &str) -> ToolCall {
    ToolCall { id: id.into(), name: "home".into(), input: json!({"action": "act", "entity_ids": ids, "command": command}) }
}

/// How a card is answered: by whom, and with what.
#[derive(Debug, Clone, Copy)]
pub enum Answer {
    /// "Always" on the card: a remembered rule of the card's key.
    Always,
    /// "This session": an allowance of the card's key for this conversation.
    Session,
    Click(bool),
    /// The owner's spoken yes, with the mode `full` read at the answer.
    Spoken,
}

impl World {
    /// One call (`turn` "live" is a call of the live voice model), its card answered as `answer`; the card, the status, the text.
    pub async fn call(&self, call: ToolCall, turn: &str, answer: Answer) -> (Option<ApprovalRequest>, ToolCallStatus, String) {
        let mut rx = self.events.subscribe();
        let (a, s, t) = (self.agent.clone(), self.session.clone(), turn.to_string());
        let running = tokio::spawn(async move { a.execute_call(&s, &t, &call, &CancellationToken::new(), PrivilegeMethod::None).await });
        self.answer_while(running, &mut rx, answer).await
    }

    pub async fn answer_while(&self, running: tokio::task::JoinHandle<(kagent_core::protocol::Message, ToolCallStatus)>, rx: &mut broadcast::Receiver<AgentEvent>, answer: Answer) -> (Option<ApprovalRequest>, ToolCallStatus, String) {
        let mut card = None;
        while !running.is_finished() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(r))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                self.answer(&r, answer);
                card = Some(r);
            }
        }
        let (msg, status) = running.await.unwrap();
        (card, status, msg.content)
    }

    /// A whole turn `via`, the model asking for `calls`; the tool results of the turn.
    pub async fn turn(&self, via: Via, calls: Vec<ToolCall>, answer: Answer) -> (Vec<ApprovalRequest>, Vec<String>) {
        self.model.batches.lock().unwrap().push_back(calls);
        let mut rx = self.events.subscribe();
        let SendOutcome::Started { handle, .. } = self.agent.send_with(&self.session, "do it".into(), via, TurnOpts::default()).await.unwrap() else { panic!("nothing runs") };
        let waiting = tokio::spawn(async move { handle.wait().await });
        let mut cards = Vec::new();
        while !waiting.is_finished() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(r))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                self.answer(&r, answer);
                cards.push(r);
            }
        }
        waiting.await.unwrap();
        let messages = self.agent.store().load_messages(&self.session).await.unwrap();
        (cards, messages.iter().filter(|m| m.role == kagent_core::protocol::Role::Tool).map(|m| m.content.clone()).collect())
    }

    fn answer(&self, r: &ApprovalRequest, answer: Answer) {
        let broker = self.agent.broker();
        let full = self.agent.permissions().mode() == PermissionMode::Full;
        match answer {
            Answer::Click(true) => broker.resolve(&r.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click),
            Answer::Click(false) => broker.resolve(&r.request_id, ApprovalDecision::Deny { reason: Some("test".into()) }, ApprovalVia::Click),
            Answer::Always => broker.resolve(&r.request_id, ApprovalDecision::AllowAlways, ApprovalVia::Click),
            Answer::Session => broker.resolve(&r.request_id, ApprovalDecision::AllowSession, ApprovalVia::Click),
            Answer::Spoken => broker.resolve_spoken(&r.request_id, ApprovalDecision::AllowOnce, full),
        };
    }

    pub fn posts(&self) -> Vec<String> {
        self.r.m.lock().unwrap().calls()
    }

    pub fn requests(&self) -> usize {
        self.r.m.lock().unwrap().seen.len()
    }
}

pub fn names(specs: &[kagent_core::tool::ToolSpec]) -> Vec<String> {
    specs.iter().map(|s| s.name.clone()).collect()
}

#[tokio::test]
async fn off_hides_and_refuses() {
    let w = world(false, PermissionMode::Full, vec![]).await;
    assert!(!names(&w.agent.advertised_specs()).contains(&"home".to_string()), "off: not offered to any model");
    let (card, status, text) = w.call(ToolCall { id: "c1".into(), name: "home".into(), input: json!({"action": "list"}) }, "turn", Answer::Click(true)).await;
    assert_eq!((card.is_none(), status), (true, ToolCallStatus::Denied), "{text}");
    assert!(text.contains("is disabled"), "{text}");
    let (_, status, _) = w.call(act("c2", &["light.kitchen"], "turn_on"), "live", Answer::Spoken).await;
    assert_eq!(status, ToolCallStatus::Denied, "from voice too");
    assert_eq!(w.requests(), 0, "Home Assistant heard nothing");

    // On, read at every check: offered and run; off again: gone at once.
    w.r.settings.write().unwrap().patch(json!({"home": {"enabled": true}})).unwrap();
    assert!(names(&w.agent.advertised_specs()).contains(&"home".to_string()));
    let (_, status, text) = w.call(ToolCall { id: "c3".into(), name: "home".into(), input: json!({"action": "list"}) }, "turn", Answer::Click(true)).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    w.r.settings.write().unwrap().patch(json!({"home": {"enabled": false}})).unwrap();
    assert!(!names(&w.agent.advertised_specs()).contains(&"home".to_string()));
    let before = w.requests();
    let (_, status, _) = w.call(ToolCall { id: "c4".into(), name: "home".into(), input: json!({"action": "list"}) }, "turn", Answer::Click(true)).await;
    assert_eq!((status, w.requests()), (ToolCallStatus::Denied, before));
}

#[tokio::test]
async fn reads_need_no_card_and_an_action_names_the_device_on_its_card() {
    let w = world(true, PermissionMode::Ask, vec![]).await;
    let (card, status, _) = w.call(ToolCall { id: "c1".into(), name: "home".into(), input: json!({"action": "state", "entity_ids": ["light.kitchen"]}) }, "turn", Answer::Click(false)).await;
    assert_eq!((card.is_none(), status), (true, ToolCallStatus::Ok), "a read asks nothing");
    let mut call = act("c2", &["light.kitchen"], "turn_on");
    call.input["brightness_pct"] = json!(40);
    let (card, status, text) = w.call(call, "turn", Answer::Click(true)).await;
    let card = card.expect("an action asks in ask mode");
    assert_eq!(card.summary, r#"Home Assistant: turn on the light light.kitchen named "Kitchen lamp", brightness 40 %"#);
    assert!(card.can_remember && !card.privileged, "an ordinary action may be remembered");
    assert_eq!(card.rule_key, "home turn_on light.kitchen;");
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    assert_eq!(w.posts(), [r#"light/turn_on {"brightness_pct":40,"entity_id":"light.kitchen"}"#]);
    let (card, status, _) = w.call(act("c3", &["light.kitchen"], "turn_off"), "turn", Answer::Click(false)).await;
    assert!(card.is_some() && status == ToolCallStatus::Denied);
    assert_eq!(w.posts().len(), 1, "a denied card sends nothing");
}
