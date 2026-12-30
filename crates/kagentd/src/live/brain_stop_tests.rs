//! The owner's spoken stop (agent-loop.md H.2a): "stop" said to live or pipeline voice is the owner's Stop, so the stopped work is
//! paused, as after the Stop button. The brain's own time limit is not the owner's and pauses nothing.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

/// A model that thinks until it is cancelled; `asked` wakes when the turn's request came.
struct Holds {
    asked: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl ModelClient for Holds {
    async fn complete(&self, _request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.asked.notify_one();
        cancel.cancelled().await;
        Err(anyhow::anyhow!("cancelled"))
    }
}

async fn stopped_by(spoken: bool) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("voice").await.unwrap().id;
    let (events, _rx) = broadcast::channel(64);
    let asked = Arc::new(tokio::sync::Notify::new());
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(Holds { asked: asked.clone() }),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
        store,
        events,
        config: Arc::new(|_| AgentConfig {
            model_ref: "p::m".into(),
            system_prompt: Default::default(),
            session_prompt: Default::default(),
            max_iterations: 6,
            options: Default::default(),
            privilege: Default::default(),
            context_tokens: 0,
            fallback_model_ref: String::new(),
            fallback_context_tokens: 0,
            fallback_max_output: None,
        }),
        on_rules_changed: None,
    });
    let SendOutcome::Started { handle, .. } = agent.send(&session, "fix the build".into(), Via::Voice).await.unwrap() else { panic!("idle") };
    // The turn runs (its request is out), so the stop meets a turn that has begun.
    tokio::time::timeout(Duration::from_secs(10), asked.notified()).await.expect("the turn asked the model");
    if spoken {
        assert!(super::spoken_stop(&agent, &session).await, "a turn ran");
    } else {
        assert!(agent.cancel(&session).await, "a turn ran");
    }
    assert_eq!(handle.wait().await.status, TurnStatus::Cancelled);
    agent.store().meta(&session).await.unwrap().last_turn.expect("the turn ended").paused
}

#[tokio::test]
async fn a_spoken_stop_pauses_the_work_like_the_stop_button() {
    assert!(stopped_by(true).await, "the owner's spoken stop pauses the stopped work");
    assert!(!stopped_by(false).await, "a cancel that is not the owner's (the brain's time limit) pauses nothing");
}
