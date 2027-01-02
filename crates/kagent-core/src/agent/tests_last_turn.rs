//! `lastTurn` and `retry` (api.md section 21): the end of a turn is kept in the meta, a restart marks a cut-off turn, a retry
//! goes on from the stored history without a second owner message.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::last_turn::RetryRefused;
use super::{Agent, AgentConfig, AgentDeps, SendOutcome};
use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use crate::protocol::{Role, ToolCall, TurnStatus, Via};
use crate::session::last_turn::{LastStatus, RESTARTED};
use crate::session::SessionStore;
use crate::tool::ToolRegistry;

/// Answers in order: `Ok(text)`, `Err(error)`, `Hold` blocks until cancelled.
enum Step {
    Say(&'static str),
    Fail(String),
    Hold,
    Calls,
}

struct Fake(std::sync::Mutex<Vec<Step>>, std::sync::Mutex<Vec<usize>>);

#[async_trait]
impl ModelClient for Fake {
    async fn complete(&self, request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.1.lock().unwrap().push(request.messages.iter().filter(|m| m.is_user_turn()).count());
        let step = self.0.lock().unwrap().remove(0);
        match step {
            Step::Say(t) => Ok(ModelResponse { text: t.into(), ..Default::default() }),
            Step::Fail(e) => Err(anyhow::anyhow!(e)),
            Step::Hold => {
                cancel.cancelled().await;
                Err(anyhow::anyhow!("cancelled"))
            }
            Step::Calls => Ok(ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: "missing".into(), input: serde_json::json!({}) }], ..Default::default() }),
        }
    }
}

struct Rig {
    agent: Arc<Agent>,
    session: String,
    asked: Arc<Fake>,
    _events: broadcast::Receiver<crate::protocol::AgentEvent>,
    _dir: tempfile::TempDir,
}

async fn rig(steps: Vec<Step>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, erx) = broadcast::channel(256);
    let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 8, options: Default::default(), privilege: crate::tool::PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let model = Arc::new(Fake(std::sync::Mutex::new(steps), Default::default()));
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, session, asked: model, _events: erx, _dir: dir }
}

async fn run(r: &Rig, text: &str) -> crate::agent::TurnResult {
    match r.agent.send(&r.session, text.into(), Via::Text).await.unwrap() {
        SendOutcome::Started { handle, .. } => handle.wait().await,
        SendOutcome::Queued => panic!("idle"),
    }
}

async fn last(r: &Rig) -> crate::session::last_turn::LastTurn {
    r.agent.store().meta(&r.session).await.unwrap().last_turn.expect("a turn ran")
}

#[tokio::test]
async fn each_end_is_kept_in_the_meta_and_a_new_turn_replaces_it() {
    let r = rig(vec![Step::Fail("provider error 503: busy, token sk-abcdefgh12345678".into()), Step::Say("hi")]).await;
    assert!(r.agent.store().meta(&r.session).await.unwrap().last_turn.is_none());
    assert_eq!(run(&r, "q1").await.status, TurnStatus::Failed);
    let l = last(&r).await;
    assert_eq!((l.status, l.class.as_deref(), l.model.as_str()), (LastStatus::Failed, Some("busy"), "fake::test"));
    let e = l.error.unwrap();
    assert!(e.contains("503") && !e.contains("abcdefgh12345678"), "{e}");
    assert_eq!(run(&r, "q2").await.status, TurnStatus::Completed);
    let l = last(&r).await;
    assert_eq!((l.status, l.error), (LastStatus::Completed, None));
    let raw = std::fs::read_to_string(r._dir.path().join(format!("{}.meta.json", r.session))).unwrap();
    assert!(raw.contains("\"lastTurn\"") && raw.contains("\"completed\""), "{raw}");
}

#[tokio::test]
async fn the_error_is_cut_and_a_stop_is_cancelled_without_an_error() {
    let r = rig(vec![Step::Fail("word ".repeat(180)), Step::Hold]).await;
    run(&r, "q1").await;
    assert_eq!(last(&r).await.error.unwrap().len(), 300);
    let handle = match r.agent.send(&r.session, "q2".into(), Via::Text).await.unwrap() {
        SendOutcome::Started { handle, .. } => handle,
        SendOutcome::Queued => panic!("idle"),
    };
    while r.asked.1.lock().unwrap().len() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(last(&r).await.status, LastStatus::Running, "while the model is asked");
    assert!(r.agent.cancel(&r.session).await);
    handle.wait().await;
    let l = last(&r).await;
    assert_eq!((l.status, l.error, l.class), (LastStatus::Cancelled, None, None));
    assert_eq!(r.agent.messages(&r.session).await.unwrap().len(), 2, "the two owner messages and nothing for lastTurn");
}

