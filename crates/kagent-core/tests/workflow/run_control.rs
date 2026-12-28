//! Workflows without a planner or an implementer, the limits of runs and workers, stop, pause and continue (moved from main.rs).

use super::*;

#[tokio::test]
async fn the_workflows_without_a_planner_or_an_implementer() {
    let w = wf().await;
    // implement-review: the job is the one task.
    w.model.script("Implement T1: build the thing", vec![say("built")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let run = w.start("implement-review", GOAL).await;
    let run = w.until_state(&run.id, RunState::Done).await;
    assert_eq!((run.tasks.len(), run.tasks[0].id.as_str(), run.tasks[0].state), (1, "T1", TaskState::Done));
    // review-only: a reviewer reads the working tree; its findings are the product.
    w.model.script("Review T1: review the tree", vec![changes("a bug")]);
    let run = w.start("review-only", "review the tree").await;
    let run = w.until_state(&run.id, RunState::Done).await;
    assert_eq!(run.tasks[0].rounds[0].verdict, Some(Verdict::Changes));
    assert!(run.report.contains("a bug"), "{}", run.report);
    // plan-only ends at the approved plan.
    w.model.script("Plan: only a plan", vec![plan(&[("T1", &[], &[])])]);
    let run = w.start("plan-only", "only a plan").await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&run.id, None).unwrap();
    let run = w.until_state(&run.id, RunState::Done).await;
    assert_eq!(run.tasks[0].state, TaskState::Waiting, "the plan is the result");
}

#[tokio::test]
async fn at_most_the_limit_of_runs_is_active_and_a_coder_is_refused() {
    let w = wf().await;
    w.model.script("Plan: one", vec![Step::Hold]);
    w.model.script("Plan: two", vec![Step::Hold]);
    let a = w.start("plan-only", "one").await;
    w.start("plan-only", "two").await;
    let err = w
        .engine
        .start_run(kagent_core::workflow::StartRequest { workflow: "plan-only".into(), project: w.project.to_string_lossy().to_string(), goal: "three".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("2 runs are active already"), "{err}");
    w.engine.stop_run(&a.id).await.unwrap();
    w.start("plan-only", "four").await;
    // A coder profile that does not exist is refused when the definition is read.
    let yaml = "name: coded\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: coder, profile: ghost-edit}\n";
    w.defs.lock().unwrap().insert("coded".into(), yaml.into());
    let err = w
        .engine
        .start_run(kagent_core::workflow::StartRequest { workflow: "coded".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no coding agent profile 'ghost-edit'"), "{err}");
}

#[tokio::test]
async fn workers_of_a_run_never_exceed_the_parallel_limit_and_overlapping_files_wait() {
    let w = wf().await;
    let yaml = include_str!("../../../../workflows/plan-implement-review.yaml").replace("name: plan-implement-review", "name: wide").replace("parallel: 1", "parallel: 2").replace("    gate: owner\n", "").replace("    write_set: required\n", "");
    w.defs.lock().unwrap().insert("wide".into(), yaml);
    let release = Arc::new(Notify::new());
    for t in ["T1", "T2", "T3", "T4"] {
        w.model.script(&format!("Implement {t}: Title {t}"), vec![gate(&release, "ok")]);
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
    // T4 touches the folder T1 works in, so it never runs next to T1.
    w.model.script(PLAN, vec![plan(&[("T1", &[], &["src/a.rs"]), ("T2", &[], &["src/b.rs"]), ("T3", &[], &["docs/c.md"]), ("T4", &[], &["src"])])]);
    let id = w.start("wide", GOAL).await.id;
    until(10, "two implementers running", || w.running_workers(&id) == 2).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(w.running_workers(&id), 2, "never more than parallel: 2");
    assert_eq!(w.run(&id).tasks.iter().filter(|t| t.state == TaskState::Implementing).count(), 2);
    let mut most = 0;
    while w.run(&id).state != RunState::Done {
        most = most.max(w.running_workers(&id));
        release.notify_one();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(most <= 2, "the most that ran at once: {most}");
    let run = w.run(&id);
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Done));
    // T4 overlapped T1 and T2 (src): it started after both ended.
    let started = |t: &str| run.task(t).unwrap().started_at.unwrap();
    let ended = |t: &str| run.task(t).unwrap().ended_at.unwrap();
    assert!(started("T4") >= ended("T1") && started("T4") >= ended("T2"), "T4 waited for the tasks in src");
}

#[tokio::test]
async fn stop_in_each_state_ends_the_run_and_leaves_its_tasks_stopped() {
    // planning
    let w = wf().await;
    w.model.script("Plan: p1", vec![Step::Hold]);
    let id = w.start("plan-only", "p1").await.id;
    until(10, "the planner runs", || w.running_workers(&id) == 1).await;
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.reason.as_str()), (RunState::Stopped, "stopped by the owner"));
    until(10, "the planner is cancelled", || w.running_workers(&id) == 0).await;
    assert!(w.engine.stop_run(&id).await.is_err(), "a run that ended cannot be stopped again");

    // awaiting approval
    let w = wf().await;
    let id = planned(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    let run = w.engine.stop_run(&id).await.unwrap();
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Stopped));
    assert!(w.engine.approve_plan(&id, None).is_err());

    // working: the implementer runs and is cancelled; nothing is recorded afterwards
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let id = planned(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_asked(&id, "Implement T1: Title T1", 1, 1).await;
    let before = w.model.requests();
    let run = w.engine.stop_run(&id).await.unwrap();
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Stopped));
    until(10, "the implementer is cancelled", || w.running_workers(&id) == 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let run = w.run(&id);
    assert_eq!((run.state, run.tasks[0].state), (RunState::Stopped, TaskState::Stopped), "the cancelled worker did not fail the task");
    assert_eq!(w.model.requests(), before, "no worker started after the stop");

    // needs the owner
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[])]).await;
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.tasks[0].state), (RunState::Stopped, TaskState::Stopped));

    // paused
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    until(10, "the implementer runs", || w.running_workers(&id) == 1).await;
    w.engine.pause_run(&id).await.unwrap();
    assert_eq!(w.run(&id).state, RunState::Paused);
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.tasks[0].state), (RunState::Stopped, TaskState::Stopped));
}

#[tokio::test]
async fn pause_and_continue_start_the_interrupted_stage_again_with_a_new_worker() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold, say("report after the pause")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_asked(&id, "Implement T1: Title T1", 1, 1).await;
    let run = w.engine.pause_run(&id).await.unwrap();
    assert_eq!((run.state, run.tasks[0].state), (RunState::Paused, TaskState::Implementing), "the task keeps its state");
    until(10, "the worker is cancelled", || w.running_workers(&id) == 0).await;
    assert!(w.engine.decide(&id, "T1", Decision::Accept).await.is_err(), "a paused run takes no decision");
    w.engine.continue_run(&id).await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks[0].rounds.len(), 1);
    let seen = w.model.of("Implement T1: Title T1");
    assert!(seen[1].users[0].contains("earlier attempt at this task was interrupted"), "{:?}", seen[1].users);
}
