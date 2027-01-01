//! context.md section 7: the estimate of the next request is made for the conversation's own model (its window, its history rule),
//! not for the global chat model.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::children::ModelInfo;
use super::{Agent, AgentConfig, AgentDeps};
use crate::model::{HistoryRules, ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use crate::protocol::{Message, ToolCall};
use crate::session::SessionStore;
use crate::tool::ToolRegistry;

/// Only `own::model` binds replayed reasoning to the history.
struct Rules;

#[async_trait]
impl ModelClient for Rules {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        anyhow::bail!("no model in this test")
    }
    fn history_rules(&self, model_ref: &str) -> HistoryRules {
        HistoryRules { append_only: model_ref == "own::model" }
    }
}

#[tokio::test]
async fn the_estimate_takes_the_conversations_model_for_the_window_and_the_history_rule() {
    let dir = tempfile::tempdir().unwrap();
    let (events, _) = broadcast::channel(8);
    let cfg = AgentConfig { model_ref: "chat::model".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: crate::tool::PrivilegeMethod::None, context_tokens: 1_000_000, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(Rules),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(dir.path()).unwrap(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_usable_models(Arc::new(|_: &str| Ok(ModelInfo { context_tokens: 32_000, max_output_tokens: None, reasoning_levels: Vec::new() })));
    let id = agent.store().create("t").await.unwrap().id;
    let mut stored = vec![Message::user("start")];
    for i in 0..30 {
        let call = ToolCall { id: format!("c{i}"), name: "shell".into(), input: json!({}) };
        stored.push(Message::assistant("", vec![call.clone()]));
        stored.push(Message::tool_result(&call, "r".repeat(3_000), false));
    }
    agent.store().append(&id, &stored).await.unwrap();
    agent.set_model_choice(&id, Some("own::model".into()), None).await.unwrap();
    let (view, detail) = agent.context_with_detail(&id).await.unwrap();
    assert_eq!((view.model.as_str(), view.window), ("own::model", 32_000));
    assert_eq!(detail.not_sent.shortened.count, 0, "its own rule: an append-only history is not shortened");
    // A summary is cut to the chosen model's window.
    let state = agent.state(&id).await.unwrap();
    {
        let mut meta = state.meta.lock().await;
        (meta.summary, meta.summary_upto) = (Some("s".repeat(10_000)), Some(0));
    }
    let view = agent.context_usage(&id).await.unwrap();
    let summary = view.parts.iter().find(|p| p.id == "summary").unwrap();
    assert!(summary.chars < 5_000, "cut at 4,000 characters for a small window: {}", summary.chars);
}
