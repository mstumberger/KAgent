//! side-question.md section 7 with the scripted model: the conversation is the same before and after a side question, a turn that runs
//! goes on as without it, the request is the conversation's own up to its last message, and what is refused reaches no model.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::side::{SideError, SideStatus};
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::agent::AgentConfig;
use kagent_core::model::ModelResponse;
use kagent_core::permission::{ApprovalDecision, ApprovalVia};
use kagent_core::protocol::{AgentEvent, Message, Role, TurnStatus, Usage, Via};
use kagent_core::session::SessionOrigin;

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

fn calls(id: &str, name: &str) -> ModelResponse {
    ModelResponse { tool_calls: vec![call(id, name)], ..Default::default() }
}

fn cfg() -> AgentConfig {
    AgentConfig { context_tokens: 131_072, system_prompt: "STATIC\n".into(), session_prompt: "SESSION\n".into(), ..config() }
}

async fn rig_of(script: Vec<ModelResponse>) -> Rig {
    rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg()).await
}

async fn turn(r: &Rig, text: &str) {
    r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
}

/// The last event of the side question: its state, text and error.
async fn answer(r: &mut Rig) -> (SideStatus, String, Option<String>) {
    let ev = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::SideAnswer { state, .. } if *state != SideStatus::Writing)).await;
    let AgentEvent::SideAnswer { state, text, error, .. } = ev else { unreachable!() };
    (state, text, error)
}

fn refused(r: Result<kagent_core::agent::side::SideStarted, SideError>) -> String {
    match r {
        Err(SideError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// Every file of the store, by name.
fn files(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(files(&e.path()));
        } else {
            out.push((e.path().display().to_string(), std::fs::read(e.path()).unwrap()));
        }
    }
    out.sort();
    out
}

#[tokio::test]
async fn the_conversation_is_the_same_before_and_after_and_the_next_turn_goes_on_from_its_own_request() {
    let mut r = rig_of(vec![say("first answer"), say("beside"), say("second answer")]).await;
    turn(&r, "first").await;
    let before = (files(r._dir.path()), r.agent.messages(&r.session).await.unwrap(), serde_json::to_value(r.agent.context_usage(&r.session).await.unwrap()).unwrap());
    let started = r.agent.ask_side(&r.session, "which file was that?", None).await.unwrap();
    assert_eq!((started.model.as_str(), started.waits), ("fake::test", false));
    assert_eq!(answer(&mut r).await, (SideStatus::Done, "beside".into(), None));
    let after = (files(r._dir.path()), r.agent.messages(&r.session).await.unwrap(), serde_json::to_value(r.agent.context_usage(&r.session).await.unwrap()).unwrap());
    assert!(before == after, "files, messages or the context view changed");
    turn(&r, "second").await;

    let sent = r.model.sent.lock().unwrap().clone();
    assert_eq!(&sent[1][..sent[0].len()], &sent[0][..], "the side request starts with the whole last request");
    let last = sent[1].last().unwrap();
    assert!(last.role == Role::User && last.content.starts_with("[side question]") && last.content.ends_with("which file was that?"), "{last:?}");
    assert!(!sent[2].iter().any(|m| m.content.contains("side question") || m.content == "beside"), "the next turn knows nothing of it");
    let systems = r.model.systems.lock().unwrap().clone();
    assert_eq!(systems[0], systems[1], "the same system text");
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(declared[0], declared[1], "the same tools");
    let layouts = r.model.layouts.lock().unwrap().clone();
    assert_eq!(layouts[1].previous_end, Some(sent[0].len() - 1));
    assert_eq!(layouts[2].previous_end, Some(sent[0].len() - 1), "the turn's next request still knows where its own last one ended");
}

#[tokio::test]
async fn a_turn_that_waits_in_a_call_goes_on_as_without_it() {
    let mut r = rig_of(vec![calls("c1", "probe_c"), say("beside"), say("done")]).await;
    r.agent.send(&r.session, "do it".into(), Via::Text).await.unwrap();
    let AgentEvent::ApprovalRequested(card) = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::ApprovalRequested(_))).await else { unreachable!() };
    r.agent.ask_side(&r.session, "what runs now?", None).await.unwrap();
    // No event of a turn is sent for it, and no second card.
    let mut seen = Vec::new();
    loop {
        let e = wait_event(&mut r.events, 10, |_| true).await;
        if matches!(&e, AgentEvent::SideAnswer { state: SideStatus::Done, .. }) {
            break;
        }
        seen.push(e);
    }
    assert!(seen.iter().all(|e| matches!(e, AgentEvent::SideAnswer { .. } | AgentEvent::SessionUpdated { .. })), "{seen:?}");
    assert!(r.broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click));
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);

    let sent = r.model.sent.lock().unwrap().clone();
    let result = |n: usize| sent[n].iter().find(|m| m.role == Role::Tool).unwrap().content.clone();
    assert_eq!(result(1), "still running", "the side request says the call runs");
    assert_eq!(result(2), "probe_c done", "the turn has the real result");
    let stored: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().map(|m| m.content).collect();
    assert!(!stored.iter().any(|c| c.contains("still running") || c.contains("side question") || c == "beside"), "{stored:?}");
}

