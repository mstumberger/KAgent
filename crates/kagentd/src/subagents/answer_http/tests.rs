use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::Message;
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;

/// Any request fails the test: neither route may reach a model.
struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        panic!("a model request");
    }
}

#[tokio::test]
async fn the_routes_give_the_fact_read_the_answer_again_and_refuse_what_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let id = store.create("job").await.unwrap().id;
    store.append(&id, &[Message::user("look"), Message::assistant("```json\n{\"verdict\": \"pass\"}\n```", Vec::new())]).await.unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(16);
    let cfg = AgentConfig { model_ref: String::new(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps { services: None, hooks: None, audit: None, model: Arc::new(NoModel), tools: Arc::new(ToolRegistry::new()), permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])), broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)), store, events, config: Arc::new(move |_| cfg.clone()), on_rules_changed: None });
    agent.set_answers_dir(dir.path().join("answers"));
    std::fs::create_dir_all(dir.path().join("agents")).unwrap();
    std::fs::write(dir.path().join("agents/judge.md"), "---\ndescription: d\noutput: |\n  {\"format\": \"json\", \"fields\": [{\"name\": \"verdict\", \"pointer\": \"/verdict\", \"type\": \"string\"}]}\n---\n").unwrap();
    std::fs::write(dir.path().join("agents/plain.md"), "---\ndescription: d\n---\n").unwrap();
    let hub = ProfileHub::new(dir.path().join("agents"));

    assert_eq!(stored(&agent, &id).await.unwrap(), None, "no fact: null, not an error");
    assert_eq!(stored(&agent, "nope").await.unwrap_err().0, StatusCode::NOT_FOUND);

    let fact = read_again(&agent, &hub, &id, "judge").await.unwrap();
    assert!(fact.valid, "{fact:?}");
    assert_eq!(fact.fields["verdict"], serde_json::json!("pass"));
    assert_eq!(stored(&agent, &id).await.unwrap(), None, "read again is not stored");
    assert!(!dir.path().join("answers").exists());

    assert_eq!(read_again(&agent, &hub, "nope", "judge").await.unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(read_again(&agent, &hub, &id, "nobody").await.unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(read_again(&agent, &hub, &id, "plain").await.unwrap_err().0, StatusCode::BAD_REQUEST);
}
