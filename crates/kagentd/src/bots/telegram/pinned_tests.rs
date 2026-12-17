//! The bot's own pins over a restart (bots.md section 12): written down when made, taken away when the run is over or gone, an unpin that
//! fails is tried again a bounded number of times, and nothing but the bot's own pin is ever unpinned.

use std::sync::atomic::Ordering;

use kagent_core::workflow::{RunState, TaskState};

use super::pinned::{Pins, MAX_TRIES};
use super::tests::{paired, Rig, CHAT};
use super::*;
use crate::bots::fakes::GateClock;
use crate::bots::runs_tg::fixtures::{run, task};

async fn pinned_run(r: &Rig) -> i64 {
    r.agent.flows.runs.lock().unwrap().insert(0, run("run_1", RunState::Working, vec![task("M.1", "Service core", TaskState::Implementing, 1)]));
    r.bot.run_changed("run_1", Follow::Started).await;
    let pins = r.api.pins.lock().unwrap().clone();
    assert_eq!(pins.len(), 1, "{pins:?}");
    pins[0].1
}

fn log(r: &Rig) -> Vec<(i64, i64, bool)> {
    r.api.pins.lock().unwrap().clone()
}

/// A bot as KAgent starts again: the same folder, nothing in memory.
fn restarted(r: &Rig) -> Arc<Bot> {
    let bot = Bot::new(r.api.clone(), r.agent.clone(), GateClock::new(), r.dir.path());
    bot.restore();
    bot
}

#[tokio::test]
async fn a_pin_survives_a_restart_and_is_unpinned_when_the_run_has_ended() {
    let r = paired();
    let message = pinned_run(&r).await;
    let again = restarted(&r);
    again.sweep_pins().await;
    assert_eq!(log(&r), [(CHAT, message, true)], "the run still goes: its pin stays");
    r.agent.flows.edit("run_1", |v| v.state = RunState::Done);
    again.sweep_pins().await;
    assert_eq!(log(&r), [(CHAT, message, true), (CHAT, message, false)], "that message by its id, once");
    again.sweep_pins().await;
    restarted(&r).sweep_pins().await;
    assert_eq!(log(&r).len(), 2, "forgotten on disk too");
    assert!(Pins::load(r.dir.path()).all().is_empty());
}

#[tokio::test]
async fn a_pin_of_a_run_that_is_gone_is_unpinned_too() {
    let r = paired();
    let message = pinned_run(&r).await;
    r.agent.flows.runs.lock().unwrap().clear();
    restarted(&r).sweep_pins().await;
    assert_eq!(log(&r), [(CHAT, message, true), (CHAT, message, false)]);
}

#[tokio::test]
async fn a_failed_unpin_is_tried_again_and_given_up_after_a_bounded_number_of_tries() {
    let r = paired();
    let message = pinned_run(&r).await;
    r.agent.flows.edit("run_1", |v| v.state = RunState::Done);
    let bot = restarted(&r);
    // Two refusals, then it works.
    r.api.fail_unpins.store(2, Ordering::SeqCst);
    for _ in 0..4 {
        bot.sweep_pins().await;
    }
    assert_eq!(r.api.unpin_calls.load(Ordering::SeqCst), 3);
    assert_eq!(log(&r), [(CHAT, message, true), (CHAT, message, false)]);
    // A pin that is never taken: MAX_TRIES asks in all, then it is forgotten.
    let r = paired();
    pinned_run(&r).await;
    r.agent.flows.edit("run_1", |v| v.state = RunState::Done);
    r.api.fail_unpins.store(u32::MAX, Ordering::SeqCst);
    let bot = restarted(&r);
    for _ in 0..MAX_TRIES + 3 {
        bot.sweep_pins().await;
    }
    assert_eq!(r.api.unpin_calls.load(Ordering::SeqCst), MAX_TRIES);
    assert!(Pins::load(r.dir.path()).all().is_empty());
}

#[tokio::test]
async fn only_the_bots_own_pin_is_ever_unpinned() {
    let r = paired();
    // A refused pin is no record, so nothing is unpinned at the end; a record of another chat is forgotten without a call.
    r.api.refuse_pin.store(true, Ordering::SeqCst);
    r.agent.flows.runs.lock().unwrap().insert(0, run("run_1", RunState::Working, vec![task("M.1", "a", TaskState::Implementing, 1)]));
    r.bot.run_changed("run_1", Follow::Started).await;
    assert!(Pins::load(r.dir.path()).all().is_empty());
    std::fs::write(r.dir.path().join("telegram-pins.json"), r#"{"pins": [{"run": "run_9", "chat": 99, "message": 5}]}"#).unwrap();
    restarted(&r).sweep_pins().await;
    assert_eq!(r.api.unpin_calls.load(Ordering::SeqCst), 0);
    assert!(Pins::load(r.dir.path()).all().is_empty());
}
