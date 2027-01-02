//! Remote access (remote.md section 10.2): the runs and comparisons a Paired device started stop with it, also when it was revoked while the
//! daemon was down. Those of the window go on.

use kagent_core::audit::remote::{scope, RemoteOrigin, Stay, REVOKED};
use kagent_core::workflow::{CompareState, EngineError, RunState, TaskState};

use super::compare::{repo, req, script_for, sub, until_comparison, ALPHA, BETA};
use super::flow_rig::{fl, tag, BUDGET, WORKER};
use super::restart::restarted;
use super::rig::*;

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() }
}

fn of_the_phone(by: Option<&RemoteOrigin>) -> bool {
    by.is_some_and(|by| by.device == "d_a")
}

#[tokio::test]
async fn a_run_of_the_phone_stops_with_its_workers_and_the_window_s_goes_on() {
    let w = wf().await;
    w.model.script("Implement T1: of the phone", vec![Step::Hold]);
    w.model.script("Implement T1: of the window", vec![Step::Hold]);
    let a = phone();
    let mine = w.start("implement-review", "of the window").await.id;
    let theirs = scope(Some(a.clone()), w.start("implement-review", "of the phone")).await.id;
    for (id, tag) in [(&mine, "Implement T1: of the window"), (&theirs, "Implement T1: of the phone")] {
        w.until_asked(id, tag, 1, 1).await;
    }
    // The worker's turn belongs to the phone, though the driver of the run started it.
    let worker = w.session_of(&theirs, "T1", "implementer");
    assert_eq!(w.store.meta(&worker).await.unwrap().last_turn.unwrap().started_by, Some(a.clone()));

    a.stay.end();
    assert_eq!(w.engine.stop_started_by(&of_the_phone).await, 1);
    let run = w.run(&theirs);
    assert_eq!((run.state, run.reason.as_str(), run.tasks[0].state), (RunState::Stopped, REVOKED, TaskState::Stopped));
    until(10, "its worker is gone", || w.running_workers(&theirs) == 0).await;
    assert_eq!((w.run(&mine).state, w.running_workers(&mine)), (RunState::Working, 1));
    assert_eq!(w.engine.stop_started_by(&of_the_phone).await, 0, "nothing is counted twice");
    // One that is started as the phone goes out does not stay.
    let late = kagent_core::workflow::StartRequest { workflow: "implement-review".into(), project: w.project.to_string_lossy().into(), goal: "late".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None };
    assert!(matches!(scope(Some(a), w.engine.start_run(late)).await, Err(EngineError::Conflict(why)) if why == REVOKED));
    assert!(w.engine.list(None).iter().all(|r| r.id == mine || r.state == RunState::Stopped));
}

#[tokio::test]
async fn after_a_restart_a_run_goes_on_only_for_a_phone_that_is_still_paired() {
    let w = wf().await;
    w.model.script("Plan: of the phone", vec![plan(&[("T1", &[], &[])])]);
    let id = scope(Some(phone()), w.start("plan-implement-review", "of the phone")).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;

    let still = restarted(&w);
    let stay = Stay::default();
    assert_eq!(still.adopt(|device| (device == "d_a").then(|| stay.clone())).await, 0);
    assert_eq!(still.get(&id).unwrap().state, RunState::AwaitingApproval);
    stay.end();
    assert!(still.get(&id).unwrap().started_by.unwrap().stay.is_over(), "the run holds the stay its device has now");

    let out = restarted(&w);
    assert_eq!(out.adopt(|_| None).await, 1);
    assert_eq!(out.get(&id).unwrap().reason, REVOKED);
    assert_eq!(restarted(&w).get(&id).unwrap().state, RunState::Stopped, "and stays so on disk");
}

