//! The live message of a run is pinned while the run goes and unpinned at its end (bots.md section 12), the bot's own pin only.

use std::sync::atomic::Ordering;

use kagent_core::workflow::{RunState, TaskState};

use super::*;
use crate::bots::runs_api::RunView;
use crate::bots::runs_tg::fixtures::{run, task};
use crate::bots::telegram_api::Update;

fn updated(r: &Rig, id: &str) {
    let view = r.agent.flows.runs.lock().unwrap().iter().find(|v| v.id == id).cloned().unwrap();
    r.events.send(AgentEvent::RunUpdated { run_id: id.into(), project: view.project.clone(), state: view.state.word().into(), done: view.done(), total: view.tasks.len() }).unwrap();
}

fn add(r: &Rig, run: RunView) {
    r.agent.flows.runs.lock().unwrap().insert(0, run);
}

fn working() -> RunView {
    run("run_1", RunState::Working, vec![task("M.1", "Service core", TaskState::Implementing, 1)])
}

async fn live(r: &Rig) -> i64 {
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> ")).await, "{:?}", r.api.sent());
    r.api.sent().iter().rev().find(|s| s.edit.is_none() && s.text.starts_with("> ")).map(|s| s.id).unwrap()
}

fn pins(r: &Rig) -> Vec<(i64, i64, bool)> {
    r.api.pins.lock().unwrap().clone()
}

#[tokio::test]
async fn the_live_message_is_pinned_when_sent_and_unpinned_by_its_id_when_the_run_ends() {
    let r = rig().await.paired(json!({})).await;
    add(&r, working());
    updated(&r, "run_1");
    let message = live(&r).await;
    assert!(eventually(|| pins(&r) == [(42, message, true)]).await, "{:?}", pins(&r));
    // An edit does not pin again.
    r.agent.flows.edit("run_1", |v| v.tasks[0].state = TaskState::InReview);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit == Some(message) && s.text.contains("review")).await);
    assert_eq!(pins(&r), [(42, message, true)]);
    // The end: that message, and no other, is unpinned.
    r.agent.flows.edit("run_1", |v| v.state = RunState::Done);
    updated(&r, "run_1");
    assert!(eventually(|| pins(&r) == [(42, message, true), (42, message, false)]).await, "{:?}", pins(&r));
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(pins(&r).len(), 2, "the unpin is made once");
}

#[tokio::test]
async fn a_run_that_is_already_over_is_not_pinned_and_the_setting_off_pins_nothing() {
    let r = rig().await.paired(json!({})).await;
    add(&r, run("run_1", RunState::Done, vec![task("M.1", "a", TaskState::Done, 1)]));
    updated(&r, "run_1");
    live(&r).await;
    r.settle().await;
    assert!(pins(&r).is_empty());

    let r = rig().await.paired(json!({})).await;
    r.agent.no_pin.store(true, Ordering::SeqCst);
    add(&r, working());
    updated(&r, "run_1");
    live(&r).await;
    r.settle().await;
    assert!(pins(&r).is_empty(), "pinRunMessage is off");
}

#[tokio::test]
async fn a_refused_pin_does_not_stop_the_run_and_nothing_is_unpinned_that_was_not_pinned() {
    let r = rig().await.paired(json!({})).await;
    r.api.refuse_pin.store(true, Ordering::SeqCst);
    add(&r, working());
    updated(&r, "run_1");
    let message = live(&r).await;
    r.settle().await;
    r.agent.flows.edit("run_1", |v| v.state = RunState::Done);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit == Some(message) && s.text.starts_with("> Set up agent skill  -  done")).await);
    r.settle().await;
    assert!(pins(&r).is_empty(), "{:?}", pins(&r));
}

#[tokio::test]
async fn opening_the_run_again_moves_the_pin_to_the_new_message() {
    let r = rig().await.paired(json!({})).await;
    add(&r, working());
    updated(&r, "run_1");
    let first = live(&r).await;
    assert!(eventually(|| pins(&r).len() == 1).await);
    r.api.update(text(2, 42, "/runs"));
    assert!(r.api.until(|s| s.text.starts_with("Runs (1/1)")).await);
    let list = r.api.sent().iter().rev().find(|s| s.text.starts_with("Runs (1/1)")).cloned().unwrap();
    r.api.update(press(3, 42, list.id, &data(list.keyboard.as_ref().unwrap(), "1. Set up agent skill").unwrap()));
    assert!(eventually(|| pins(&r).len() == 3).await, "{:?}", pins(&r));
    let second = r.api.sent().iter().rev().find(|s| s.edit.is_none() && s.text.starts_with("> ")).map(|s| s.id).unwrap();
    assert_ne!(first, second);
    assert_eq!(pins(&r), [(42, first, true), (42, first, false), (42, second, true)]);
}

#[tokio::test]
async fn the_notice_of_a_pin_is_no_stranger_and_no_attachment() {
    let r = rig().await.paired(json!({})).await;
    let before = r.sent();
    // What Telegram sends when the bot pins: a service message from the bot in the owner's private chat.
    let notice: Update = serde_json::from_value(json!({"update_id": 40, "message": {"message_id": 300, "from": {"id": 7, "is_bot": true, "first_name": "KAgent", "username": "kagent_bot"}, "chat": {"id": 42, "type": "private"}, "date": 1700000000, "pinned_message": {"message_id": 101, "chat": {"id": 42, "type": "private"}, "date": 1700000000, "text": "> run"}}})).unwrap();
    r.api.update(notice);
    assert!(eventually(|| r.bots.bot.offset() == Some(41)).await, "the notice was not handled");
    r.settle().await;
    assert_eq!(r.sent(), before, "nothing is answered");
    assert_eq!(r.bots.bot.strangers().0, 0, "the bot's own pin is not a stranger");
}
