//! W5 part A (workflows.md section 13): a worker that ends on a usage limit parks its task instead of failing it, the run goes on
//! with what it can, and the task continues at the reset (a timer on an injected clock), on Continue, or never (Stop, Drop). A
//! coder says its limit in its error; a subagent through the route book (a fake `Routes` here, which records it as the real one does).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::routes::{LimitSeen, Routes, Walk, WalkAsk};
use kagent_core::workflow::{Decision, Engine, EngineConfig, RunState, TaskState};

use super::coder::{coded, FakeCoder, Play};
use super::rig::*;

const LIMIT_AT_12: &str = "usage limit reached: Claude usage limit reached, resets 2030-01-01T12:00:00Z";
const PAR2: &str = "name: par2\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n    parallel: 2\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

/// The route book as a test plays it: a request that failed on a quota with no entry left is a limit with the reset set here.
#[derive(Default)]
pub struct FakeRoutes {
    pub until: Mutex<Option<chrono::DateTime<chrono::Utc>>>,
    seen: Mutex<HashMap<String, LimitSeen>>,
}

impl Routes for FakeRoutes {
    fn walk(&self, _: &WalkAsk<'_>) -> Walk {
        Walk::default()
    }
    fn failed(&self, session_id: &str, _: &str, _: &str, class: &str, moved_to: Option<&str>) {
        if class == "quota" && moved_to.is_none() {
            let until = *self.until.lock().unwrap();
            self.seen.lock().unwrap().insert(session_id.to_string(), LimitSeen { until, said: "the provider is out of quota".into() });
        }
    }
    fn answered(&self, session_id: &str, _: &str, _: &str) {
        self.seen.lock().unwrap().remove(session_id);
    }
    fn limit_seen(&self, session_id: &str) -> Option<LimitSeen> {
        self.seen.lock().unwrap().remove(session_id)
    }
}

fn tuned(engine: &Engine) {
    engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..engine.config() });
}

async fn coded_rig() -> (Wf, Arc<FakeCoder>) {
    let (w, fake) = coded().await;
    tuned(&w.engine);
    (w, fake)
}

async fn routed(until: Option<&str>) -> Wf {
    let w = wf().await;
    tuned(&w.engine);
    let routes = Arc::new(FakeRoutes::default());
    *routes.until.lock().unwrap() = until.map(|t| chrono::DateTime::parse_from_rfc3339(&format!("2030-01-01T{t}Z")).unwrap().with_timezone(&chrono::Utc));
    w.agent.set_routes(routes);
    w.defs.lock().unwrap().insert("par2".into(), PAR2.into());
    w
}

fn hm(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(&format!("2030-01-01T{s}Z")).unwrap().with_timezone(&chrono::Utc)
}

#[tokio::test]
async fn a_coder_limit_parks_the_task_and_the_timer_wakes_it_after_the_reset() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail(LIMIT_AT_12));
    fake.play(Play::Report(&["a.rs"], "done after the reset"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let run = w.start("coded", "build the thing").await;
    let run = w.until_state(&run.id, RunState::Parked).await;
    let t = &run.tasks[0];
    assert_eq!((t.state, t.parks, t.round), (TaskState::Parked, 1, 1));
    let park = t.park.as_ref().unwrap();
    assert_eq!((park.until, park.stage, park.auto), (Some(hm("12:00:00")), TaskState::Implementing, true));
    assert!(park.reason.contains("Claude usage limit reached"), "{}", park.reason);
    assert_eq!(run.parked_until, Some(hm("12:00:00")));
    assert!(run.reason.contains("continues at"), "{}", run.reason);
    assert!(w.notices().iter().any(|n| n.contains("is parked until") && n.contains("Claude usage limit reached")), "{:?}", w.notices());
    // It is saved: a file read back holds the park.
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{}/run.json", run.id))).unwrap()).unwrap();
    assert_eq!((saved["state"].as_str(), saved["tasks"][0]["state"].as_str(), saved["tasks"][0]["park"]["stage"].as_str()), (Some("parked"), Some("parked"), Some("implementing")));
    // Before the reset plus a minute nothing happens, however often the timer looks.
    w.at("12:00:30");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(w.run(&run.id).state, RunState::Parked);
    assert_eq!(fake.started.lock().unwrap().len(), 1);
    // After it the timer alone wakes the task (no call is made).
    w.at("12:01:05");
    let run = w.until_state(&run.id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks, run.tasks[0].park.is_none(), run.parked_until), (TaskState::Done, 1, true, None));
    // The scorecard's counter (18.4) is raised by the park and stays after the task went on.
    assert_eq!(run.tasks[0].parked.get("implementer").map(|c| (c.limit, c.budget, c.stall)), Some((1, 0, 0)));
    assert_eq!(fake.started.lock().unwrap().len(), 2, "a new coder run: a coder cannot go on");
    assert!(w.notices().iter().any(|n| n.contains("go on: the limit has reset")), "{:?}", w.notices());
}