#[tokio::test]
async fn a_call_in_the_answer_is_never_run() {
    let mut r = rig_of(vec![say("hi"), calls("c1", "probe_a")]).await;
    turn(&r, "hello").await;
    r.agent.ask_side(&r.session, "look it up", None).await.unwrap();
    let (state, text, _) = answer(&mut r).await;
    assert_eq!((state, text.as_str()), (SideStatus::Done, "The model wanted to use probe_a to answer. Ask it in the conversation."));
    assert_eq!(r.model.requests.lock().unwrap().len(), 2, "no second request");
    assert_eq!(r.agent.messages(&r.session).await.unwrap().len(), 2);
}

#[tokio::test]
async fn one_at_a_time_a_stop_and_a_failure_end_it_and_the_next_one_may_come() {
    let held = Held::new(vec![Ok(say("hi")), Ok(say("late")), Err("provider down".into()), Ok(say("again"))]);
    let mut r = rig_held(held.clone()).await;
    turn(&r, "hello").await;
    *held.hold.lock().unwrap() = Some(1);
    let first = r.agent.ask_side(&r.session, "one", None).await.unwrap();
    held.reached.notified().await;
    assert!(refused(r.agent.ask_side(&r.session, "two", None).await).contains("runs already"));
    assert!(!r.agent.side_stop(&r.session, "side_other"), "only its own id stops it");
    assert!(r.agent.side_stop(&r.session, &first.side_id));
    assert_eq!(answer(&mut r).await.0, SideStatus::Stopped);
    assert!(!r.agent.side_stop(&r.session, &first.side_id), "it is over");
    *held.hold.lock().unwrap() = None;
    let _ = held.inner.queue.lock().unwrap().remove(0); // the answer nobody took
    r.agent.ask_side(&r.session, "three", None).await.unwrap();
    let (state, _, error) = answer(&mut r).await;
    assert_eq!((state, error.as_deref()), (SideStatus::Failed, Some("provider down")));
    r.agent.ask_side(&r.session, "four", None).await.unwrap();
    assert_eq!(answer(&mut r).await.1, "again");
}

#[tokio::test]
async fn the_stop_of_the_turn_leaves_it_and_a_deleted_conversation_or_stop_all_ends_it() {
    for all in [false, true] {
        let held = Held::new(vec![Ok(say("hi")), Ok(say("late"))]);
        let mut r = rig_held(held.clone()).await;
        turn(&r, "hello").await;
        *held.hold.lock().unwrap() = Some(1);
        r.agent.ask_side(&r.session, "one", None).await.unwrap();
        held.reached.notified().await;
        r.agent.cancel(&r.session).await;
        assert!(refused(r.agent.ask_side(&r.session, "two", None).await).contains("runs already"), "the turn's Stop is not its stop");
        if all {
            r.agent.stop_all().await;
        } else {
            r.agent.delete_session(&r.session).await.unwrap();
        }
        assert_eq!(answer(&mut r).await.0, SideStatus::Stopped);
    }
}

