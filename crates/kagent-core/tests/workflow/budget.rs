//! H4 (workflows.md section 17): a budget per run and task, checked before each request. The scripted model counts the calls it gets, so a
//! request that is refused is shown not to have reached the provider; the clock is injected; the coder is a fake that streams counts.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::workflow::budget::{Hold, HoldKind, Scope};
use kagent_core::workflow::{emit, Definition, EngineConfig, RunState, StartRequest, TaskState};
use tokio::sync::Notify;

use super::coder::{coded, FakeCoder, Play};
use super::restart::restarted;
use super::rig::*;

const IMPL: &str = "  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n";
const REVIEW: &str = "  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n";
const WRAP: &str = "  - id: wrap\n    role: orchestrator\n    do: summary\n";
const PLAN_STEP: &str = "  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n    gate: owner\n";
const TASK: &str = "Implement T1: build the thing";

/// A definition with `head` (the `budget:` block) and the steps; `imp` is added to the implementer step, `plan` makes it plan-implement-review.
pub fn text(name: &str, head: &str, plan: bool, imp: &str, parallel: u32) -> String {
    let par = if parallel > 1 { format!("    parallel: {parallel}\n") } else { String::new() };
    format!("name: {name}\ndescription: d\n{head}steps:\n{}{IMPL}{imp}{par}{REVIEW}{WRAP}", if plan { PLAN_STEP } else { "" })
}

async fn capped(head: &str) -> Wf {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", head, false, "", 1));
    w
}

fn hold(w: &Wf, id: &str, task: &str) -> Hold {
    w.task(id, task).park.expect("parked").hold.expect("a hold")
}

#[test]
fn a_budget_is_read_written_back_and_checked_by_range() {
    let head = "budget:\n  run: {requests: 400, tokens: 2000000, minutes: 120}\n  task: {requests: 60, minutes: 30}\n  stall: {minutes: 15, repeats: 8}\n";
    let t = text("full", head, true, "    budget: {requests: 20}\n", 2);
    let d = Definition::parse(&t, "full", &known_profile).unwrap();
    assert_eq!((d.budget.run.requests, d.budget.task.tokens, d.budget.stall.repeats), (Some(400), None, Some(8)));
    assert_eq!(d.step(kagent_core::workflow::Role::Implementer).unwrap().budget.requests, Some(20));
    let back = Definition::parse(&emit::to_yaml(&d).unwrap(), "full", &known_profile).unwrap();
    assert_eq!(back, d, "what the form writes reads back the same");
    assert!(Definition::parse(&text("x", "", true, "", 1), "x", &known_profile).unwrap().budget.is_empty(), "none set is no limit");
    let err = |head: &str, imp: &str| Definition::parse(&text("x", head, true, imp, 1), "x", &known_profile).unwrap_err();
    assert_eq!(err("budget:\n  task: {requests: 0}\n", ""), "budget.task.requests: 1 to 1000000, not 0");
    assert!(err("budget:\n  task: {cost: 5}\n", "").contains("budget: unknown field `cost`"), "no money");
    assert_eq!(err("budget:\n  stall: {repeats: 1}\n", ""), "budget.stall.repeats: 2 to 100, not 1");
    assert!(err("", "    budget: {minutes: 0}\n").starts_with("steps[1].budget.minutes: 1 to 100000"));
    let orch = text("x", "", true, "", 1).replace("    do: summary\n", "    do: summary\n    budget: {requests: 3}\n");
    assert!(Definition::parse(&orch, "x", &known_profile).unwrap_err().contains("the orchestrator step has no worker"));
}

