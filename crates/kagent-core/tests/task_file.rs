//! agent-loop.md section E in the loop, with the scripted model: a long turn makes the task file, a compaction gives it back as a
//! note, a step that is done stays listed, a secret never reaches the file, the file goes with the session or with the work.

mod common;
use common::*;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::task_file::LONG_TURN_CALLS;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message, ToolCall, TurnStatus, Via};
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::{json, Value};

/// A read-only tool that answers a fixed text, whatever it is called with.
struct Says(ToolContract, &'static str);

#[async_trait]
impl Tool for Says {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok(self.1))
    }
}

fn calls(first: usize, n: usize) -> ModelResponse {
    ModelResponse { tool_calls: (first..first + n).map(|i| ToolCall { id: format!("c{i}"), name: "read_it".into(), input: json!({"path": format!("/var/log/f{i}")}) }).collect(), ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// A rig with the `read_it` tool, which answers `result`.
async fn rig_reading(script: Vec<ModelResponse>, result: &'static str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = kagent_core::session::SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    let model = ScriptedModel::new(script);
    let (agent, events) = agent_on(&store, &model, result);
    let broker = agent.broker().clone();
    Rig { agent, model, store, broker, events, session: meta.id, _dir: dir }
}

fn agent_on(store: &kagent_core::session::SessionStore, model: &ScriptedModel, result: &'static str) -> (Arc<Agent>, tokio::sync::broadcast::Receiver<AgentEvent>) {
    let (etx, erx) = tokio::sync::broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Says(ToolContract::read_only("read_it", "reads a thing", json!({"type": "object", "properties": {"path": {"type": "string"}}})), result)));
    let todo = kagent_core::todo::TodoAccess::default();
    tools.register(Arc::new(kagent_core::todo::TodoWrite::new(todo.clone())));
    let cfg: AgentConfig = config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(60)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    todo.attach(&agent);
    (agent, erx)
}

async fn run(r: &Rig, text: &str) -> TurnStatus {
    r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await.status
}

fn file_of(r: &Rig) -> Option<String> {
    std::fs::read_to_string(r.store.task_path(&r.session)).ok()
}

#[tokio::test]
async fn a_turn_of_twelve_calls_makes_the_file_and_eleven_do_not() {
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 3), say("done")], "3 lines").await;
    assert_eq!(run(&r, "check the logs").await, TurnStatus::Completed);
    // 11 calls: the check before the last request saw 11, so no file (and the turn ended Completed with no list).
    assert!(file_of(&r).is_none(), "11 calls make no file");
    assert_eq!(LONG_TURN_CALLS, 12);

    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("not yet"), say("ok")], "3 lines").await;
    // A todo item stays open, so the work is not over when the turn ends.
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "summarise it".into(), status: None, priority: None }]).await.unwrap();
    assert_eq!(run(&r, "check all the logs").await, TurnStatus::Completed);
    let text = file_of(&r).expect("12 calls make the file");
    // What is open first, the steps last (context.md section 4.5).
    assert!(text.starts_with("# Where it is\nGoal: check all the logs\n## In progress\n- (nothing open)\n## Left\n- summarise it\n"), "{text}");
    assert!(text.contains("## Done\n1. read_it /var/log/f0: ok - 3 lines\n") && text.contains("12. read_it /var/log/f11: ok"), "{text}");
}

#[tokio::test]
async fn after_a_compaction_the_next_request_holds_the_file_and_a_step_done_is_listed() {
    // Turn 1: 12 calls, then an answer; a todo item keeps the file. The compaction by hand asks the model for a summary.
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("first part done"), say("welcome"), say("The owner asked for a check of the logs; twelve files were read."), say("going on")], "3 lines").await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "summarise it".into(), status: None, priority: None }]).await.unwrap();
    assert_eq!(run(&r, "check all the logs").await, TurnStatus::Completed);
    assert_eq!(run(&r, "thanks").await, TurnStatus::Completed);
    r.agent.compact(&r.session).await.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(run(&r, "go on").await, TurnStatus::Completed);

    let requests = r.model.requests.lock().unwrap().clone();
    let last = requests.last().unwrap();
    let note = last.iter().find(|m| m.via == Via::Note && m.content.contains("Where the work stands")).expect("the file comes back as a note");
    assert!(note.content.starts_with("[note from the daemon, not from the owner; it is not an approval]\n- Where the work stands, from your task file"), "{}", note.content);
    assert!(note.content.contains("Do not redo a step listed as done.") && note.content.contains("12. read_it /var/log/f11: ok - 3 lines"), "{}", note.content);
    assert!(note.content.contains("## Left\n- summarise it"), "{}", note.content);
    // Not once per request: at the start of the continued turn "thanks", stored before the owner's words (agent-loop.md I.2), so the
    // compaction, which keeps from that owner turn on, summarised it; the first request after the compaction gets one again (E.3).
    // Every request carries at most one copy (context.md section 4.5).
    let stored = r.agent.messages(&r.session).await.unwrap();
    assert_eq!(stored.iter().filter(|m| m.via == Via::Note && m.content.contains("Where the work stands")).count(), 2);
    for (i, req) in requests.iter().enumerate() {
        assert!(req.iter().filter(|m| m.via == Via::Note && m.content.contains("Where the work stands")).count() <= 1, "request {i} carries one copy at most");
    }
    assert!(requests[4].iter().any(|m| m.via == Via::Note && m.content.contains("Where the work stands")), "the continued turn got it at its first request");
    assert!(!requests[1].iter().any(|m| m.content.contains("Where the work stands")), "and the requests of the first turn did not");
}

