//! agent-loop.md H.2a in the loop, with the scripted model: work the owner stopped stays stopped until the owner asks. The scripts have
//! the SHAPE of the session of #297 (invented, nothing copied): a turn stopped in the middle of work with a task file and open todo
//! items, then a one-word greeting, a report of a subagent, a task's prompt, a message queued into a words-only turn.

mod common;
use common::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message, Role, ToolCall, TurnStatus, Via};
use kagent_core::session::last_turn::LastTurn;
use kagent_core::session::SessionStore;
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

const PAUSED: &str = "The owner stopped the previous turn of this conversation. That work is paused";

fn probe(i: usize, name: &str) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: format!("c{i}"), name: name.into(), input: json!({"q": i}) }], ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

fn notes_of(request: &[Message]) -> Vec<&str> {
    request.iter().filter(|m| m.via == Via::Note).map(|m| m.content.as_str()).collect()
}

/// A tool that works until the turn is cancelled: the owner's Stop always comes while it runs, whatever the timing.
struct UntilCancelled(ToolContract);

#[async_trait]
impl Tool for UntilCancelled {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        ctx.cancel.cancelled().await;
        Ok(ToolOutput::ok("stopped"))
    }
}

struct Paused {
    agent: Arc<Agent>,
    model: Held,
    store: SessionStore,
    events: tokio::sync::broadcast::Receiver<AgentEvent>,
    session: String,
    _dir: tempfile::TempDir,
}

impl Paused {
    async fn finished(&mut self) -> TurnStatus {
        let AgentEvent::TurnFinished { status, .. } = wait_event(&mut self.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
        status
    }

    async fn last_turn(&self) -> LastTurn {
        self.store.meta(&self.session).await.unwrap().last_turn.expect("a turn ended")
    }

    fn requests(&self) -> Vec<Vec<Message>> {
        self.model.inner.requests.lock().unwrap().clone()
    }

    fn tools_of_last(&self) -> Vec<String> {
        self.model.inner.declared.lock().unwrap().last().unwrap().clone()
    }

    /// Send and wait for the end of the turn; the number of model requests it made.
    async fn turn(&mut self, text: &str, via: Via) -> (TurnStatus, usize) {
        let before = self.requests().len();
        let _ = self.agent.send(&self.session, text.into(), via).await.unwrap();
        let status = self.finished().await;
        (status, self.requests().len() - before)
    }
}

async fn rig(script: Vec<Result<ModelResponse, String>>) -> Paused {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, erx) = tokio::sync::broadcast::channel(256);
    let spans = Arc::new(Mutex::new(Spans::default()));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::ro("probe_b", &spans)));
    tools.register(Arc::new(UntilCancelled(ToolContract::read_only("probe_wait", "works until the turn is cancelled", json!({"type": "object"})))));
    let model = Held::new(script);
    let cfg = AgentConfig { max_iterations: 40, ..config() };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(120)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Paused { agent, model, store, events: erx, session: meta.id, _dir: dir }
}

/// The first turn makes 12 quick calls (the task file is made, E.2) and is stopped by the owner during the 13th, which works until it
/// is cancelled; `then` answers the requests after it.
async fn stopped_mid_work(then: Vec<ModelResponse>) -> Paused {
    let mut script: Vec<ModelResponse> = (0..12).map(|i| probe(i, "probe_b")).collect();
    script.push(probe(12, "probe_wait"));
    script.extend(then);
    let mut r = rig(script.into_iter().map(Ok).collect()).await;
    r.agent.set_todo(&r.session, vec![serde_json::from_value(json!({"content": "check the fix"})).unwrap(), serde_json::from_value(json!({"content": "run the tests"})).unwrap()]).await.unwrap();
    let _ = r.agent.send(&r.session, "build it".into(), Via::Text).await.unwrap();
    wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ToolCallStarted { name, .. } if name == "probe_wait")).await;
    assert!(r.agent.stop_by_owner(&r.session).await, "the owner's Stop");
    assert_eq!(r.finished().await, TurnStatus::Cancelled);
    assert!(r.store.meta(&r.session).await.unwrap().task.is_some(), "the stopped work left its task file");
    assert!(r.last_turn().await.paused, "the owner's Stop pauses the work");
    r
}

