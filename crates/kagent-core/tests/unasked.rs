//! agent-loop.md section H, the replay of an INVENTED conversation that has the three shapes of the first voice session
//! (nothing here is from a real conversation): a tool call started by a bare "Ok.", a status summary given as the answer to a
//! vague question (also right after a failure), and success announced before the effect was checked. The scripted model
//! answers in order; the test asserts what the loop DID, not the model's words.

mod common;
use common::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps, SendOutcome};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, Role, ToolCall, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

/// A tool that always fails, as the typing tool did when no window matched.
struct Failing(ToolContract);

#[async_trait]
impl Tool for Failing {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: serde_json::Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::error("no window named 'notes' is open"))
    }
}

struct Replay {
    agent: Arc<Agent>,
    model: ScriptedModel,
    store: SessionStore,
    session: String,
    spans: Arc<Mutex<Spans>>,
    _dir: tempfile::TempDir,
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}
fn calls(list: &[(&str, &str)]) -> ModelResponse {
    ModelResponse { tool_calls: list.iter().map(|(id, name)| ToolCall { id: (*id).into(), name: (*name).into(), input: json!({}) }).collect(), ..Default::default() }
}

async fn replay(script: Vec<ModelResponse>) -> Replay {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, _erx) = broadcast::channel(256);
    let spans = Arc::new(Mutex::new(Spans::default()));
    let mut tools = ToolRegistry::new();
    for name in ["health", "doctor", "disk_usage", "fan_speed"] {
        tools.register(Arc::new(ProbeTool::ro(name, &spans)));
    }
    tools.register(Arc::new(Failing(ToolContract::read_only("typer", "types text", json!({"type": "object", "properties": {}})))));
    let model = ScriptedModel::new(script);
    let cfg = config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Replay { agent, model, store, session, spans, _dir: dir }
}

impl Replay {
    /// The owner speaks; the turn is awaited.
    async fn owner(&self, text: &str) {
        match self.agent.send(&self.session, text.into(), Via::Voice).await.unwrap() {
            SendOutcome::Started { handle, .. } => {
                handle.wait().await;
            }
            SendOutcome::Queued => panic!("a turn was running"),
        }
    }
    fn ran(&self, tool: &str) -> usize {
        self.spans.lock().unwrap().entries.iter().filter(|e| e.0 == tool).count()
    }
    async fn results(&self) -> Vec<Message> {
        self.store.load_messages(&self.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).collect()
    }
}

/// Shape 1: information, then "Ok." and a tool call.
#[tokio::test]
async fn a_bare_ok_after_information_starts_no_tool_but_an_ok_to_a_proposal_does() {
    let r = replay(vec![
        say("The fan runs at 2100 rpm."),
        calls(&[("c1", "health")]),
        say("Fine. Tell me when you want something."),
        say("The disk is 80 percent full. Shall I list the biggest folders?"),
        calls(&[("c2", "disk_usage")]),
        say("Here they are."),
    ])
    .await;
    r.owner("How loud is the fan?").await;
    r.owner("Ok.").await;
    assert_eq!(r.ran("health"), 0, "nothing ran after a bare acknowledgement");
    let results = r.results().await;
    assert!(results[0].is_error && results[0].content.starts_with("not executed: the owner only acknowledged"), "{}", results[0].content);
    // The model sees the refusal as the last message of its next request, so its reply is about it.
    let seen = r.model.requests.lock().unwrap().clone();
    assert_eq!(seen[2].last().unwrap().content, results[0].content);

    r.owner("What about the disk?").await;
    r.owner("Ok.").await;
    assert_eq!(r.ran("disk_usage"), 1, "an Ok to a question of the assistant is the answer: the proposed call runs");
}

#[tokio::test]
async fn an_ok_with_words_after_it_is_a_request_and_a_first_ok_of_a_session_is_not() {
    let r = replay(vec![say("The fan runs at 2100 rpm."), calls(&[("c1", "fan_speed")]), say("2100 rpm."), calls(&[("c2", "health")]), say("Nothing to do.")]).await;
    r.owner("How loud is the fan?").await;
    r.owner("Ok, check it again.").await;
    assert_eq!(r.ran("fan_speed"), 1);
    // A fresh session: the very first words are "Ok."
    let fresh = replay(vec![calls(&[("c1", "health")]), say("What do you need?")]).await;
    fresh.owner("Ok.").await;
    assert_eq!(fresh.ran("health"), 0);
}

/// Shape 2: a vague question after a failure is about the failure; after a summary it is not answered with the same summary.
#[tokio::test]
async fn a_vague_question_after_a_failure_gets_the_failure_explained_not_the_health_summary() {
    let r = replay(vec![
        calls(&[("c1", "typer")]),
        say("I typed it."),
        calls(&[("c2", "health")]),
        say("The typing failed: no window named notes was open."),
        calls(&[("c3", "health")]),
        say("Score 85."),
        calls(&[("c4", "health")]),
        say("Nothing changed since the summary."),
    ])
    .await;
    r.owner("Write hello into the notes window.").await;
    r.owner("So, what happened?").await;
    assert_eq!(r.ran("health"), 0, "the status summary is refused right after the failure");
    let results = r.results().await;
    assert!(results[1].is_error && results[1].content.contains("'typer' failed: no window named 'notes' is open"), "{}", results[1].content);
    // A question that is not vague gets its summary.
    r.owner("How is the machine doing overall?").await;
    assert_eq!(r.ran("health"), 1);
    // Asked vaguely again right after the summary, it is not repeated.
    r.owner("And what happened now?").await;
    assert_eq!(r.ran("health"), 1, "the same summary is not given twice");
    assert!(r.results().await.last().unwrap().content.contains("given a moment ago"));
}

/// Shape 3: "success before the effect" is words, which no rule can judge. What the loop does guarantee, and this checks: the
/// model's next request ends with the failed result, marked as an error, before it can say anything.
#[tokio::test]
async fn a_failed_call_reaches_the_model_as_an_error_before_it_speaks() {
    let r = replay(vec![calls(&[("c1", "typer")]), say("It did not work: no window named notes.")]).await;
    r.owner("Type hello into the notes window.").await;
    let seen = r.model.requests.lock().unwrap().clone();
    let last = seen[1].last().unwrap();
    assert!(last.role == Role::Tool && last.is_error && last.content.contains("no window named 'notes' is open"), "{last:?}");
    assert_eq!(seen[1][seen[1].len() - 2].tool_calls[0].name, "typer");
}