#[tokio::test]
async fn a_restart_marks_a_turn_that_was_running_as_failed() {
    let r = rig(vec![]).await;
    let mut meta = r.agent.store().meta(&r.session).await.unwrap();
    meta.last_turn = Some(crate::session::last_turn::LastTurn { turn_id: "t1".into(), status: LastStatus::Running, error: None, class: None, model: String::new(), at: chrono::Utc::now(), paused: false, by_owner: false, started_by: None });
    r.agent.store().save_meta(&meta).await.unwrap();
    assert_eq!(r.agent.mark_interrupted_turns().await, 1);
    let l = last(&r).await;
    assert_eq!((l.status, l.error.as_deref()), (LastStatus::Failed, Some(RESTARTED)));
    assert_eq!(r.agent.mark_interrupted_turns().await, 0, "once");
}

#[tokio::test]
async fn retry_goes_on_from_the_history_and_does_not_copy_the_owners_message() {
    let r = rig(vec![Step::Fail("provider error 503".into()), Step::Say("now it works"), Step::Calls, Step::Fail("boom".into()), Step::Say("done")]).await;
    assert!(matches!(r.agent.retry(&r.session).await, Err(RetryRefused::Nothing(_))), "an empty conversation");
    run(&r, "question").await;
    let before = r.agent.messages(&r.session).await.unwrap();
    assert_eq!(before.len(), 1);
    let SendOutcome::Started { handle, .. } = r.agent.retry(&r.session).await.unwrap() else { panic!("started") };
    assert_eq!(handle.wait().await.status, TurnStatus::Completed);
    let after = r.agent.messages(&r.session).await.unwrap();
    assert_eq!(after.iter().filter(|m| m.role == Role::User).count(), 1, "one owner message");
    assert_eq!(after.last().unwrap().content, "now it works");
    assert_eq!(*r.asked.1.lock().unwrap(), [1, 1], "the model saw the one message both times");
    assert!(matches!(r.agent.retry(&r.session).await, Err(RetryRefused::Nothing(_))), "the last message is an answer");
    // A turn of tool calls only that then failed: the history ends with the results, and a retry goes on.
    run(&r, "again").await;
    assert_eq!(last(&r).await.status, LastStatus::Failed);
    assert_eq!(r.agent.messages(&r.session).await.unwrap().last().unwrap().role, Role::Tool);
    let SendOutcome::Started { handle, .. } = r.agent.retry(&r.session).await.unwrap() else { panic!("started") };
    assert_eq!(handle.wait().await.status, TurnStatus::Completed);
    assert_eq!(last(&r).await.status, LastStatus::Completed);
}

/// Who started a turn is kept with its end, and a turn tried again is what it was (alerts.md section 1.1, rule 3).
#[tokio::test]
async fn a_retry_keeps_who_started_the_turn() {
    for (via, by_owner, want) in [(Via::Text, true, (Via::Text, true)), (Via::Voice, true, (Via::Text, true)), (Via::Text, false, (Via::Text, false)), (Via::Agent, false, (Via::Agent, false)), (Via::Agent, true, (Via::Agent, false))] {
        let r = rig(vec![Step::Fail("busy".into()), Step::Say("hi")]).await;
        let opts = crate::agent::TurnOpts { by_owner, ..Default::default() };
        let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "q".into(), via, opts).await.unwrap() else { panic!("idle") };
        handle.wait().await;
        assert_eq!(last(&r).await.by_owner, by_owner, "{via:?}: kept at the end");
        let mut events = r.agent.events.subscribe();
        let Ok(SendOutcome::Started { handle, .. }) = r.agent.retry(&r.session).await else { panic!("started") };
        handle.wait().await;
        let started = std::iter::from_fn(|| events.try_recv().ok()).find_map(|e| match e {
            crate::protocol::AgentEvent::TurnStarted { via, .. } => Some(via),
            _ => None,
        });
        assert_eq!((started.unwrap(), last(&r).await.by_owner), want, "{via:?} {by_owner}");
    }
}

#[tokio::test]
async fn retry_is_refused_while_a_turn_runs() {
    let r = rig(vec![Step::Hold]).await;
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, "q".into(), Via::Text).await.unwrap() else { panic!("started") };
    assert!(matches!(r.agent.retry(&r.session).await, Err(RetryRefused::Running)));
    assert!(r.agent.cancel(&r.session).await);
    handle.wait().await;
    assert_eq!(r.agent.messages(&r.session).await.unwrap().iter().filter(|m| m.role == Role::User).count(), 1);
}

/// The review of 2026-12-18 (finding 3): the owner's Stop that comes after the turn took its token but before `turn_began` ran
/// still pauses; `turn_began` no longer clears the mark.
#[tokio::test]
async fn a_stop_before_the_turn_began_still_pauses() {
    let r = rig(vec![]).await;
    let state = r.agent.state(&r.session).await.unwrap();
    let input = super::state::TurnInput { text: "q".into(), via: Via::Text, system_suffix: None, images: Vec::new(), resume: false, after_limit: false, by_owner: false, diagram_edit: None, remote: None, words: None };
    let super::state::Taken::Turn(_token) = state.take(&input) else { panic!("idle") };
    assert!(r.agent.stop_by_owner(&r.session).await, "the turn holds its token");
    r.agent.turn_began(&r.session, "t1", &state, false).await;
    r.agent.turn_ended(&r.session, "t1", &state, TurnStatus::Cancelled, None).await;
    assert!(last(&r).await.paused, "the owner's Stop is not lost to the turn's start");
}