#[tokio::test]
async fn the_request_that_would_pass_the_tasks_requests_is_not_sent_and_the_task_waits_for_the_owner() {
    let w = capped("budget:\n  task: {requests: 2}\n").await;
    w.model.script(TASK, vec![call("probe_a"), call("probe_a"), say("never asked")]);
    let id = w.start("capped", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(w.model.of(TASK).len(), 2, "the third request was not sent: the provider was not called");
    let t = run.task("T1").unwrap();
    assert_eq!((t.state, t.parks), (TaskState::Parked, 0), "a budget park is not a park of 13.2");
    let park = t.park.as_ref().unwrap();
    assert_eq!((park.until, park.auto, park.stage, park.reason.as_str()), (None, false, TaskState::Implementing, "budget: requests, used 2 of 2"));
    assert_eq!(park.hold, Some(Hold { kind: HoldKind::Budget, scope: Scope::Task, unit: "requests".into(), used: 2, limit: 2, over: 0 }));
    assert_eq!(t.usage.requests, Some(2));
    assert!(run.reason.starts_with("waiting for you: budget: requests, used 2 of 2"), "{}", run.reason);
    assert_eq!(run.parked_until, None);
    assert_eq!(w.notices().iter().filter(|n| n.contains("stopped at its budget: requests, used 2 of 2")).count(), 1, "{:?}", w.notices());
    // No wake time and no timer: the clock far ahead and a long look change nothing, and Continue is refused.
    w.at("23:00:00");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!((w.run(&id).state, w.model.of(TASK).len()), (RunState::Parked, 2));
    let refused = w.engine.continue_parked(&id, Some("T1")).unwrap_err().to_string();
    assert!(refused.contains("stopped at its budget") && refused.contains("raise the budget, pick another model, or stop"), "{refused}");
    assert!(w.engine.continue_parked(&id, None).unwrap_err().to_string().contains("no task is parked"), "the run's Continue skips it too");
    assert!(w.model.of("Review T1: build the thing").is_empty(), "nothing else went on");
    // Stop: the owner drops it, and the report says where it stopped.
    w.engine.decide(&id, "T1", kagent_core::workflow::Decision::Drop).await.unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.tasks[0].error == "stopped at its budget: 2 of 2 requests" && run.report.contains("stopped at its budget: 2 of 2 requests"), "{}", run.report);
}

#[tokio::test]
async fn tokens_refuse_once_reached_and_the_answer_that_crossed_the_limit_is_recorded() {
    let w = capped("budget:\n  task: {tokens: 300}\n").await;
    w.model.script(TASK, vec![with_usage(call("probe_a"), 200, 50, None), with_usage(call("probe_a"), 100, 10, None), say("never asked")]);
    let id = w.start("capped", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(w.model.of(TASK).len(), 2);
    let h = run.task("T1").unwrap().park.as_ref().unwrap().hold.clone().unwrap();
    assert_eq!((h.unit.as_str(), h.used, h.limit, h.over), ("tokens", 360, 300, 60));
    assert_eq!(run.task("T1").unwrap().park.as_ref().unwrap().reason, "budget: tokens, used 360 of 300 (60 over the limit)");
    // The overshoot is a fact of the run, never hidden.
    assert_eq!(run.over.len(), 1);
    let o = &run.over[0];
    assert_eq!((o.task.as_str(), o.scope, o.unit.word(), o.used, o.limit), ("T1", Scope::Task, "tokens", 360, 300));
}

#[tokio::test]
async fn minutes_are_read_from_the_clock_at_each_request() {
    let w = capped("budget:\n  task: {minutes: 1}\n").await;
    let release = Arc::new(Notify::new());
    w.model.script(TASK, vec![gate_tool(&release, "probe_a"), say("never asked")]);
    let id = w.start("capped", "build the thing").await.id;
    until(10, "the first request is in flight", || w.model.requests() == 1).await;
    w.at("10:01:30");
    release.notify_one();
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(w.model.of(TASK).len(), 1);
    let h = hold(&w, &id, "T1");
    assert_eq!((h.unit.as_str(), h.used, h.limit), ("minutes", 1, 1), "90 seconds of a worker that runs now: one whole minute");
    assert!(run.task("T1").unwrap().park.as_ref().unwrap().reason.starts_with("budget: minutes, used 1 of 1"));
}

#[tokio::test]
async fn the_run_budget_parks_every_task_that_asks_and_a_request_in_flight_is_reserved() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("runcap".into(), text("runcap", "budget:\n  run: {requests: 3}\n", true, "", 2));
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    // Both implementers are held until both have asked: the run's three requests are then taken (the planner and the two), whichever
    // got its turn first, so neither reviewer can be the one that finds a request left.
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&r1, "T1 done")]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, "T2 done")]);
    let id = w.start("runcap", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    until(10, "both implementers asked the model", || w.model.of("Implement T1: Title T1").len() == 1 && w.model.of("Implement T2: Title T2").len() == 1).await;
    r1.notify_one();
    r2.notify_one();
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((w.model.requests(), w.model.of("Review T1: Title T1").len(), w.model.of("Review T2: Title T2").len()), (3, 0, 0), "the planner and two implementers; both reviewers were refused");
    for t in &run.tasks {
        let h = t.park.as_ref().unwrap().hold.as_ref().unwrap();
        assert_eq!((t.state, t.park.as_ref().unwrap().stage, h.scope, h.unit.as_str(), h.used, h.limit), (TaskState::Parked, TaskState::InReview, Scope::Run, "requests", 3, 3));
        assert_eq!(t.park.as_ref().unwrap().reason, "budget: requests of the whole run, used 3 of 3");
    }
    assert_eq!(w.notices().iter().filter(|n| n.contains("stopped at its budget")).count(), 2, "one notice for each task");

    // Reserved: with one request of the run left, two tasks cannot both take it.
    let w = wf().await;
    w.defs.lock().unwrap().insert("runcap".into(), text("runcap", "budget:\n  run: {requests: 2}\n", true, "", 2));
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![gate(&r1, "T1 done")]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, "T2 done")]);
    let id = w.start("runcap", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    // Whichever of the two asked second was refused: the one in flight had taken the last request of the run.
    until(10, "one of the two is parked", || w.run(&id).tasks.iter().any(|t| t.state == TaskState::Parked)).await;
    let run = w.run(&id);
    let parked = run.tasks.iter().find(|t| t.state == TaskState::Parked).unwrap();
    assert_eq!(hold(&w, &id, &parked.id).used, 2, "the planner's request and the other task's, which is still in flight");
    assert_eq!(w.model.of(&format!("Implement {}: Title {}", parked.id, parked.id)).len(), 0, "the provider was not called for it");
    r2.notify_one();
    r1.notify_one();
}