#[tokio::test]
async fn a_comparison_of_the_phone_is_one_run_and_stops_with_its_candidates() {
    let w = repo().await;
    for model in [ALPHA, BETA] {
        script_for(&w, model, vec![Step::Hold]);
    }
    let a = phone();
    let c = scope(Some(a.clone()), w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)]))).await.unwrap();
    until(10, "both candidates ask", || w.model.of(super::compare::IMPL).len() == 2).await;
    a.stay.end();
    assert_eq!(w.engine.stop_started_by(&of_the_phone).await, 1);
    until_comparison(&w, &c.id, CompareState::Stopped).await;
    let runs = w.engine.list(None);
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|r| r.state == RunState::Stopped && r.reason == REVOKED && of_the_phone(r.started_by.as_ref())), "{runs:?}");
}

#[tokio::test]
async fn after_a_restart_a_run_still_knows_the_phone_that_wrote_into_it_and_whether_it_is_out() {
    let w = wf().await;
    w.model.script("Plan: of the window", vec![plan(&[("T1", &[], &[])])]);
    let id = w.start("plan-implement-review", "of the window").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    scope(Some(phone()), async { w.engine.send_message(&id, "T1", None, "do this instead") }).await.unwrap();

    let out = restarted(&w);
    assert_eq!(out.adopt(|_| None).await, 0, "the run is the window's");
    let run = out.get(&id).unwrap();
    assert_eq!((run.state, run.words.len()), (RunState::AwaitingApproval, 1));
    assert!(of_the_phone(run.words.first()) && run.words[0].stay.is_over());
}

#[tokio::test]
async fn a_revoke_reaches_the_run_a_flow_of_the_phone_started() {
    let f = fl().await;
    f.put(BUDGET, &["id: start, kind: start", "id: sub, kind: workflow, workflow: implement-review, goal: \"{{input.goal}}\"", "id: done, kind: end, result: ok"], &["from: start, to: sub", "from: sub, to: done"]);
    f.w.model.script("Implement T1: build it", vec![Step::Hold]);
    let a = phone();
    let id = scope(Some(a.clone()), f.start()).await.id;
    let sub = || f.w.engine.list(None).into_iter().find(|r| r.parent_run.as_deref() == Some(&id));
    until(10, "the run of the node", || sub().is_some()).await;
    let sub = sub().unwrap();
    assert!(of_the_phone(sub.started_by.as_ref()), "the phone is behind it");
    f.w.until_asked(&sub.id, "Implement T1: build it", 1, 1).await;
    a.stay.end();
    f.w.engine.stop_started_by(&of_the_phone).await;
    for run in [&id, &sub.id] {
        let run = f.w.run(run);
        assert_eq!((run.state, run.reason.as_str()), (RunState::Stopped, REVOKED));
    }
    until(10, "its worker is gone", || f.w.running_workers(&sub.id) == 0).await;
}

#[tokio::test]
async fn a_run_a_flow_started_has_the_devices_that_wrote_into_the_flow() {
    let f = fl().await;
    f.put(BUDGET, &["id: start, kind: start", &format!("id: a, kind: worker, {WORKER}, prompt: one"), "id: sub, kind: workflow, workflow: implement-review, goal: \"{{nodes.a.text}}\"", "id: done, kind: end, result: ok"], &["from: start, to: a", "from: a, to: sub", "from: sub, to: done"]);
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    f.w.model.script(&tag("a"), vec![Step::Gate(release.clone(), kagent_core::model::ModelResponse { text: "what the phone said".into(), ..Default::default() }), say("what the phone said")]);
    f.w.model.script("Implement T1: (see the run)", vec![Step::Hold]);
    let id = f.start().await.id;
    f.w.until_asked(&id, &tag("a"), 1, 1).await;
    let a = phone();
    scope(Some(a.clone()), async { f.w.engine.send_message(&id, "a", None, "do this instead") }).await.unwrap();
    release.notify_one();
    let sub = || f.w.engine.list(None).into_iter().find(|r| r.parent_run.as_deref() == Some(&id));
    until(10, "the run of the node", || sub().is_some()).await;
    let sub = sub().unwrap();
    assert!(sub.started_by.is_none() && of_the_phone(sub.words.first()), "{:?}", sub.words);
    a.stay.end();
    assert!(sub.words[0].stay.is_over(), "it holds the phone's own stay, so what its workers ask for the phone is refused from now on");
    f.w.engine.stop_run(&id).await.unwrap();
}
