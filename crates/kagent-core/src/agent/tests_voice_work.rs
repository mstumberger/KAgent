//! factory.md section 4.1: a call from voice of an orchestration tool is refused when it runs, with a result that names `hand_off`;
//! the live model's own call and a brain turn from voice alike. Chat and Telegram keep every tool.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::{Agent, AgentConfig, AgentDeps, SendOutcome};
use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::voice_work::{BRAIN_REFUSAL, LIVE_REFUSAL, ORCHESTRATION_TOOLS};
use crate::permission::{Origin, PermissionBroker, PermissionEngine, PermissionMode};
use crate::protocol::{Role, ToolCall, ToolCallStatus, Via};
use crate::session::SessionStore;
use crate::tool::{PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

/// A stand-in with the name of an orchestration tool: it only counts that it ran.
struct Stand {
    contract: ToolContract,
    ran: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Stand {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("started"))
    }
}

/// A model that calls `tool` once, then says "ok".
struct Calls(Mutex<Vec<Option<String>>>);

#[async_trait]
impl ModelClient for Calls {
    async fn complete(&self, _request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        let next = self.0.lock().unwrap().pop().flatten();
        Ok(match next {
            Some(tool) => ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: tool, input: json!({}) }], ..Default::default() },
            None => ModelResponse { text: "ok".into(), ..Default::default() },
        })
    }
}

struct Rig {
    agent: Arc<Agent>,
    session: String,
    ran: Arc<AtomicUsize>,
    model: Arc<Calls>,
    _dir: tempfile::TempDir,
}

/// Every orchestration tool as a stand-in, in mode `full` so nothing asks.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (events, _) = broadcast::channel(256);
    let ran = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    for name in ORCHESTRATION_TOOLS {
        registry.register(Arc::new(Stand { contract: ToolContract::read_only(name, "a stand-in", json!({"type": "object"})), ran: ran.clone() }));
    }
    let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let model = Arc::new(Calls(Mutex::new(Vec::new())));
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, session, ran, model, _dir: dir }
}

fn call(name: &str) -> ToolCall {
    ToolCall { id: format!("call-{name}"), name: name.into(), input: json!({}) }
}

#[tokio::test]
async fn a_live_call_of_each_orchestration_tool_is_refused_at_execution_naming_hand_off() {
    let r = rig().await;
    for name in ORCHESTRATION_TOOLS {
        // The live model's call (turn id `live`), as `live/tool_call.rs` runs it.
        let (msg, status) = r.agent.execute_call(&r.session, "live", &call(name), &CancellationToken::new(), PrivilegeMethod::None).await;
        assert_eq!(status, ToolCallStatus::Denied, "{name}");
        assert_eq!(msg.content, LIVE_REFUSAL, "{name}");
        assert!(msg.content.contains("hand_off"));
        // A call of a turn sent from voice (a brain turn of `think`, `routed` or pipeline voice).
        let msgs = r.agent.execute_calls_from(&r.session, "turn", &[call(name)], &CancellationToken::new(), PrivilegeMethod::None, Origin::Voice).await;
        assert_eq!(msgs[0].content, BRAIN_REFUSAL, "{name}");
    }
    assert_eq!(r.ran.load(Ordering::SeqCst), 0, "no stand-in ran");
    // The same calls from chat, Telegram and an outside agent's origin run.
    for origin in [Origin::Chat, Origin::Telegram] {
        for name in ORCHESTRATION_TOOLS {
            let msgs = r.agent.execute_calls_from(&r.session, "turn", &[call(name)], &CancellationToken::new(), PrivilegeMethod::None, origin).await;
            assert_eq!(msgs[0].content, "started", "{name} from {origin:?}");
        }
    }
    assert_eq!(r.ran.load(Ordering::SeqCst), 2 * ORCHESTRATION_TOOLS.len());
}

/// A whole turn: the model calls `agent_run` in a turn sent from voice (refused), from text and from Telegram (it runs).
#[tokio::test]
async fn a_spoken_turn_cannot_start_a_worker_and_a_typed_or_telegram_turn_can() {
    let r = rig().await;
    for (via, runs) in [(Via::Voice, false), (Via::Text, true), (Via::Telegram, true)] {
        let before = r.ran.load(Ordering::SeqCst);
        *r.model.0.lock().unwrap() = vec![None, Some("agent_run".into())];
        match r.agent.send(&r.session, "start a worker for the overlay".into(), via).await.unwrap() {
            SendOutcome::Started { handle, .. } => {
                handle.wait().await;
            }
            SendOutcome::Queued => panic!("idle"),
        }
        assert_eq!(r.ran.load(Ordering::SeqCst) - before, usize::from(runs), "{via:?}");
        let last_tool = r.agent.messages(&r.session).await.unwrap().into_iter().rev().find(|m| m.role == Role::Tool).unwrap();
        assert_eq!(last_tool.content == BRAIN_REFUSAL, !runs, "{via:?}: {}", last_tool.content);
    }
}
