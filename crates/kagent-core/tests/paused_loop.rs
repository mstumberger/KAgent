//! agent-loop.md H.2a in the loop, with the scripted model: work the owner stopped stays stopped until asked. The script has the SHAPE
//! of the session of #297 (invented, nothing copied): a turn stopped in the middle of work with a task file and open todo items, then
//! a one-word greeting.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::AgentConfig;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, Message, Role, ToolCall, TurnStatus, Via};
use kagent_core::session::last_turn::{LastStatus, LastTurn};
use serde_json::json;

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

async fn finished(r: &mut Rig) -> TurnStatus {
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    status
}

/// A rig whose first turn makes 12 quick calls (so the task file is made, E.2) and is stopped by the owner during the 13th, slow one;
/// `then` answers the requests after it.
async fn stopped_mid_work(then: Vec<ModelResponse>) -> Rig {
    let mut script: Vec<ModelResponse> = (0..12).map(|i| probe(i, "probe_b")).collect();
    script.push(probe(12, "probe_a"));
    script.extend(then);
    let mut cfg: AgentConfig = config();
    cfg.max_iterations = 40;
    let mut r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    r.agent.set_todo(&r.session, vec![serde_json::from_value(json!({"content": "check the fix"})).unwrap(), serde_json::from_value(json!({"content": "run the tests"})).unwrap()]).await.unwrap();
    let _ = r.agent.send(&r.session, "build it".into(), Default::default()).await.unwrap();
    wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ToolCallStarted { name, .. } if name == "probe_a")).await;
    assert!(r.agent.cancel(&r.session).await, "the owner's Stop");
    assert_eq!(finished(&mut r).await, TurnStatus::Cancelled);
    assert!(r.store.meta(&r.session).await.unwrap().task.is_some(), "the stopped work left its task file");
    r
}

async fn last_turn(r: &Rig) -> LastTurn {
    r.store.meta(&r.session).await.unwrap().last_turn.expect("a turn ended")
}

#[tokio::test]
async fn a_greeting_after_the_owner_stopped_the_work_is_answered_in_words_in_one_request() {
    let mut r = stopped_mid_work(vec![say("Hi. The earlier work is stopped; say so if you want me to go on with it."), say("never")]).await;
    let before = r.model.requests.lock().unwrap().len();
    let _ = r.agent.send(&r.session, "sup".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);

    let requests = r.model.requests.lock().unwrap().clone();
    assert_eq!(requests.len() - before, 1, "one model request");
    assert!(r.model.declared.lock().unwrap().last().unwrap().is_empty(), "no tools offered");
    let notes = notes_of(requests.last().unwrap());
    let paused = notes.iter().position(|n| n.contains(PAUSED)).unwrap_or_else(|| panic!("the paused wording: {notes:?}"));
    let task = notes.iter().position(|n| n.contains("Where the work stands, from your task file")).expect("the task note");
    assert!(task < paused, "the pause stands after the task note: {notes:?}");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let last = stored.last().unwrap();
    assert_eq!((last.role, last.tool_calls.is_empty()), (Role::Assistant, true));
    assert!(last.content.starts_with("Hi."));
    let end = last_turn(&r).await;
    assert_eq!((end.status, end.paused), (LastStatus::Completed, true), "small talk keeps the pause");
}

#[tokio::test]
async fn continue_with_the_task_after_a_stop_gets_tools_and_no_pause() {
    let mut r = stopped_mid_work(vec![say("Going on with the task.")]).await;
    let before = r.model.requests.lock().unwrap().len();
    let _ = r.agent.send(&r.session, "continue with the task".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    assert_eq!(requests.len() - before, 1);
    assert!(!r.model.declared.lock().unwrap().last().unwrap().is_empty(), "tools are offered");
    assert!(notes_of(requests.last().unwrap()).iter().all(|n| !n.contains(PAUSED)), "no pause");
    assert!(!last_turn(&r).await.paused, "the pause ended");
}

#[tokio::test]
async fn a_call_in_a_words_only_turn_is_refused_and_a_task_message_ends_the_pause() {
    // The model calls a tool although none is offered: not run; it then answers. The next message gives a task: tools, the note, no pause after.
    let mut r = stopped_mid_work(vec![probe(50, "probe_c"), say("Hello."), say("Done with the other thing.")]).await;
    let _ = r.agent.send(&r.session, "hey there".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let refused = stored.iter().rev().find(|m| m.role == Role::Tool).unwrap();
    assert_eq!(refused.tool_name.as_deref(), Some("probe_c"));
    assert!(refused.content.starts_with("not executed: the owner stopped the earlier work"), "{}", refused.content);
    assert!(last_turn(&r).await.paused);

    let before = r.model.requests.lock().unwrap().len();
    let _ = r.agent.send(&r.session, "rename the file to notes.txt".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    assert_eq!(requests.len() - before, 1);
    assert!(!r.model.declared.lock().unwrap().last().unwrap().is_empty(), "a task: tools are offered");
    assert!(notes_of(requests.last().unwrap()).iter().any(|n| n.contains(PAUSED)), "with the note: the model decides if it asks for the stopped work");
    assert!(!last_turn(&r).await.paused, "a message that is not small talk ends the pause");
}

#[tokio::test]
async fn a_failed_turn_pauses_nothing() {
    let mut r = rig_with(ScriptedModel::scripted(vec![Err("the provider is down".into()), Ok(say("Hi."))]), Arc::new(Mutex::new(Spans::default())), config()).await;
    let _ = r.agent.send(&r.session, "build it".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Failed);
    let _ = r.agent.send(&r.session, "sup".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    assert!(!r.model.declared.lock().unwrap().last().unwrap().is_empty(), "tools as always");
    assert!(notes_of(r.model.requests.lock().unwrap().last().unwrap()).iter().all(|n| !n.contains(PAUSED)));
}

#[tokio::test]
async fn the_pause_is_read_back_after_a_restart() {
    // A words-only turn was running when the daemon stopped: the restart marks it failed, and the pause it carried stays.
    let mut r = rig_with(ScriptedModel::new(vec![say("Hello.")]), Arc::new(Mutex::new(Spans::default())), config()).await;
    let mut meta = r.store.meta(&r.session).await.unwrap();
    meta.last_turn = Some(serde_json::from_value(json!({"turnId": "t0", "status": "running", "model": "", "at": "2026-12-17T10:00:00Z", "paused": true})).unwrap());
    r.store.save_meta(&meta).await.unwrap();
    assert_eq!(r.agent.mark_interrupted_turns().await, 1);
    let _ = r.agent.send(&r.session, "zivjo".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    assert!(r.model.declared.lock().unwrap().last().unwrap().is_empty(), "words only");
    assert!(notes_of(r.model.requests.lock().unwrap().last().unwrap()).iter().any(|n| n.contains(PAUSED)));
}
