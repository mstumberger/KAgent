//! The end of a build (factory.md section 5.4): a build that ended frees its ticket for Plan and Drop, one that has not ended keeps it,
//! and a daemon that starts over an ended run repairs the phase. A fake `claude` in a git repository of a temporary folder.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::workflow::{Engine, Run, RunState, StartRequest};
use serde_json::json;

use super::go::{is_build, Caller, BUILD_WORKFLOW};
use super::tests::{line, rig_with, Rig};
use super::tests_go::{build_rig_engine, build_rig_unfollowed, state};
use super::{store::Entry, Desk, DeskError, Phase};
use crate::tickets::{By, Create, Kind, State};

const PLAN: &str = "## Plan\n1. Add built.txt.\n";

/// The plan run plans; the build run does `build`.
fn tool(r: &Rig, build: &str) {
    r.tool(&format!("if [ \"$3\" = edit ]; then {build}\nelse {}fi", line(json!({"k": "final", "ok": true, "text": PLAN}))));
}

/// The plan run plans; the build run writes a file and answers.
fn tool_builds(r: &Rig) {
    r.tool(&format!("if [ \"$3\" = edit ]; then echo built > built.txt; fi\n{}", line(json!({"k": "final", "ok": true, "text": PLAN}))));
}

/// A ticket planned and given its go: the key and the build's run.
async fn building(r: &Rig) -> (String, String) {
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let view = r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    (t.key, view.build_run.unwrap())
}