#[tokio::test]
async fn other_tasks_go_on_and_a_subagent_limit_comes_from_the_route_book() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: two things", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota exceeded for this key"), say("T1 done after the reset")]);
    w.model.script("Implement T2: Title T2", vec![say("T2 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("par2", "two things").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state), (TaskState::Parked, TaskState::Done), "T2 did not wait for T1");
    assert_eq!(run.tasks[0].park.as_ref().unwrap().until, Some(hm("12:00:00")));
    assert!(w.model.of("Review T1: Title T1").is_empty());
    // The owner presses Continue on the one task: the same implementer session is told the limit has reset.
    w.engine.continue_parked(&id, Some("T1")).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks, run.tasks[0].after_limit), (TaskState::Done, 1, false));
    let t1 = w.model.of("Implement T1: Title T1");
    assert_eq!(t1.len(), 2);
    assert_eq!(t1[1].users.last().unwrap(), "Your usage limit has reset. Continue the task you were working on.");
    assert!(t1[1].n_messages > t1[0].n_messages, "the same session, with its context");
    assert_eq!(w.workers(&id).iter().filter(|c| c.title.starts_with("Implement T1")).count(), 1);
    assert!(w.engine.continue_parked(&id, Some("T1")).is_err(), "nothing is parked any more");
}

#[tokio::test]
async fn a_planner_that_hits_a_limit_parks_the_run_and_plans_again_at_the_reset() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: g", vec![fail("429 quota"), plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say("T1 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("par2", "g").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    let park = run.planner_park.as_ref().expect("the run holds the planner's park");
    assert_eq!((park.until, park.auto, run.planner_parks, run.parked_until), (Some(hm("12:00:00")), true, 1, Some(hm("12:00:00"))));
    assert!(run.tasks.is_empty() && run.reason.contains("continues at"), "{}", run.reason);
    assert!(w.notices().iter().any(|n| n.contains("the planner is parked until")), "{:?}", w.notices());
    // Saved: the file holds the park.
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/run.json"))).unwrap()).unwrap();
    assert_eq!((saved["state"].as_str(), saved["plannerParks"].as_u64()), (Some("parked"), Some(1)));
    assert!(saved["plannerPark"]["until"].is_string());
    // Before the reset plus a minute nothing happens, however often the timer looks.
    w.at("12:00:30");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((w.run(&id).state, w.model.of("Plan: g").len()), (RunState::Parked, 1));
    // After it the timer alone wakes the planner, and the run goes on to the end.
    w.at("12:01:05");
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.planner_park.is_none(), run.planner_parks, run.parked_until, w.model.of("Plan: g").len()), (true, 1, None, 2));
    assert!(w.notices().iter().any(|n| n.contains("the planner goes on: the limit has reset")), "{:?}", w.notices());
}

#[tokio::test]
async fn continue_plans_a_parked_planner_now_and_stop_ends_the_park() {
    let w = routed(None).await;
    w.model.script("Plan: g", vec![fail("429 quota"), plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say("T1 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("par2", "g").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.planner_park.as_ref().and_then(|p| p.until), run.parked_until), (None, None));
    assert!(run.reason.contains("no reset time known"), "{}", run.reason);
    // No reset time: no wake-up, however late.
    w.at("23:00:00");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.run(&id).state, RunState::Parked);
    assert!(w.engine.pause_run(&id).await.unwrap_err().to_string().contains("stop it, or continue it now"));
    assert!(w.engine.continue_parked(&id, Some("T1")).is_err(), "a task is not what waits");
    w.engine.continue_parked(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.planner_park.is_none(), w.model.of("Plan: g").len()), (true, 2));
    // Stop of a parked planner: stopped, no park, no wake-up.
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: g", vec![fail("429 quota"), plan(&[("T1", &[], &[])])]);
    let id = w.start("par2", "g").await.id;
    w.until_state(&id, RunState::Parked).await;
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.planner_park.is_none(), run.parked_until), (RunState::Stopped, true, None));
    w.at("13:00:00");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((w.run(&id).state, w.model.of("Plan: g").len()), (RunState::Stopped, 1), "no wake-up after a stop");
}

