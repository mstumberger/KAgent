//! resources.md section 1: a model whose known window cannot take the smallest request is not asked (so no server loads it); the turn
//! goes on with the next model and says why. A window only a default rule says never blocks, and a full window the server reports is
//! not a failure of the provider.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::routes::{Routes, RouteStep, Walk, WalkAsk};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnResult};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, TurnStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;

const FULL: &str = "provider error 400 Bad Request: {\"error\":{\"message\":\"request (6108 tokens) exceeds the available context size (4096 tokens), try increasing it\",\"type\":\"exceed_context_size_error\"}}";

#[derive(Clone, Default)]
struct Model {
    known: Option<usize>,
    /// The small model answers this error.
    error: Option<&'static str>,
    asked: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl ModelClient for Model {
    async fn complete(&self, request: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.asked.lock().unwrap().push(request.model_ref.clone());
        if let (Some(e), "p::small") = (self.error, request.model_ref.as_str()) {
            anyhow::bail!(e);
        }
        let _ = deltas.send(ModelDelta::Text("answer".into()));
        Ok(ModelResponse { text: "answer".into(), ..Default::default() })
    }

    async fn known_window(&self, model_ref: &str) -> Option<usize> {
        self.known.filter(|_| model_ref == "p::small")
    }
}

#[derive(Default)]
struct Book(Mutex<Vec<String>>);

impl Routes for Book {
    fn walk(&self, ask: &WalkAsk<'_>) -> Walk {
        let step = |m: &str| RouteStep { model_ref: m.into(), context_tokens: 4_096, max_output_tokens: None };
        let mut steps = vec![step(ask.model_ref)];
        if !ask.fallback_ref.is_empty() {
            steps.push(step(ask.fallback_ref));
        }
        Walk { steps, ..Default::default() }
    }
    fn failed(&self, _: &str, _: &str, model_ref: &str, _: &str, _: Option<&str>) {
        self.0.lock().unwrap().push(model_ref.to_string());
    }
    fn answered(&self, _: &str, _: &str, _: &str) {}
}

async fn turn(model: Model, fallback: &str, text: String) -> (TurnResult, Vec<AgentEvent>, Arc<Book>) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (events, mut rx) = broadcast::channel(256);
    let cfg = AgentConfig { model_ref: "p::small".into(), fallback_model_ref: fallback.into(), context_tokens: 4_096, ..common::config() };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let book = Arc::new(Book::default());
    agent.set_routes(book.clone());
    let SendOutcome::Started { handle, .. } = agent.send(&session, text, Default::default()).await.unwrap() else { panic!("starts") };
    let result = handle.wait().await;
    let mut seen = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        seen.push(ev);
    }
    (result, seen, book)
}

fn warnings(events: &[AgentEvent]) -> Vec<String> {
    events.iter().filter_map(|e| match e { AgentEvent::Notice { level, text, .. } if level == "warn" => Some(text.clone()), _ => None }).collect()
}

const LONG: fn() -> String = || "word ".repeat(5_000);

#[tokio::test]
async fn a_request_that_cannot_fit_a_known_window_is_not_sent_and_the_next_model_answers() {
    let model = Model { known: Some(4_096), ..Default::default() };
    let (result, events, book) = turn(model.clone(), "p::big", LONG()).await;
    assert_eq!((result.status, result.text.as_str()), (TurnStatus::Completed, "answer"), "{:?}", result.error);
    assert_eq!(*model.asked.lock().unwrap(), ["p::big"], "the small model got nothing");
    let said = warnings(&events);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("small has a context of 4,096 tokens and this conversation needs at least 6,"), "{}", said[0]);
    assert!(said[0].contains("Answering with big."), "{}", said[0]);
    assert!(book.0.lock().unwrap().is_empty(), "the model is not left out");
}

#[tokio::test]
async fn without_a_next_model_the_turn_ends_with_the_sentence() {
    let model = Model { known: Some(4_096), ..Default::default() };
    let (result, _, _) = turn(model.clone(), "", LONG()).await;
    assert_eq!(result.status, TurnStatus::Failed);
    let error = result.error.unwrap();
    assert!(error.starts_with("small has a context of 4,096 tokens") && !error.contains("Answering"), "{error}");
    assert!(model.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_window_that_is_not_known_never_blocks() {
    let model = Model::default();
    let (result, _, _) = turn(model.clone(), "p::big", LONG()).await;
    assert_eq!(result.status, TurnStatus::Completed);
    assert_eq!(*model.asked.lock().unwrap(), ["p::small"]);
}

#[tokio::test]
async fn a_full_window_the_server_reports_moves_on_without_marking_the_provider() {
    let model = Model { error: Some(FULL), ..Default::default() };
    let (result, events, book) = turn(model.clone(), "p::big", "hello".into()).await;
    assert_eq!(result.text, "answer", "{:?}", result.error);
    assert_eq!(*model.asked.lock().unwrap(), ["p::small", "p::big"]);
    assert!(warnings(&events)[0].contains("needs at least 6,100. Answering with big."), "{:?}", warnings(&events));
    assert!(book.0.lock().unwrap().is_empty());
    // Without a next model the turn ends with the same sentence.
    let (result, _, book) = turn(model, "", "hello".into()).await;
    assert!(result.error.unwrap().starts_with("small has a context of 4,096 tokens"));
    assert!(book.0.lock().unwrap().is_empty());
}