async fn run_in(engine: &Arc<Engine>, id: &str, want: RunState) {
    let end = Instant::now() + Duration::from_secs(60);
    while engine.get(id).unwrap().state != want {
        let now = engine.get(id).unwrap();
        assert!(Instant::now() < end && !now.state.is_final(), "{id} never got to {want:?}: {} is {:?} ({}) {:?}", now.workflow, now.state, now.reason, now.tasks.iter().map(|t| (&t.state, &t.error)).collect::<Vec<_>>());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The ticket is free again: the reason and the note say how the build ended, there is no go, and Plan makes round 2.
async fn free_again(r: &Rig, key: &str, says: &str) {
    let e = r.phase(key, Phase::Built).await;
    assert!(e.reason.starts_with(says), "{} does not start with {says}", e.reason);
    assert!(r.notes(key).contains(&e.reason), "{:?}", r.notes(key));
    let view = r.desk.view(key).unwrap();
    assert!(view.can_plan && !view.can_go && view.build_run == e.build_run, "{view:?}");
    let err = r.desk.go(key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap_err();
    assert_eq!(err, DeskError::Conflict(format!("no plan of {key} waits for a go (it is built)")));
    r.plan_says("## Plan\n1. Again.");
    super::http::plan(&r.desk, key).await.unwrap();
    assert_eq!(r.phase(key, Phase::Planned).await.round, 2);
}

#[tokio::test]
async fn a_failed_build_frees_the_ticket_for_a_new_plan() {
    let (r, _engine) = build_rig_engine().await;
    tool(&r, &line(json!({"k": "final", "ok": false, "error": "it broke"})));
    let (key, run) = building(&r).await;
    free_again(&r, &key, &format!("The build ended: run {run} failed")).await;
}

#[tokio::test]
async fn a_build_that_is_done_frees_the_ticket_for_a_new_plan_and_for_drop() {
    let (r, _engine) = build_rig_engine().await;
    tool_builds(&r);
    let (key, run) = building(&r).await;
    free_again(&r, &key, &format!("The build ended: run {run} is done.")).await;
    tool_builds(&r);
    let (other, _) = building(&r).await;
    r.phase(&other, Phase::Built).await;
    assert_eq!(r.desk.drop_ticket(&other).await.unwrap().phase, Phase::Dropped);
    assert_eq!(r.tickets.get(&other).unwrap().state, State::Dropped);
}

#[tokio::test]
async fn a_stopped_build_frees_the_ticket_and_a_paused_one_keeps_it() {
    let (r, engine) = build_rig_engine().await;
    tool(&r, "sleep 30");
    let (key, run) = building(&r).await;
    engine.pause_run(&run).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.desk.entry(&key).phase, Phase::Building, "a paused run has not ended");
    assert!(matches!(super::http::plan(&r.desk, &key).await, Err(DeskError::Conflict(_))));
    assert!(matches!(r.desk.drop_ticket(&key).await, Err(DeskError::Conflict(_))));
    engine.stop_run(&run).await.unwrap();
    free_again(&r, &key, &format!("The build ended: run {run} was stopped: stopped by the owner.")).await;
}

#[tokio::test]
async fn a_parked_build_keeps_the_ticket() {
    let (r, engine) = build_rig_engine().await;
    tool(&r, &line(json!({"k": "final", "ok": false, "limit": "resets at 5pm"})));
    let (key, run) = building(&r).await;
    run_in(&engine, &run, RunState::Parked).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.desk.entry(&key).phase, Phase::Building);
    engine.stop_run(&run).await.unwrap();
    r.phase(&key, Phase::Built).await;
}

/// A desk over the same files as after a restart: a new engine that reads the runs back, and the follow of the builds.
fn restarted(r: &Rig) -> Arc<Desk> {
    let hub = crate::subagents::ProfileHub::new(r.dir.path().join("agents"));
    hub.reload();
    let runs = crate::runs::Runs::start(r.agent.clone(), Default::default(), hub, r.coders.clone(), r.dir.path().join("data/runs"), r.dir.path().join("config/workflows"), 2, true, Arc::new(|p: &str| Some(p.to_string())));
    let desk = Desk::new(r.tickets.clone(), r.agent.clone(), r.settings.clone(), r.dir.path().join("data/desk"));
    desk.attach_engine(runs.engine.clone());
    desk.follow_builds(r.events.subscribe());
    desk
}

#[tokio::test]
async fn a_daemon_that_starts_over_an_ended_build_repairs_the_phase() {
    // The desk of before this fix: it never follows the builds, so its file stays `building`.
    let (r, engine) = build_rig_unfollowed().await;
    tool(&r, "sleep 30");
    let (key, run) = building(&r).await;
    engine.stop_run(&run).await.unwrap();
    assert_eq!(r.desk.entry(&key).phase, Phase::Building);
    let again = restarted(&r);
    let e = r.phase(&key, Phase::Built).await;
    assert!(e.reason.starts_with(&format!("The build ended: run {run} was stopped")), "{}", e.reason);
    assert!(again.view(&key).unwrap().can_plan);
}

#[tokio::test]
async fn a_build_whose_run_cannot_be_read_does_not_hold_its_ticket_for_good() {
    let r = rig_with("ok").await;
    r.settings.write().unwrap().patch(json!({"desk": {"autoPlan": false}})).unwrap();
    let t = r.create(Kind::Project, None);
    r.phase(&t.key, Phase::Waiting).await;
    // The file as an older daemon wrote it: `building`, and no field it did not have.
    let old = json!({"key": t.key, "phase": "building", "round": 1, "buildRun": "run_gone0000", "updatedAt": "2026-12-20T10:00:00Z"});
    std::fs::write(r.dir.path().join(format!("data/desk/{}.json", t.key)), old.to_string()).unwrap();
    let read: Entry = r.desk.entry(&t.key);
    assert_eq!((read.phase, read.build_run.as_deref()), (Phase::Building, Some("run_gone0000")));
    restarted(&r);
    let e = r.phase(&t.key, Phase::Built).await;
    assert_eq!(e.reason, "The build ended: run run_gone0000 cannot be read any more.");
}

/// A run on a ticket, started past the desk: the shipped build's definition under `workflow`, with the record or without it.
async fn run_on_ticket(r: &Rig, engine: &Arc<Engine>, workflow: &str, desk: bool) -> (String, Run) {
    let project = r.project.to_string_lossy().to_string();
    let t = r.tickets.create(Create { project: Some(project.clone()), title: "a build".into(), ..Default::default() }, By::Owner).unwrap();
    let req = StartRequest { workflow: workflow.into(), project, goal: "build it".into(), origin_session: None, ticket: Some(t.key.clone()), models: Default::default(), schedule: None, attended: true, desk, trigger: None, event: None };
    let run = engine.start_run(req).await.unwrap();
    run_in(engine, &run.id, RunState::Done).await;
    (t.key, engine.get(&run.id).unwrap())
}

#[tokio::test]
async fn a_build_is_what_the_run_records_not_what_its_workflow_is_called() {
    let (r, engine) = build_rig_engine().await;
    tool_builds(&r);
    let (_, run) = building(&r).await;
    assert!(engine.get(&run).unwrap().desk, "the go records it");
    run_in(&engine, &run, RunState::Done).await;
    let shipped = include_str!("../../../../../workflows/implement-review-ticket.yaml");
    std::fs::create_dir_all(r.dir.path().join("config/workflows")).unwrap();
    std::fs::write(r.dir.path().join("config/workflows/mine-build.yaml"), shipped.replace("name: implement-review-ticket", "name: mine-build")).unwrap();
    // Recorded: another name, and it still ends in review.
    let (key, recorded) = run_on_ticket(&r, &engine, "mine-build", true).await;
    assert!(is_build(&recorded));
    state(&r, &key, State::InReview).await;
    // Not recorded: an ordinary run of a ticket ends it.
    let (key, plain) = run_on_ticket(&r, &engine, "mine-build", false).await;
    assert!(!is_build(&plain));
    state(&r, &key, State::Done).await;
    // Without the record the single build still counts by its name: an older run file, or a run started by hand.
    let (key, by_name) = run_on_ticket(&r, &engine, BUILD_WORKFLOW, false).await;
    assert!(is_build(&by_name) && !by_name.desk);
    state(&r, &key, State::InReview).await;
}