#[tokio::test]
async fn a_planner_that_keeps_hitting_the_limit_fails_the_run_at_the_fourth() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: g", vec![fail("429 quota"), fail("429 quota"), fail("429 quota"), fail("429 quota")]);
    let id = w.start("par2", "g").await.id;
    for n in 1..=3u32 {
        let run = w.until_state(&id, RunState::Parked).await;
        assert_eq!(run.planner_parks, n);
        w.engine.continue_parked(&id, None).unwrap();
    }
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.reason.contains("again after 3 parks"), "{}", run.reason);
}

#[tokio::test]
async fn a_planner_parked_over_a_restart_keeps_its_wake_up() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: g", vec![fail("429 quota"), plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say("T1 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("par2", "g").await.id;
    w.until_state(&id, RunState::Parked).await;
    // The first engine's clock stays at 10:00, so only the new engine wakes the planner.
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.planner_park.as_ref().and_then(|p| p.until)), (RunState::Parked, Some(hm("12:00:00"))));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.model.of("Plan: g").len(), 1);
    *clock.lock().unwrap() = hm("12:01:30");
    until(10, "the new engine plans again", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!(w.model.of("Plan: g").len(), 2);
}

#[tokio::test]
async fn a_planner_parked_with_a_late_wake_waits_for_continue() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: g", vec![fail("429 quota"), plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say("T1 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("par2", "g").await.id;
    w.until_state(&id, RunState::Parked).await;
    let clock = Arc::new(Mutex::new(hm("13:00:00")));
    let second = restarted(&w, &clock);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(second.get(&id).unwrap().state, RunState::Parked, "more than 30 minutes late: only the owner continues");
    second.continue_parked(&id, None).unwrap();
    until(10, "plans on Continue", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
}

#[tokio::test]
async fn stop_on_a_parked_run_stops_every_task_and_nothing_wakes() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail(LIMIT_AT_12));
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    assert!(w.engine.pause_run(&id).await.unwrap_err().to_string().contains("stop it, or continue it now"));
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.parked_until.is_some()), (RunState::Stopped, TaskState::Stopped, false));
    w.at("13:00:00");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((w.run(&id).state, fake.started.lock().unwrap().len()), (RunState::Stopped, 1), "no wake-up after a stop");
}

#[tokio::test]
async fn dropping_a_parked_task_blocks_its_dependents() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &["T1"], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota")]);
    let id = w.start("par2", "two").await.id;
    w.until_state(&id, RunState::Parked).await;
    assert!(w.engine.decide(&id, "T1", Decision::Accept).unwrap_err().to_string().contains("parked for a usage limit"), "accept is not for a parked task");
    w.engine.decide(&id, "T1", Decision::Drop).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state, run.tasks[0].park.is_none()), (TaskState::Dropped, TaskState::Blocked, true));
}

#[tokio::test]
async fn a_task_that_keeps_hitting_the_limit_fails_at_the_fourth() {
    let (w, fake) = coded_rig().await;
    for _ in 0..4 {
        fake.play(Play::Fail(LIMIT_AT_12));
    }
    let id = w.start("coded", "build the thing").await.id;
    for n in 1..=3 {
        until(10, "parked", || w.run(&id).tasks[0].state == TaskState::Parked && w.run(&id).tasks[0].parks == n).await;
        w.engine.continue_parked(&id, None).unwrap();
    }
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks), (TaskState::Failed, 3));
    assert!(run.tasks[0].error.starts_with("usage limit again after 3 parks: Claude usage limit reached"), "{}", run.tasks[0].error);
    assert_eq!(fake.started.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn no_reset_time_parks_with_no_wake_time_and_never_wakes_by_itself() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    fake.play(Play::Report(&[], "finished after Continue"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until), run.parked_until), (TaskState::Parked, Some(None), None));
    assert!(run.reason.contains("no reset time known; press Continue"), "{}", run.reason);
    assert!(w.notices().iter().any(|n| n.contains("parked: usage limit, no reset time known; press Continue when the limit is over")), "{:?}", w.notices());
    // However far the clock goes, nothing wakes it.
    w.at("23:59:00");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!((w.run(&id).state, fake.started.lock().unwrap().len()), (RunState::Parked, 1));
    // Continue queues it again.
    w.engine.continue_parked(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks, fake.started.lock().unwrap().len()), (TaskState::Done, 1, 2));
}

