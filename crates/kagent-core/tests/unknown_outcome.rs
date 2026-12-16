//! agent-loop.md B.4 (OH-8): a call that creates something and times out after it did is `unknown_outcome` with the lookup and a key; the
//! repeat is refused until the lookup ran in the same turn; after the lookup the model does not create a duplicate. A scripted model, a
//! scripted tool, no network.

mod common;
use common::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{OutcomeLookup, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

/// The store the scripted tools share: what `make` created.
type Made = Arc<Mutex<Vec<String>>>;

/// `make {title}` creates at once and then hangs past its time limit (its answer is lost); `list` shows what exists.
struct Make(ToolContract, Made);
struct List(ToolContract, Made);

#[async_trait]
impl Tool for Make {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    fn outcome(&self, input: &Value) -> Option<OutcomeLookup> {
        let title = input["title"].as_str().unwrap_or_default();
        Some(OutcomeLookup { what: format!("the item \"{title}\""), lookup: format!("list (look for \"{title}\")"), tools: vec!["list".into()], identity: title.to_string() })
    }
    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.lock().unwrap().push(input["title"].as_str().unwrap_or_default().to_string());
        tokio::time::sleep(Duration::from_secs(30)).await;
        Ok(ToolOutput::ok("made"))
    }
}

#[async_trait]
impl Tool for List {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok(format!("items: {:?}", self.1.lock().unwrap())))
    }
}

fn calls(id: &str, name: &str, input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: id.into(), name: name.into(), input }], ..Default::default() }
}

fn text(t: &str) -> ModelResponse {
    ModelResponse { text: t.into(), ..Default::default() }
}

async fn turn(agent: &Arc<Agent>, session: &str, events: &mut broadcast::Receiver<AgentEvent>, words: &str) -> Vec<(String, ToolCallStatus, String)> {
    agent.send(session, words.into(), Via::Text).await.unwrap();
    let mut out = Vec::new();
    loop {
        match wait_event(events, 60, |e| matches!(e, AgentEvent::ToolCallFinished { .. } | AgentEvent::TurnFinished { .. })).await {
            AgentEvent::ToolCallFinished { call_id, status, output, .. } => out.push((call_id, status, output)),
            AgentEvent::TurnFinished { status, .. } => {
                assert_eq!(status, TurnStatus::Completed);
                return out;
            }
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn an_action_that_may_have_worked_is_looked_up_before_it_is_repeated() {
    let script = vec![
        // Turn 1: make times out after creating; the repeat is refused; the lookup shows it; the model creates nothing more.
        calls("c1", "make", json!({"title": "Fix it"})),
        calls("c2", "make", json!({"title": "Fix it"})),
        calls("c3", "list", json!({})),
        text("The item \"Fix it\" exists already; I did not make it again."),
        // Turn 2: a lookup of the earlier turn does not count; another item is not refused; after this turn's lookup the repeat runs.
        calls("c4", "make", json!({"title": "Fix it"})),
        calls("c5", "list", json!({})),
        text("It is there."),
    ];
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, mut erx) = broadcast::channel(512);
    let made: Made = Default::default();
    let schema = json!({"type": "object", "properties": {"title": {"type": "string"}}});
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Make(ToolContract::read_only("make", "make an item", schema.clone()).mutating(SideEffect::Network, Risk::Low).timeout(100, 100), made.clone())));
    tools.register(Arc::new(List(ToolContract::read_only("list", "list the items", schema), made.clone())));
    let model = ScriptedModel::new(script);
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Trusted, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(10)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });

    let first = turn(&agent, &meta.id, &mut erx, "make the item Fix it").await;
    let status: Vec<(&str, ToolCallStatus)> = first.iter().map(|(id, s, _)| (id.as_str(), *s)).collect();
    assert_eq!(status, [("c1", ToolCallStatus::UnknownOutcome), ("c2", ToolCallStatus::NotDone), ("c3", ToolCallStatus::Ok)]);
    let unknown = &first[0].2;
    assert!(unknown.starts_with("outcome unknown: the item \"Fix it\" (the call timed out) may or may not have happened. Do not repeat it yet. Next: look it up with list (look for \"Fix it\"). Idempotency key: ik_"), "{unknown}");
    let key = unknown.rsplit("Idempotency key: ").next().unwrap().trim_end_matches('.');
    assert!(first[1].2.contains(&format!("this repeats make with idempotency key {key}, whose outcome is unknown")), "{}", first[1].2);
    assert_eq!(made.lock().unwrap().len(), 1, "the refused repeat did not run, and after the lookup no duplicate was made");

    let second = turn(&agent, &meta.id, &mut erx, "is it there?").await;
    let status: Vec<(&str, ToolCallStatus)> = second.iter().map(|(id, s, _)| (id.as_str(), *s)).collect();
    assert_eq!(status, [("c4", ToolCallStatus::NotDone), ("c5", ToolCallStatus::Ok)], "a lookup of an earlier turn does not count");
    assert_eq!(made.lock().unwrap().len(), 1);
    // The model was told the refusal as a failure it must act on.
    let asked = model.requests.lock().unwrap().clone();
    assert!(asked.iter().any(|r| r.iter().any(|m| m.is_error && m.content.contains("Do not repeat it yet"))), "the unknown outcome reached the model as an error");
}

#[tokio::test]
async fn a_new_key_is_not_refused_and_the_repeat_runs_after_the_lookup_of_this_turn() {
    let script = vec![
        calls("c1", "make", json!({"title": "One"})),
        calls("c2", "make", json!({"title": "Two"})),
        calls("c3", "list", json!({})),
        calls("c4", "make", json!({"title": "One"})),
        text("done"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, mut erx) = broadcast::channel(512);
    let made: Made = Default::default();
    let schema = json!({"type": "object", "properties": {"title": {"type": "string"}}});
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Make(ToolContract::read_only("make", "make an item", schema.clone()).mutating(SideEffect::Network, Risk::Low).timeout(100, 100), made.clone())));
    tools.register(Arc::new(List(ToolContract::read_only("list", "list the items", schema), made.clone())));
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(ScriptedModel::new(script)),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Trusted, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(10)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let got = turn(&agent, &meta.id, &mut erx, "make one and two").await;
    let status: Vec<(&str, ToolCallStatus)> = got.iter().map(|(id, s, _)| (id.as_str(), *s)).collect();
    // Two may have worked; after the lookup the model chose to make One again (it may really not exist): it runs.
    assert_eq!(status, [("c1", ToolCallStatus::UnknownOutcome), ("c2", ToolCallStatus::UnknownOutcome), ("c3", ToolCallStatus::Ok), ("c4", ToolCallStatus::UnknownOutcome)]);
    assert_eq!(made.lock().unwrap().as_slice(), ["One", "Two", "One"]);
}