/// The review of 2026-12-18 (finding 3): the kill switch marks only a conversation whose running turn it cancelled, and a Stop of an
/// idle conversation leaves no mark behind, so a later cancel that is not the owner's pauses nothing.
#[tokio::test]
async fn stop_all_pauses_only_the_conversation_it_stopped() {
    let r = rig(vec![Step::Say("hi"), Step::Hold, Step::Hold]).await;
    let idle = r.session.clone();
    assert_eq!(run(&r, "q1").await.status, TurnStatus::Completed);
    let busy = r.agent.store().create("t2").await.unwrap().id;
    let SendOutcome::Started { handle, .. } = r.agent.send(&busy, "q2".into(), Via::Text).await.unwrap() else { panic!("idle") };
    while r.asked.1.lock().unwrap().len() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(r.agent.stop_all().await, 1, "one turn ran");
    assert_eq!(handle.wait().await.status, TurnStatus::Cancelled);
    assert!(r.agent.store().meta(&busy).await.unwrap().last_turn.unwrap().paused, "the stopped conversation is paused");
    let flag = |s: &super::state::SessionState| s.owner_stop.load(std::sync::atomic::Ordering::Relaxed);
    let idle_state = r.agent.state(&idle).await.unwrap();
    assert!(!flag(&idle_state), "the idle conversation carries no mark");
    assert!(!r.agent.stop_by_owner(&idle).await, "nothing runs");
    assert!(!flag(&idle_state), "a Stop that cancelled nothing leaves no mark");
    // A later turn there, cancelled by something that is not the owner: no pause.
    let SendOutcome::Started { handle, .. } = r.agent.send(&idle, "q3".into(), Via::Text).await.unwrap() else { panic!("idle") };
    while r.asked.1.lock().unwrap().len() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(r.agent.cancel(&idle).await);
    assert_eq!(handle.wait().await.status, TurnStatus::Cancelled);
    assert!(!last(&r).await.paused, "the time limit's cancel pauses nothing");
}

/// Marks the last turn as stopped at its request limit, after an answer (the account), so "Continue" is offered.
async fn at_the_limit(r: &Rig) {
    let state = r.agent.state(&r.session).await.unwrap();
    let mut meta = state.meta.lock().await;
    meta.last_turn = Some(crate::session::last_turn::LastTurn {
        turn_id: "t0".into(),
        status: LastStatus::Failed,
        error: Some("stopped after 8 model requests (max iterations)".into()),
        class: None,
        model: "fake::test".into(),
        at: chrono::Utc::now(),
        paused: false,
        by_owner: false, started_by: None,
    });
}

fn go_on_notes(messages: &[crate::protocol::Message]) -> usize {
    messages.iter().filter(|m| m.content.contains("The owner asked to go on after the request limit")).count()
}

/// The review of 2026-12-18 (finding 2): "Continue" that does not start a turn (another turn took the conversation between its check
/// and its start) stores no go-on note; the note belongs to the turn that starts.
#[tokio::test]
async fn a_continue_that_starts_no_turn_stores_no_note() {
    let r = rig(vec![Step::Say("the account"), Step::Hold]).await;
    assert_eq!(run(&r, "q1").await.status, TurnStatus::Completed);
    at_the_limit(&r).await;
    let state = r.agent.state(&r.session).await.unwrap();
    // The retry passes its idle check and waits for the history; meanwhile the owner's message starts a turn.
    let held = state.messages.lock().await;
    let agent = r.agent.clone();
    let session = r.session.clone();
    let retry = tokio::spawn(async move { agent.retry(&session).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, "q2".into(), Via::Text).await.unwrap() else { panic!("idle") };
    drop(held);
    assert!(matches!(retry.await.unwrap(), Err(RetryRefused::Running)), "the retry meets the running turn");
    while r.asked.1.lock().unwrap().len() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(r.agent.cancel(&r.session).await);
    handle.wait().await;
    assert_eq!(go_on_notes(&r.agent.messages(&r.session).await.unwrap()), 0, "no note for a turn that never started");
}

/// The review of 2026-12-18 (finding 2): the note is stored by the turn that goes on, once, at its first request.
#[tokio::test]
async fn continue_stores_the_note_in_the_turn_once() {
    let r = rig(vec![Step::Say("the account"), Step::Fail("provider error 503: busy".into()), Step::Say("went on")]).await;
    assert_eq!(run(&r, "q1").await.status, TurnStatus::Completed);
    at_the_limit(&r).await;
    let SendOutcome::Started { handle, .. } = r.agent.retry(&r.session).await.unwrap() else { panic!("started") };
    assert_eq!(handle.wait().await.status, TurnStatus::Failed, "the provider failed the turn that went on");
    assert_eq!(go_on_notes(&r.agent.messages(&r.session).await.unwrap()), 1, "stored by the turn that started");
}