#[tokio::test]
async fn a_step_budget_replaces_the_task_default_but_the_count_is_the_tasks_whole() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("steps".into(), text("steps", "budget:\n  task: {requests: 1}\n", false, "    budget: {requests: 3}\n", 1));
    w.model.script(TASK, vec![call("probe_a"), say("done")]);
    let id = w.start("steps", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(w.model.of(TASK).len(), 2, "the implementer's own limit (3) applied, not the default (1)");
    let h = run.task("T1").unwrap().park.as_ref().unwrap().hold.clone().unwrap();
    assert_eq!((run.task("T1").unwrap().park.as_ref().unwrap().stage, h.used, h.limit), (TaskState::InReview, 2, 1), "the reviewer has the default, against what the whole task used");
    assert!(w.model.of("Review T1: build the thing").is_empty());
}

#[tokio::test]
async fn a_planner_that_reaches_the_limit_fails_the_run() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("pl".into(), text("pl", "", true, "", 1).replace("    worker: {kind: subagent, profile: planner}\n", "    worker: {kind: subagent, profile: planner}\n    budget: {requests: 1}\n"));
    w.model.script("Plan: g", vec![say("no plan in this answer"), plan(&[("T1", &[], &[])])]);
    let id = w.start("pl", "g").await.id;
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.reason.contains("the planner stopped at its budget: 1 of 1 requests"), "{}", run.reason);
    assert_eq!(w.model.of("Plan: g").len(), 1, "the repair request was not sent");
}

#[tokio::test]
async fn a_task_parked_at_a_budget_survives_a_restart_and_nothing_wakes_it() {
    let w = capped("budget:\n  task: {requests: 1}\n").await;
    w.model.script(TASK, vec![say("done")]);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    let second = restarted(&w);
    second.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..second.config() });
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.tasks[0].state), (RunState::Parked, TaskState::Parked));
    assert_eq!(run.tasks[0].park.as_ref().unwrap().hold.as_ref().unwrap().limit, 1);
    // Far in the future, and a long look: still waiting; Continue is refused.
    second.set_clock(Arc::new(|| chrono::Utc::now() + chrono::Duration::days(3)));
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(second.get(&id).unwrap().state, RunState::Parked);
    assert!(second.continue_parked(&id, Some("T1")).is_err());
    assert_eq!(w.model.of(TASK).len(), 1);
}

#[tokio::test]
async fn budget_parks_do_not_count_toward_the_three_parks_of_a_usage_limit() {
    let (w, fake) = coded().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("coded".into(), super::coder::CODED.replace("description: d\n", "description: d\nbudget:\n  task: {requests: 1}\n"));
    for _ in 0..3 {
        fake.play(Play::Fail("usage limit reached: Claude usage limit reached, resets 2030-01-01T12:00:00Z"));
    }
    fake.play(Play::Streaming(&[(1, None, None)]));
    let id = w.start("coded", "build the thing").await.id;
    for n in 1..=3 {
        until(10, "parked for the limit", || w.run(&id).tasks[0].state == TaskState::Parked && w.run(&id).tasks[0].parks == n && w.run(&id).tasks[0].park.as_ref().is_some_and(|p| p.hold.is_none())).await;
        w.engine.continue_parked(&id, None).unwrap();
    }
    // The fourth coder run is the first that gets to a request, and that one is the budget: the owner decides, the task does not fail.
    until(10, "parked for the budget", || w.run(&id).tasks[0].park.as_ref().and_then(|p| p.hold.as_ref()).is_some()).await;
    let t = w.task(&id, "T1");
    assert_eq!((t.state, t.parks, t.park.unwrap().reason.as_str()), (TaskState::Parked, 3, "budget: requests, used 1 of 1"), "three parks for the limit and a budget park beside them, not a fourth");
}