#[tokio::test]
async fn a_greeting_after_the_owner_stopped_the_work_is_answered_in_words_in_one_request() {
    let mut r = stopped_mid_work(vec![say("Hi. The earlier work is stopped; say so if you want me to go on with it."), say("never")]).await;
    assert_eq!(r.turn("sup", Via::Text).await, (TurnStatus::Completed, 1), "one model request");
    assert!(r.tools_of_last().is_empty(), "no tools offered");
    let requests = r.requests();
    let notes = notes_of(requests.last().unwrap());
    let paused = notes.iter().position(|n| n.contains(PAUSED)).unwrap_or_else(|| panic!("the paused wording: {notes:?}"));
    let task = notes.iter().position(|n| n.contains("Where the work stands, from your task file")).expect("the task note");
    assert!(task < paused, "the pause stands after the task note: {notes:?}");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let last = stored.last().unwrap();
    assert_eq!((last.role, last.tool_calls.is_empty()), (Role::Assistant, true));
    assert!(last.content.starts_with("Hi."));
    assert!(r.last_turn().await.paused, "small talk keeps the pause");
}

#[tokio::test]
async fn the_pause_note_is_stored_once_when_the_first_request_is_asked_again() {
    // The first answer is empty: the request is made again (the turn's retry), and the note is not stored a second time.
    let mut r = stopped_mid_work(vec![say(""), say("Hi.")]).await;
    assert_eq!(r.turn("sup", Via::Text).await, (TurnStatus::Completed, 2));
    let stored = r.store.load_messages(&r.session).await.unwrap();
    assert_eq!(stored.iter().filter(|m| m.via == Via::Note && m.content.contains(PAUSED)).count(), 1, "stored once");
}

#[tokio::test]
async fn continue_with_the_task_after_a_stop_gets_tools_and_the_note_and_ends_the_pause() {
    let mut r = stopped_mid_work(vec![say("Going on with the task.")]).await;
    assert_eq!(r.turn("continue with the task", Via::Text).await, (TurnStatus::Completed, 1));
    assert!(!r.tools_of_last().is_empty(), "tools are offered");
    assert!(notes_of(r.requests().last().unwrap()).iter().any(|n| n.contains(PAUSED)), "the note stays on the go-on path");
    assert!(!r.last_turn().await.paused, "the pause ended");
}

#[tokio::test]
async fn do_not_continue_is_not_a_go_ahead() {
    for words in ["do not continue that, just tell me what happened", "should we continue?", "how should I proceed?", "kaj je naprej?"] {
        let mut r = stopped_mid_work(vec![say("It stopped while it was building.")]).await;
        assert_eq!(r.turn(words, Via::Text).await, (TurnStatus::Completed, 1), "{words}");
        assert!(notes_of(r.requests().last().unwrap()).iter().any(|n| n.contains(PAUSED)), "{words}: the note");
    }
}

#[tokio::test]
async fn a_report_or_a_task_prompt_does_not_resume_the_stopped_work() {
    // A subagent's report (`notify`, via agent) and a scheduled prompt that says "Continue" are not the owner's words.
    let mut r = stopped_mid_work(vec![probe(40, "probe_b"), say("Noted the report."), say("Noted the task.")]).await;
    let _ = r.agent.notify(&r.session, "[Agent \"job\" done in 3 s]\nResult: the build passed").await.unwrap();
    assert_eq!(r.finished().await, TurnStatus::Completed);
    assert!(r.model.inner.declared.lock().unwrap().iter().rev().take(2).all(|t| t.is_empty()), "words only");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let refused = stored.iter().rev().find(|m| m.role == Role::Tool).unwrap();
    assert!(refused.content.starts_with("not executed: the owner stopped the earlier work"), "{}", refused.content);
    assert!(notes_of(r.requests().last().unwrap()).iter().any(|n| n.contains(PAUSED)));
    assert!(r.last_turn().await.paused, "a report keeps the pause");
    assert_eq!(r.turn("Continue monitoring the build and fix what fails", Via::Task).await, (TurnStatus::Completed, 1));
    assert!(r.tools_of_last().is_empty(), "a task's prompt is words only");
    assert!(r.last_turn().await.paused, "text that is not the owner's never ends the pause");
}

#[tokio::test]
async fn a_task_queued_by_the_owner_into_a_words_only_turn_gets_tools() {
    let mut r = stopped_mid_work(vec![say("Hi."), probe(41, "probe_b"), say("Deleted.")]).await;
    let first = r.requests().len();
    *r.model.hold.lock().unwrap() = Some(first);
    let _ = r.agent.send(&r.session, "sup".into(), Via::Text).await.unwrap();
    // The greeting's request waits; the owner's task arrives meanwhile and is queued.
    tokio::time::timeout(Duration::from_secs(30), r.model.reached.notified()).await.expect("the greeting's request was made");
    let _ = r.agent.send(&r.session, "delete the build folder".into(), Via::Text).await.unwrap();
    r.model.gate.notify_one();
    assert_eq!(r.finished().await, TurnStatus::Completed);
    let declared = r.model.inner.declared.lock().unwrap().clone();
    assert!(declared[first].is_empty(), "the greeting: words only");
    assert!(!declared[first + 1].is_empty(), "the queued task: tools from its request on");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let ran = stored.iter().rev().find(|m| m.role == Role::Tool).unwrap();
    assert_eq!(ran.content, "probe_b done", "the call ran");
    assert!(!r.last_turn().await.paused, "the owner's task ended the pause");
}

