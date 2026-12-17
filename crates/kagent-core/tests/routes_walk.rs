//! The loop's side of routes (routes.md section 3): the first step of a walk is the first request's model, a failure moves the turn
//! to the next step once, the route book is told how each request went, and a walk with nothing usable ends the turn.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::routes::{RouteStep, Routes, Walk, WalkAsk};
use kagent_core::agent::{AgentConfig, SendOutcome};
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, TurnStatus};

fn step(model: &str) -> RouteStep {
    RouteStep { model_ref: model.into(), context_tokens: 8_192, max_output_tokens: Some(100) }
}

#[derive(Default)]
struct Book {
    walk: Mutex<Walk>,
    asked: Mutex<Vec<(String, String, bool)>>,
    failed: Mutex<Vec<(String, String, Option<String>)>>,
    answered: Mutex<Vec<String>>,
}

impl Routes for Book {
    fn walk(&self, ask: &WalkAsk<'_>) -> Walk {
        self.asked.lock().unwrap().push((ask.model_ref.into(), ask.fallback_ref.into(), ask.unattended));
        self.walk.lock().unwrap().clone()
    }
    fn failed(&self, _: &str, _: &str, model_ref: &str, class: &str, moved_to: Option<&str>) {
        self.failed.lock().unwrap().push((model_ref.into(), class.into(), moved_to.map(str::to_string)));
    }
    fn answered(&self, _: &str, _: &str, model_ref: &str) {
        self.answered.lock().unwrap().push(model_ref.into());
    }
}

fn ok() -> Result<ModelResponse, String> {
    Ok(ModelResponse { text: "ok".into(), ..Default::default() })
}

async fn turn(script: Vec<Result<ModelResponse, String>>, book: Arc<Book>) -> (kagent_core::agent::TurnResult, Vec<AgentEvent>, ScriptedModel) {
    let cfg = AgentConfig { model_ref: "route::main".into(), fallback_model_ref: "fake::set".into(), ..common::config() };
    let r = common::rig_with(ScriptedModel::scripted(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    r.agent.set_routes(book);
    let mut events = r.events.resubscribe();
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, "hello".into(), Default::default()).await.unwrap() else { panic!("a turn starts") };
    let result = handle.wait().await;
    let mut emitted = Vec::new();
    while let Ok(ev) = events.try_recv() {
        emitted.push(ev);
    }
    (result, emitted, r.model.clone())
}

fn notices(events: &[AgentEvent]) -> Vec<String> {
    events.iter().filter_map(|e| if let AgentEvent::Notice { text, .. } = e { Some(text.clone()) } else { None }).collect()
}

fn refs(model: &ScriptedModel) -> Vec<(String, Option<u64>)> {
    model.model_refs.lock().unwrap().clone()
}

#[tokio::test]
async fn the_first_step_answers_with_its_own_window_and_the_book_is_asked_what_the_config_names() {
    let book = Arc::new(Book::default());
    *book.walk.lock().unwrap() = Walk { steps: vec![step("fake::a"), step("fake::b")], ..Default::default() };
    let (result, events, model) = turn(vec![ok()], book.clone()).await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert_eq!(refs(&model), [("fake::a".to_string(), Some(100))]);
    assert_eq!(book.asked.lock().unwrap().clone(), [("route::main".to_string(), "fake::set".to_string(), false)]);
    assert_eq!(*book.answered.lock().unwrap(), ["fake::a"], "an answer ends a cool-down");
    assert!(book.failed.lock().unwrap().is_empty() && notices(&events).is_empty());
}

#[tokio::test]
async fn a_failure_moves_to_the_next_entry_with_one_notice_and_tells_the_book() {
    let book = Arc::new(Book::default());
    *book.walk.lock().unwrap() = Walk { steps: vec![step("fake::a"), step("fake::b"), step("fake::c")], ..Default::default() };
    let (result, events, model) = turn(vec![Err("429 quota exhausted".into()), ok()], book.clone()).await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert_eq!(refs(&model).iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["fake::a", "fake::b"]);
    assert_eq!(notices(&events), ["fake::a is out of quota - answering with fake::b"]);
    assert_eq!(*book.failed.lock().unwrap(), [("fake::a".to_string(), "quota".to_string(), Some("fake::b".to_string()))]);
    assert_eq!(*book.answered.lock().unwrap(), ["fake::b"]);
    // The model is told that its model changed (agent-loop.md section C).
    let seen = model.requests.lock().unwrap().last().cloned().unwrap();
    assert!(seen.iter().any(|m| m.content.contains("The Brain is now b")), "{:?}", seen.iter().map(|m| m.content.clone()).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_turn_walks_a_route_once_and_a_walk_that_runs_out_ends_with_the_models_own_error() {
    let book = Arc::new(Book::default());
    *book.walk.lock().unwrap() = Walk { steps: vec![step("fake::a"), step("fake::b")], ..Default::default() };
    let (result, _events, model) = turn(vec![Err("503 Service Unavailable".into()), Err("503 Service Unavailable".into()), ok(), ok()], book.clone()).await;
    assert_eq!(result.status, TurnStatus::Failed);
    assert_eq!(refs(&model).iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["fake::a", "fake::b"], "each entry once: no third request");
    assert_eq!(book.failed.lock().unwrap().len(), 2, "the last entry that fails cools down too");
    assert_eq!(book.failed.lock().unwrap()[1].2, None, "and it moved nowhere");
}

#[tokio::test]
async fn a_request_that_is_not_the_providers_fault_does_not_cool_an_entry() {
    let book = Arc::new(Book::default());
    *book.walk.lock().unwrap() = Walk { steps: vec![step("fake::a"), step("fake::b")], ..Default::default() };
    let (result, _, model) = turn(vec![Err("400 bad request: messages must not be empty".into())], book.clone()).await;
    assert_eq!(result.status, TurnStatus::Failed);
    assert_eq!(refs(&model).len(), 1, "the next entry would fail the same way");
    assert!(book.failed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_walk_with_nothing_usable_ends_the_turn_before_any_request_with_its_reasons() {
    let book = Arc::new(Book::default());
    *book.walk.lock().unwrap() = Walk { refuse: Some("main: Gemini is out of Requests per day until 09:00".into()), ..Default::default() };
    let (result, _, model) = turn(vec![ok()], book).await;
    assert_eq!(result.status, TurnStatus::Failed);
    assert!(result.error.as_deref().unwrap_or_default().contains("out of Requests per day until 09:00"), "{:?}", result.error);
    assert!(refs(&model).is_empty(), "no request was made");
}

#[tokio::test]
async fn a_walk_that_says_nothing_leaves_the_config_alone_and_the_skip_is_told_once() {
    let book = Arc::new(Book::default());
    let (result, _, model) = turn(vec![ok()], book.clone()).await;
    assert_eq!(result.status, TurnStatus::Completed);
    assert_eq!(refs(&model)[0].0, "route::main", "the request goes to the config's ref and fails or not on its own");
    *book.walk.lock().unwrap() = Walk { steps: vec![step("fake::b")], notice: Some("Gemini is out of Requests per day until 09:00 - answering with Ollama".into()), ..Default::default() };
    let (_, events, model) = turn(vec![ok()], book).await;
    assert_eq!(notices(&events), ["Gemini is out of Requests per day until 09:00 - answering with Ollama"]);
    assert_eq!(refs(&model)[0].0, "fake::b");
}