#[tokio::test]
async fn a_coder_is_stopped_on_its_minutes_by_the_drivers_timer_through_the_stop_path() {
    let (w, fake) = coded().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("coded".into(), super::coder::CODED.replace("description: d\n", "description: d\nbudget:\n  task: {minutes: 2}\n"));
    fake.play(Play::Hold);
    let id = w.start("coded", "build the thing").await.id;
    until(10, "the coder runs", || fake.started.lock().unwrap().len() == 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(w.run(&id).tasks[0].state, TaskState::Implementing, "two minutes have not passed");
    w.at("10:02:30");
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(fake.stopped.lock().unwrap().len(), 1, "the existing stop path killed it");
    let h = run.tasks[0].park.as_ref().unwrap().hold.clone().unwrap();
    assert_eq!((h.unit.as_str(), h.used, h.limit, h.scope), ("minutes", 2, 2, Scope::Task));
    // A coder whose limit is reached already is not started again.
    assert!(w.engine.continue_parked(&id, Some("T1")).is_err());
    assert_eq!(fake.started.lock().unwrap().len(), 1);
}

async fn streaming(head: &str, events: &'static [(u64, Option<u64>, Option<u64>)]) -> (Wf, Arc<FakeCoder>, String) {
    let (w, fake) = coded().await;
    w.defs.lock().unwrap().insert("coded".into(), super::coder::CODED.replace("description: d\n", &format!("description: d\n{head}")));
    fake.play(Play::Streaming(events));
    let id = w.start("coded", "build the thing").await.id;
    (w, fake, id)
}

#[tokio::test]
async fn a_coder_is_stopped_when_its_stream_shows_the_requests_or_the_tokens_reached() {
    let (w, fake, id) = streaming("budget:\n  task: {requests: 3}\n", &[(1, None, None), (2, None, None), (3, None, None), (4, None, None)]).await;
    let run = w.until_state(&id, RunState::Parked).await;
    let h = run.tasks[0].park.as_ref().unwrap().hold.clone().unwrap();
    assert_eq!((h.unit.as_str(), h.used, h.limit, h.over), ("requests", 3, 3, 0), "stopped at the event that reached it, before the fourth");
    assert_eq!(fake.stopped.lock().unwrap().len(), 1);
    assert_eq!(run.tasks[0].usage.requests, Some(3), "what the stream counted is kept: the tool's own report never comes");

    let (w, fake, id) = streaming("budget:\n  task: {tokens: 500}\n", &[(1, Some(300), Some(100)), (2, Some(400), Some(150)), (3, Some(500), Some(200))]).await;
    let run = w.until_state(&id, RunState::Parked).await;
    let h = run.tasks[0].park.as_ref().unwrap().hold.clone().unwrap();
    assert_eq!((h.unit.as_str(), h.used, h.limit, h.over), ("tokens", 550, 500, 50), "the event that carried the limit past was already made: the overshoot is said");
    assert_eq!((run.tasks[0].usage.input_tokens, run.tasks[0].usage.output_tokens, fake.stopped.lock().unwrap().len()), (Some(400), Some(150), 1));
    assert_eq!(run.over.iter().map(|o| (o.unit.word(), o.used, o.limit)).collect::<Vec<_>>(), [("tokens", 550, 500)]);

    // A number that is not a count (a tool's made-up value) does not stop it.
    let (w, _fake, id) = streaming("budget:\n  task: {tokens: 500}\n", &[(1, Some(u64::MAX), None)]).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(w.run(&id).tasks[0].state, TaskState::Implementing);
}

#[tokio::test]
async fn an_unattended_run_sends_one_notice_and_waits() {
    let w = capped("budget:\n  task: {requests: 1}\n").await;
    w.model.script(TASK, vec![say("done")]);
    let run = w
        .engine
        .start_run(StartRequest { workflow: "capped".into(), project: w.project.to_string_lossy().to_string(), goal: "build the thing".into(), origin_session: None, ticket: None, models: Default::default(), schedule: Some("t1".into()), attended: false, desk: false, trigger: None, event: None })
        .await
        .unwrap();
    w.until_state(&run.id, RunState::Parked).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.notices().iter().filter(|n| n.contains("stopped at its budget")).count(), 1, "{:?}", w.notices());
    assert_eq!((w.run(&run.id).state, w.model.requests()), (RunState::Parked, 1));
}