#[tokio::test]
async fn a_subagent_limit_with_no_reset_time_parks_and_stop_fails_it_for_good() {
    let w = routed(None).await;
    w.model.script("Plan: g", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota")]);
    let id = w.start("par2", "g").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until)), (TaskState::Parked, Some(None)));
    w.engine.stop_run(&id).await.unwrap();
    let run = w.until_state(&id, RunState::Stopped).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.is_some() && run.parked_until.is_some()), (TaskState::Stopped, false));
}

#[tokio::test]
async fn the_fourth_limit_with_no_reset_time_still_fails_the_task() {
    let (w, fake) = coded_rig().await;
    for _ in 0..4 {
        fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    }
    let id = w.start("coded", "build the thing").await.id;
    for n in 1..=3u32 {
        until(10, "the park", || w.run(&id).state == RunState::Parked && w.run(&id).tasks[0].parks == n).await;
        w.engine.continue_parked(&id, None).unwrap();
    }
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.tasks[0].error.starts_with("usage limit again after 3 parks"), "{}", run.tasks[0].error);
}

#[tokio::test]
async fn a_task_parked_with_no_reset_time_survives_a_restart_and_starts_no_timer() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    fake.play(Play::Report(&[], "finished after the restart"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until)), (RunState::Parked, TaskState::Parked, Some(None)));
    // The injected clock goes a day on: no wake-up.
    *clock.lock().unwrap() = hm("23:00:00");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((second.get(&id).unwrap().state, fake.started.lock().unwrap().len()), (RunState::Parked, 1));
    second.continue_parked(&id, None).unwrap();
    until(10, "Continue on the new engine", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn without_continue_after_limit_or_when_late_only_the_owner_continues() {
    for late in [false, true] {
        let (w, fake) = coded_rig().await;
        if !late {
            w.engine.set_config(EngineConfig { continue_after_limit: false, ..w.engine.config() });
        }
        fake.play(Play::Fail(LIMIT_AT_12));
        fake.play(Play::Report(&[], "finished"));
        w.model.script("Review T1: build the thing", vec![pass()]);
        let id = w.start("coded", "build the thing").await.id;
        w.until_state(&id, RunState::Parked).await;
        // The setting is off, or the daemon looks 31 minutes after the reset: no wake-up by itself.
        w.at(if late { "12:31:00" } else { "13:00:00" });
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!((w.run(&id).state, fake.started.lock().unwrap().len()), (RunState::Parked, 1), "late={late}");
        w.engine.continue_run(&id).await.unwrap();
        w.until_state(&id, RunState::Done).await;
    }
}

/// What a new daemon sees: another engine over the same folder, its own clock.
fn restarted(w: &Wf, clock: &Arc<Mutex<chrono::DateTime<chrono::Utc>>>) -> Arc<Engine> {
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(lookup_profile), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    let c = clock.clone();
    engine.set_clock(Arc::new(move || *c.lock().unwrap()));
    tuned(&engine);
    engine.recover();
    engine
}

#[tokio::test]
async fn a_parked_run_keeps_its_wake_up_over_a_restart() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail(LIMIT_AT_12));
    fake.play(Play::Report(&[], "finished after the restart"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    // The first engine's clock stays at 10:00, so only the new engine wakes the task.
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[0].park.as_ref().and_then(|p| p.until)), (RunState::Parked, TaskState::Parked, Some(hm("12:00:00"))));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 1);
    *clock.lock().unwrap() = hm("12:01:30");
    until(10, "the new engine wakes it", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_working_run_with_a_parked_task_comes_back_paused_with_the_park_intact() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota"), say("T1 done")]);
    w.model.script("Implement T2: Title T2", vec![Step::Hold, say("T2 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("par2", "two").await.id;
    until(10, "T1 parked, T2 running", || w.run(&id).tasks.len() == 2 && w.run(&id).tasks[0].state == TaskState::Parked && w.running_workers(&id) == 1 && w.model.of("Implement T2: Title T2").len() == 1).await;
    assert_eq!(w.run(&id).state, RunState::Working, "T2 still works");
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.reason.as_str(), run.tasks[0].state), (RunState::Paused, "the daemon restarted", TaskState::Parked));
    assert_eq!(run.tasks[0].park.as_ref().and_then(|p| p.until), Some(hm("12:00:00")));
    second.continue_run(&id).await.unwrap();
    *clock.lock().unwrap() = hm("12:02:00");
    until(10, "both done on the new engine", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
}
