//! H4 (workflows.md section 17.12): one notice when a budget is 70 % and 90 % used. The scripted model, the injected clock and the fake
//! coder; nothing waits on wall-clock time: every wait is for a count the engine made.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::workflow::budget::{Limits, Scope, Unit};
use kagent_core::workflow::budget_warn::Warned;
use kagent_core::workflow::{EngineConfig, RunState};
use tokio::sync::Notify;

use super::budget::text;
use super::coder::{coded, Play};
use super::restart::restarted;
use super::rig::*;

const TASK: &str = "Implement T1: build the thing";

async fn capped(head: &str) -> Wf {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", head, false, "", 1));
    w
}

/// The notices of the budget kind (a warning is "has used N% of its"), in the order they were sent.
fn warnings(w: &Wf) -> Vec<String> {
    w.notices().into_iter().filter(|n| n.contains("% of its ")).collect()
}

fn calls(n: usize) -> Vec<Step> {
    (0..n).map(|_| call("probe_a")).collect()
}

#[tokio::test]
async fn requests_of_a_task_say_70_and_90_once_each_with_what_is_left() {
    let w = capped("budget:\n  task: {requests: 20}\n").await;
    let mut steps = calls(18);
    steps.push(say("done"));
    w.model.script(TASK, steps);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("capped", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(
        warnings(&w),
        [
            "Run \"build the thing\": task T1 \"build the thing\" has used 70% of its requests budget: 14 of 20, 6 left.",
            "Run \"build the thing\": task T1 \"build the thing\" has used 90% of its requests budget: 18 of 20, 2 left.",
        ],
        "the 20th request reached the limit: that is no threshold"
    );
    assert_eq!(run.warned, [Warned { task: "T1".into(), unit: Unit::Requests, level: 90, limit: 20 }]);
    assert!(run.report.contains("(notices sent: requests 90%)"), "{}", run.report);
}

#[tokio::test]
async fn tokens_of_the_run_say_70_and_90_once_each() {
    let w = capped("budget:\n  run: {tokens: 1000}\n").await;
    w.model.script(
        TASK,
        vec![with_usage(call("probe_a"), 250, 0, None), with_usage(call("probe_a"), 250, 0, None), with_usage(call("probe_a"), 200, 50, None), with_usage(call("probe_a"), 100, 50, None), with_usage(say("done"), 20, 20, None)],
    );
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Done).await;
    assert_eq!(
        warnings(&w),
        [
            "Run \"build the thing\": the run has used 70% of its tokens budget: 750 of 1000, 250 left.",
            "Run \"build the thing\": the run has used 90% of its tokens budget: 900 of 1000, 100 left.",
        ]
    );
}

#[tokio::test]
async fn minutes_of_a_task_are_read_from_the_clock_and_say_70_and_90_once_each() {
    let w = capped("budget:\n  task: {minutes: 30}\n").await;
    let (a, b, c) = (Arc::new(Notify::new()), Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script(TASK, vec![gate_tool(&a, "probe_a"), gate_tool(&b, "probe_a"), gate(&c, "done")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("capped", "build the thing").await.id;
    until(10, "the first request is in flight", || w.model.requests() == 1).await;
    w.at("10:20:00");
    a.notify_one();
    until(10, "the second request is in flight", || w.model.requests() == 2).await;
    assert!(warnings(&w).is_empty(), "20 of 30 minutes is below 70 %: {:?}", w.notices());
    w.at("10:21:30");
    b.notify_one();
    until(10, "the third request is in flight", || w.model.requests() == 3).await;
    assert_eq!(warnings(&w), ["Run \"build the thing\": task T1 \"build the thing\" has used 70% of its minutes budget: 21 of 30, 9 left."]);
    w.at("10:28:00");
    c.notify_one();
    w.until_state(&id, RunState::Done).await;
    let all = warnings(&w);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[1].contains("has used 90% of its minutes budget: 28 of 30, 2 left."), "{all:?}");
}

#[tokio::test]
async fn a_raise_counts_the_thresholds_again_against_the_new_limit_and_nothing_repeats() {
    let w = capped("budget:\n  task: {requests: 4}\n").await;
    // 3 of 4 is 70 %; the 4th request reaches the limit (silent) and the 5th is refused. After the raise to 14: 10 is 70 %, 13 is 90 %.
    let mut steps = calls(4);
    steps.extend(calls(9));
    steps.push(say("done"));
    w.model.script(TASK, steps);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    assert_eq!(warnings(&w).len(), 1, "{:?}", w.notices());
    assert!(warnings(&w)[0].contains("has used 70% of its requests budget: 3 of 4, 1 left."));
    w.engine.raise_budget(&id, "T1", Scope::Task, Limits { requests: Some(14), ..Default::default() }).unwrap();
    until(10, "the 90 % notice", || warnings(&w).len() == 3).await;
    let all = warnings(&w);
    assert!(all[1].contains("70% of its requests budget: 10 of 14, 4 left."), "{all:?}");
    assert!(all[2].contains("90% of its requests budget: 13 of 14, 1 left."), "{all:?}");
    w.engine.stop_run(&id).await.unwrap();
    assert_eq!(warnings(&w).len(), 3, "never repeated");
    assert_eq!(w.run(&id).warned, [Warned { task: "T1".into(), unit: Unit::Requests, level: 90, limit: 14 }]);
}

#[tokio::test]
async fn a_coders_streamed_counts_say_70_and_90_as_they_come() {
    let (w, fake) = coded().await;
    w.defs.lock().unwrap().insert("coded".into(), super::coder::CODED.replace("description: d\n", "description: d\nbudget:\n  task: {requests: 10}\n"));
    fake.play(Play::Streaming(&[(1, None, None), (6, None, None), (7, None, None), (7, None, None), (8, None, None), (9, None, None)]));
    let id = w.start("coded", "build the thing").await.id;
    until(10, "both notices", || warnings(&w).len() == 2).await;
    let all = warnings(&w);
    assert!(all[0].contains("70% of its requests budget: 7 of 10, 3 left."), "{all:?}");
    assert!(all[1].contains("90% of its requests budget: 9 of 10, 1 left."), "{all:?}");
    // The tool's counts were only streamed: the run's totals have them added by the engine, not twice.
    assert_eq!(w.run(&id).tasks[0].usage.requests, None);
}

#[tokio::test]
async fn a_restart_keeps_what_was_announced() {
    let w = capped("budget:\n  task: {requests: 10}\n").await;
    let release = Arc::new(Notify::new());
    let mut steps = calls(7);
    steps.push(gate_tool(&release, "probe_a"));
    w.model.script(TASK, steps);
    let id = w.start("capped", "build the thing").await.id;
    until(10, "the 70 % notice and the 8th request in flight", || warnings(&w).len() == 1 && w.model.requests() == 8).await;
    let second = restarted(&w);
    let kept = second.get(&id).unwrap().warned;
    assert_eq!(kept, [Warned { task: "T1".into(), unit: Unit::Requests, level: 70, limit: 10 }], "it is in run.json");
    w.engine.stop_run(&id).await.unwrap();
}