#[tokio::test]
async fn an_empty_a_foreign_and_a_full_conversation_are_refused_and_no_model_is_asked() {
    let r = rig_of(vec![]).await;
    assert!(refused(r.agent.ask_side(&r.session, "x", None).await).contains("empty"));
    let mut child = r.store.create("child").await.unwrap();
    child.origin = SessionOrigin::Subagent;
    r.store.save_meta(&child).await.unwrap();
    r.store.append(&child.id, &[Message::user("a job")]).await.unwrap();
    assert!(refused(r.agent.ask_side(&child.id, "x", None).await).contains("subagent"));
    let full = r.store.create("full").await.unwrap();
    r.store.append(&full.id, &[Message::user("x".repeat(131_072 * 3))]).await.unwrap();
    assert!(refused(r.agent.ask_side(&full.id, "x", None).await).contains("/compact"));
    assert!(matches!(r.agent.ask_side("no-such-session", "x", None).await, Err(SideError::Other(_))));
    assert!(r.model.requests.lock().unwrap().is_empty());
}

/// 1 USD per million tokens; the ask line and the cap are set by each test.
struct Guard {
    ask: i64,
    cap: i64,
    answered: Mutex<Vec<String>>,
}

impl Spend for Guard {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: Some(self.ask), per_conversation_per_day: Some(self.cap), per_day: None }
    }
    fn price(&self, _: &str) -> Priced {
        Priced::Input(1_000_000)
    }
    fn spent(&self, _: &str) -> Spent {
        Spent::default()
    }
    fn answered(&self, conversation: &str, _: &str, _: &Usage) -> Charge {
        self.answered.lock().unwrap().push(conversation.into());
        Charge { micro: Some(7), currency: "USD".into(), estimated: true }
    }
}

#[tokio::test]
async fn the_cap_stops_it_the_ask_line_needs_a_yes_and_the_cost_is_the_conversations() {
    let mut r = rig_of(vec![say("hi"), say("beside")]).await;
    turn(&r, "hello").await;
    r.agent.set_spend(Arc::new(Guard { ask: 1, cap: 2, answered: Mutex::default() }));
    assert!(refused(r.agent.ask_side(&r.session, "x", Some(i64::MAX)).await).contains("raise the cap"), "a yes carries nothing past a cap");
    let guard = Arc::new(Guard { ask: 1, cap: i64::MAX, answered: Mutex::default() });
    r.agent.set_spend(guard.clone());
    let Err(SideError::Cost { estimate_micro, .. }) = r.agent.ask_side(&r.session, "x", None).await else { panic!("not asked") };
    assert!(matches!(r.agent.ask_side(&r.session, "x", Some(estimate_micro / 2)).await, Err(SideError::Cost { .. })));
    assert_eq!(r.model.requests.lock().unwrap().len(), 1, "nothing was sent so far");
    r.agent.ask_side(&r.session, "x", Some(estimate_micro)).await.unwrap();
    let ev = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::SideAnswer { state: SideStatus::Done, .. })).await;
    let AgentEvent::SideAnswer { cost, .. } = ev else { unreachable!() };
    assert_eq!(cost.unwrap().micro, Some(7));
    assert_eq!(*guard.answered.lock().unwrap(), vec![r.session.clone()]);
}

#[tokio::test]
async fn the_answer_does_not_hold_the_mark_and_the_request_carries_the_project() {
    let mut r = rig_of(vec![say("hi")]).await;
    turn(&r, "hello").await;
    let mark = r.agent.note_mark(&r.session);
    r.model.queue.lock().unwrap().push(Ok(say(&format!("the mark is {mark} here"))));
    let dir = tempfile::tempdir().unwrap();
    r.agent.set_project(&r.session, Some(dir.path().display().to_string())).await.unwrap();
    r.agent.ask_side(&r.session, "what is the mark?", None).await.unwrap();
    // The scripted model streams its system text, which names the mark.
    let mut texts = Vec::new();
    loop {
        let AgentEvent::SideAnswer { state, text, .. } = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::SideAnswer { .. })).await else { unreachable!() };
        texts.push(text);
        if state != SideStatus::Writing {
            break;
        }
    }
    assert!(texts.iter().all(|t| !t.contains(&mark)), "{texts:?}");
    let projects = r.model.projects.lock().unwrap().clone();
    assert!(projects[0].is_none() && projects[1].is_some(), "{projects:?}");
}