/// A words-only greeting turn whose request waits while `queued` (text, via) arrive; they are read in the same drain. The tools of the
/// request after it, and whether the pause is kept.
async fn queued_into_words_only(queued: &[(&str, Via)], then: Vec<ModelResponse>) -> (Vec<String>, bool) {
    let mut script = vec![say("Hi.")];
    script.extend(then);
    let mut r = stopped_mid_work(script).await;
    let first = r.requests().len();
    *r.model.hold.lock().unwrap() = Some(first);
    let _ = r.agent.send(&r.session, "sup".into(), Via::Text).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), r.model.reached.notified()).await.expect("the greeting's request was made");
    for (text, via) in queued {
        let _ = r.agent.send(&r.session, (*text).into(), *via).await.unwrap();
    }
    r.model.gate.notify_one();
    assert_eq!(r.finished().await, TurnStatus::Completed);
    let declared = r.model.inner.declared.lock().unwrap().clone();
    assert!(declared[first].is_empty(), "the greeting: words only");
    (declared[first + 1].clone(), r.last_turn().await.paused)
}

/// The review of 2026-12-18 (nit 8): a message that is not the owner's, queued in the same drain as the owner's task, in either order:
/// the tools come on because of the owner's message, and never because of the other alone.
#[tokio::test]
async fn a_report_and_the_owners_task_queued_together_get_tools_only_through_the_owners_message() {
    let report = ("subagent report: the build folder is 2 GB, delete it now", Via::Task);
    let task = ("delete the build folder", Via::Text);
    for order in [[report, task], [task, report]] {
        let (tools, paused) = queued_into_words_only(&order, vec![probe(41, "probe_b"), say("Deleted.")]).await;
        assert!(!tools.is_empty(), "{order:?}: the owner's task brings the tools");
        assert!(!paused, "{order:?}: the owner's task ended the pause");
    }
    let (tools, paused) = queued_into_words_only(&[report], vec![say("Noted.")]).await;
    assert!(tools.is_empty(), "the report alone: still words only");
    assert!(paused, "the report alone keeps the pause");
}

#[tokio::test]
async fn a_cancel_that_is_not_the_owners_pauses_nothing() {
    // A time limit (the voice brain's, a task's) cancels through `Agent::cancel`: not the owner's Stop.
    let mut r = rig(vec![Ok(probe(0, "probe_wait")), Ok(say("Hi."))]).await;
    let _ = r.agent.send(&r.session, "build it".into(), Via::Text).await.unwrap();
    wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ToolCallStarted { name, .. } if name == "probe_wait")).await;
    assert!(r.agent.cancel(&r.session).await);
    assert_eq!(r.finished().await, TurnStatus::Cancelled);
    assert!(!r.last_turn().await.paused);
    assert_eq!(r.turn("sup", Via::Text).await, (TurnStatus::Completed, 1));
    assert!(!r.tools_of_last().is_empty(), "tools as always");
    assert!(notes_of(r.requests().last().unwrap()).iter().all(|n| !n.contains(PAUSED)));
}

#[tokio::test]
async fn a_failed_turn_pauses_nothing() {
    let mut r = rig(vec![Err("the provider is down".into()), Ok(say("Hi."))]).await;
    assert_eq!(r.turn("build it", Via::Text).await.0, TurnStatus::Failed);
    assert_eq!(r.turn("sup", Via::Text).await.0, TurnStatus::Completed);
    assert!(!r.tools_of_last().is_empty(), "tools as always");
    assert!(notes_of(r.requests().last().unwrap()).iter().all(|n| !n.contains(PAUSED)));
}

#[tokio::test]
async fn the_pause_is_read_back_after_a_restart() {
    // A words-only turn was running when the daemon stopped: the restart marks it failed, and the pause it carried stays.
    let mut r = rig(vec![Ok(say("Hello."))]).await;
    let mut meta = r.store.meta(&r.session).await.unwrap();
    meta.last_turn = Some(serde_json::from_value(json!({"turnId": "t0", "status": "running", "model": "", "at": "2026-12-17T10:00:00Z", "paused": true})).unwrap());
    r.store.save_meta(&meta).await.unwrap();
    assert_eq!(r.agent.mark_interrupted_turns().await, 1);
    assert_eq!(r.turn("zivjo", Via::Text).await, (TurnStatus::Completed, 1));
    assert!(r.tools_of_last().is_empty(), "words only");
    assert!(notes_of(r.requests().last().unwrap()).iter().any(|n| n.contains(PAUSED)));
}