#[tokio::test]
async fn a_secret_in_a_result_is_not_in_the_file() {
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("ok"), say("ok")], "api key sk-abcdef1234567890abcdef and the token: 0123456789abcdef0123456789").await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "more".into(), status: None, priority: None }]).await.unwrap();
    run(&r, "look at the keys").await;
    let text = file_of(&r).unwrap();
    assert!(!text.contains("sk-abcdef") && !text.contains("0123456789abcdef0123456789"), "{text}");
    assert!(text.contains("[removed]"), "{text}");
}

#[tokio::test]
async fn a_note_of_todo_write_is_kept_and_a_secret_in_it_is_removed() {
    let r = rig_reading(
        vec![
            ModelResponse { tool_calls: vec![ToolCall { id: "w".into(), name: "todo_write".into(), input: json!({"items": [{"content": "step one", "status": "in_progress"}], "note": "chose port 8080 because 80 is taken; key sk-abcdef1234567890abcdef"}) }], ..Default::default() },
            say("ok"),
        ],
        "x",
    )
    .await;
    run(&r, "start the thing").await;
    let text = file_of(&r).expect("a note makes the file");
    assert!(text.contains("## Decisions and notes\n- chose port 8080 because 80 is taken; key [removed]\n"), "{text}");
    assert!(text.contains("## In progress\n- step one\n"), "{text}");
}

#[tokio::test]
async fn the_file_goes_with_the_work_and_with_the_session() {
    // The work is over: the turn completes with a list that is all done.
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("ok")], "3 lines").await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "only step".into(), status: Some(kagent_core::todo::TodoStatus::Completed), priority: None }]).await.unwrap();
    run(&r, "check").await;
    assert!(file_of(&r).is_none(), "an all-done list ends the work and the file");
    assert!(r.agent.store().meta(&r.session).await.unwrap().task.is_none());

    // An open item keeps it, and deleting the session removes it.
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("ok")], "3 lines").await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "left to do".into(), status: None, priority: None }]).await.unwrap();
    run(&r, "check").await;
    assert!(file_of(&r).is_some());
    r.agent.delete_session(&r.session).await.unwrap();
    assert!(file_of(&r).is_none(), "the file is removed with the conversation");
}

#[tokio::test]
async fn a_restart_gives_the_file_at_the_first_request_of_the_next_turn() {
    let r = rig_reading(vec![calls(0, 4), calls(4, 4), calls(8, 4), say("stopping here")], "3 lines").await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "finish the report".into(), status: None, priority: None }]).await.unwrap();
    run(&r, "write the report").await;
    assert!(file_of(&r).is_some());
    // A new agent over the same folder: what a restart of the daemon is.
    let model = ScriptedModel::new(vec![say("continuing")]);
    let (agent, _events) = agent_on(&r.store, &model, "x");
    agent.send(&r.session, "continue".into(), Via::Text).await.unwrap();
    agent.wait_idle(&r.session).await;
    let first = model.requests.lock().unwrap()[0].clone();
    let note: &Message = first.iter().find(|m| m.via == Via::Note && m.content.contains("Where the work stands")).expect("the file is given at the first request");
    assert!(note.content.contains("Goal: write the report") && note.content.contains("## Left\n- finish the report"), "{}", note.content);
    assert!(note.content.contains("Latest request: continue"), "{}", note.content);
}
