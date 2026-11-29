//! The tools of a `ToolSource` (the MCP servers, mcp-client.md section 4): they run through the agent's own path - a tool that
//! the source says is off is refused at execution, a call of a program of another maker asks from voice and from an outside agent
//! even when it is read-only, and a subagent without the server's group does not get it.

mod common;
use common::ScriptedModel;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, PrivilegeMethod, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolSource};

struct Remote {
    contract: ToolContract,
    read_only: bool,
    ran: Arc<Mutex<u32>>,
}

#[async_trait]
impl Tool for Remote {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let mut a = CallAssessment::from_contract(&self.contract, format!("MCP x: {input}"), self.contract.name.clone());
        if self.read_only {
            a = a.as_read_only();
        } else {
            a.ask_first = true;
        }
        a.remote_asks = true;
        a
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        *self.ran.lock().unwrap() += 1;
        Ok(ToolOutput::ok("ran"))
    }
}

struct Source {
    on: Arc<AtomicBool>,
    tools: Vec<Arc<Remote>>,
    stopped: Arc<AtomicBool>,
}

#[async_trait]
impl ToolSource for Source {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.contract.name == name).map(|t| t.clone() as Arc<dyn Tool>)
    }
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tools.iter().map(|t| t.clone() as Arc<dyn Tool>).collect()
    }
    fn enabled(&self, _name: &str) -> bool {
        self.on.load(Ordering::SeqCst)
    }
    async fn stop_all(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

struct Rig {
    agent: Arc<Agent>,
    events: broadcast::Receiver<AgentEvent>,
    on: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    ran: Arc<Mutex<u32>>,
    _dir: tempfile::TempDir,
}

fn remote(name: &str, read_only: bool, ran: &Arc<Mutex<u32>>) -> Arc<Remote> {
    let mut contract = ToolContract::read_only(name, "a remote tool", json!({"type": "object", "properties": {}})).mutating(SideEffect::Network, Risk::Medium);
    contract.max_output_bytes = 1000;
    Arc::new(Remote { contract, read_only, ran: ran.clone() })
}

fn rig(mode: PermissionMode) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (etx, erx) = broadcast::channel(256);
    let (on, stopped, ran) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(0)));
    let mut registry = ToolRegistry::new();
    registry.with_source(Arc::new(Source { on: on.clone(), tools: vec![remote("mcp__x__ro", true, &ran), remote("mcp__x__rw", false, &ran)], stopped: stopped.clone() }));
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(ScriptedModel::new(vec![])),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: SessionStore::new(dir.path().join("sessions")).unwrap(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, events: erx, on, stopped, ran, _dir: dir }
}

fn call(name: &str) -> ToolCall {
    ToolCall { id: "c1".into(), name: name.into(), input: json!({}) }
}

/// Which way the call came in.
#[derive(Clone, Copy)]
enum Via {
    Chat,
    Voice,
    Agent,
}

/// Run `name`; a card that comes up is allowed once. Whether there was a card, and the status.
async fn run(r: &Rig, name: &str, via: Via) -> (ToolCallStatus, bool) {
    let mut events = r.events.resubscribe();
    let broker = r.agent.broker().clone();
    let answerer = tokio::spawn(async move {
        loop {
            match tokio::time::timeout(Duration::from_millis(600), events.recv()).await {
                Ok(Ok(AgentEvent::ApprovalRequested(request))) => {
                    broker.resolve(&request.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click);
                    return true;
                }
                Ok(Ok(_)) => {}
                _ => return false,
            }
        }
    });
    let cancel = CancellationToken::new();
    let (_, status) = match via {
        Via::Chat => r.agent.execute_call("s1", "t1", &call(name), &cancel, PrivilegeMethod::None).await,
        Via::Voice => r.agent.execute_call("s1", "live", &call(name), &cancel, PrivilegeMethod::None).await,
        Via::Agent => r.agent.execute_agent_call("mcp", &call(name), &cancel, PrivilegeMethod::None).await,
    };
    (status, answerer.await.unwrap())
}

#[tokio::test]
async fn a_tool_of_a_source_is_listed_and_runs_through_the_engine() {
    let r = rig(PermissionMode::Ask);
    let names: Vec<String> = r.agent.advertised_specs().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["mcp__x__ro", "mcp__x__rw"]);
    // The owner's read-only tool: no card in the chat. A mutating one asks.
    assert_eq!(run(&r, "mcp__x__ro", Via::Chat).await, (ToolCallStatus::Ok, false));
    assert_eq!(run(&r, "mcp__x__rw", Via::Chat).await, (ToolCallStatus::Ok, true));
    assert_eq!(*r.ran.lock().unwrap(), 2);
}

#[tokio::test]
async fn a_read_only_tool_of_another_maker_still_asks_from_voice_and_from_an_outside_agent() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let r = rig(mode);
        assert_eq!(run(&r, "mcp__x__ro", Via::Voice).await, (ToolCallStatus::Ok, true), "{mode:?}: voice");
        assert_eq!(run(&r, "mcp__x__ro", Via::Agent).await, (ToolCallStatus::Ok, true), "{mode:?}: outside agent");
        assert_eq!(run(&r, "mcp__x__rw", Via::Voice).await, (ToolCallStatus::Ok, true), "{mode:?}: mutating from voice");
    }
}

#[tokio::test]
async fn a_tool_the_source_says_is_off_is_hidden_and_refused_at_execution() {
    let r = rig(PermissionMode::Full);
    r.on.store(false, Ordering::SeqCst);
    assert!(r.agent.advertised_specs().is_empty(), "not offered");
    let (status, card) = run(&r, "mcp__x__ro", Via::Chat).await;
    assert_eq!((status, card, *r.ran.lock().unwrap()), (ToolCallStatus::Denied, false, 0), "a model that remembers the name cannot call it");
    let (status, _) = run(&r, "mcp__x__ro", Via::Agent).await;
    assert_eq!(status, ToolCallStatus::Denied);
}

#[tokio::test]
async fn the_kill_switch_reaches_the_source() {
    let r = rig(PermissionMode::Ask);
    r.agent.stop_all().await;
    assert!(r.stopped.load(Ordering::SeqCst));
}
