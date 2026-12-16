//! The workflow engine on the scripted model (workflows.md section 10): every path of the implement and review loop, the plan
//! and its approval, stop and restart in each state, the parallel limit. `mailbox.rs` has the questions and messages.

#[path = "../common/mod.rs"]
mod common;
mod attempts;
mod budget;
mod budget_owner;
mod budget_shown;
mod budget_warn;
mod stall;
mod checks;
mod checks_gate;
mod checks_run;
mod checks_sandbox;
mod checks_files;
mod class;
mod coder;
mod compare;
mod compare_blind;
mod compare_facts;
mod conflict;
mod findings;
mod foreign;
mod ladder;
mod mailbox;
mod park;
mod pins;
mod pins_today;
mod rig;
mod restart;
mod rule;
mod scorecard;
mod worktree;
mod tools;
mod talk;
mod team;
mod team_join;
mod team_rig;
mod relay;
mod writeset;
mod usage;
mod worker_box;

use std::sync::Arc;

use kagent_core::workflow::{Decision, RunState, TaskEdit, TaskState};
use kagent_core::workflow::model::{Severity, Verdict};
use rig::*;
use tokio::sync::Notify;

const GOAL: &str = "build the thing";
const PLAN: &str = "Plan: build the thing";

/// A workflow run to the point where the plan waits for the owner.
async fn planned(w: &Wf, tasks: &[(&str, &[&str], &[&str])]) -> String {
    w.model.script(PLAN, vec![plan(tasks)]);
    let run = w.start("plan-implement-review", GOAL).await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    run.id
}

#[tokio::test]
async fn a_plan_is_approved_and_every_task_is_done_at_round_one() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("changed a.rs; cargo test passes")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Implement T2: Title T2", vec![say("changed b.rs")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &["a.rs"]), ("T2", &["T1"], &["b.rs"])]).await;

    // Nothing is implemented before the owner approves.
    assert_eq!(w.model.tags(), [PLAN]);
    let run = w.run(&id);
    assert_eq!((run.plan_summary.as_str(), run.tasks.len(), run.tasks[0].state), ("the summary", 2, TaskState::Waiting));
    assert!(w.engine.config().max_runs == 2);
    assert!(w.dir.path().join(format!("runs/{id}/plan.json")).is_file() && w.dir.path().join(format!("runs/{id}/plan.md")).is_file());
    assert!(w.notices().iter().any(|n| n.contains("needs you: the plan is ready")), "the owner is told: {:?}", w.notices());

    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Done && t.rounds.len() == 1 && t.rounds[0].verdict == Some(Verdict::Pass)));
    assert!(run.report.contains("2 of 2 tasks done") && run.report.contains("T1 Title T1: done"), "{}", run.report);
    // The second implementer was told what the first one reported, and who reviews what is known.
    let t2 = w.model.of("Implement T2: Title T2");
    assert!(t2[0].users[0].contains("changed a.rs; cargo test passes") && t2[0].users[0].contains("build the thing"), "{:?}", t2[0].users);
    let review = w.model.of("Review T1: Title T1");
    // The reviewer's brief (agent-loop.md F.2): the implementer's answer in its four parts, `Verified: not stated` in plain sight.
    assert!(review[0].users[0].contains("the implementer's report: Result: changed a.rs; cargo test passes | Verified: not stated | Not verified: not stated") && review[0].users[0].contains("diff of"), "{:?}", review[0].users);
    assert!(review[0].users[0].contains("What done means (each line is checkable):\n- judged: T1 works") && review[0].users[0].contains("What to return:\nYour review as ONE fenced json block"), "{:?}", review[0].users);
    assert!(review[0].system.contains("You are read-only"), "the reviewer is read-only");
    // Four workers plus the planner, each a child of the run's session; T2 started after T1 was reviewed.
    assert_eq!(w.workers(&id).len(), 5);
    assert!(w.updates(&id) >= 8);
    assert!(w.notices().iter().any(|n| n.contains("ended: 2 of 2 tasks done (reviewed or accepted)") && n.contains("Nothing was pushed or merged")), "the end is announced from the records: {:?}", w.notices());
    // The run is stored and the run's session is not in the list of conversations.
    assert!(w.dir.path().join(format!("runs/{id}/run.json")).is_file());
    let all = w.store.list().await.unwrap();
    assert!(kagent_core::session::SessionStore::visible(all, None).is_empty());
}

#[tokio::test]
async fn changes_go_back_to_the_same_implementer_and_only_must_findings_do() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("first report"), fixed("second report", "f1")]);
    w.model.script("Review T1: Title T1", vec![changes("the loop never ends"), pass()]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = &run.tasks[0];
    assert_eq!((t.state, t.rounds.len(), t.round), (TaskState::Done, 2, 2));
    assert_eq!(t.rounds[0].verdict, Some(Verdict::Changes));
    assert_eq!(t.rounds[0].findings.len(), 2);
    let implementer = w.model.of("Implement T1: Title T1");
    assert_eq!(implementer.len(), 2);
    // The same session: its second request holds the whole first exchange, and the findings as the new message.
    assert!(implementer[1].n_messages > implementer[0].n_messages + 1, "{} then {}", implementer[0].n_messages, implementer[1].n_messages);
    let back = implementer[1].users.last().unwrap();
    assert!(back.contains("f1 MUST (a.rs:3): the loop never ends") && !back.contains("a nit"), "only must findings go back: {back}");
    assert_eq!(w.workers(&id).iter().filter(|c| c.title.starts_with("Implement")).count(), 1, "one implementer session");
    assert_eq!(w.workers(&id).iter().filter(|c| c.title.starts_with("Review")).count(), 2, "a new reviewer each round");
    // The should finding is in the report.
    assert!(run.report.contains("a nit") && run.report.contains("Findings to look at later"), "{}", run.report);
    assert_eq!(t.should_findings().len(), 1);
    assert_eq!(t.rounds[0].findings[0].severity, Severity::Must);
}

/// Three rounds of `changes`, the task needs the owner.
async fn three_rounds(w: &Wf, tasks: &[(&str, &[&str], &[&str])]) -> String {
    for (t, _, _) in tasks {
        w.model.script(&format!("Implement {t}: Title {t}"), vec![say("r1"), fixed("r2", "f1"), fixed("r3", "f3"), fixed("r4", "f5")]);
        w.model.script(&format!("Review {t}: Title {t}"), vec![changes("bad 1"), changes("bad 2"), changes("bad 3"), pass()]);
    }
    let id = planned(w, tasks).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_task(&id, tasks[0].0, TaskState::NeedsOwner).await;
    id
}

#[tokio::test]
async fn after_three_rounds_the_owner_can_ask_for_one_more() {
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[])]).await;
    let t = w.task(&id, "T1");
    assert_eq!((t.rounds.len(), t.round), (3, 3));
    assert!(w.notices().iter().any(|n| n.contains("task T1 still has problems after 3 rounds")), "{:?}", w.notices());
    assert_eq!(w.run(&id).state, RunState::Working, "the run waits");
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 3);
    w.engine.decide(&id, "T1", Decision::MoreRound).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].rounds.len(), run.tasks[0].extra_rounds, run.tasks[0].accepted), (TaskState::Done, 4, 1, false));
}

#[tokio::test]
async fn after_three_rounds_the_owner_can_accept_as_it_is() {
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[])]).await;
    w.engine.decide(&id, "T1", Decision::Accept).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[0].accepted && run.tasks[0].state == TaskState::Done);
    assert!(run.report.contains("accepted by the owner"));
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 3, "no fourth round");
}

#[tokio::test]
async fn after_three_rounds_a_dropped_task_blocks_its_dependents() {
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    w.engine.decide(&id, "T1", Decision::Drop).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state), (TaskState::Dropped, TaskState::Blocked));
    assert!(run.tasks[1].error.contains("task T1 did not get done"));
    assert_eq!(run.reason, "0 task(s) failed, 1 blocked");
    assert!(w.model.of("Implement T2: Title T2").is_empty(), "a blocked task never starts");
    // A decision needs a task that needs one.
    assert!(w.engine.decide(&id, "T1", Decision::Accept).is_err());
}

#[tokio::test]
async fn a_worker_that_fails_fails_its_task_and_blocks_what_depends_on_it() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![fail("the model fell over")]);
    w.model.script("Implement T3: Title T3", vec![say("did T3")]);
    w.model.script("Review T3: Title T3", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[]), ("T3", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!(run.tasks[0].state, TaskState::Failed);
    assert!(run.tasks[0].error.contains("the model fell over"), "{}", run.tasks[0].error);
    assert_eq!((run.tasks[1].state, run.tasks[2].state), (TaskState::Blocked, TaskState::Done), "the other task went on");
    assert_eq!(run.reason, "1 task(s) failed, 1 blocked");
}

#[tokio::test]
async fn a_reviewer_cannot_change_anything_and_an_implementer_can() {
    let w = wf().await;
    let hold = Arc::new(Notify::new());
    w.model.script("Implement T1: Title T1", vec![say("done")]);
    w.model.script("Review T1: Title T1", vec![gate(&hold, "x")]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_task(&id, "T1", TaskState::InReview).await;
    until(10, "the reviewer's request", || !w.model.of("Review T1: Title T1").is_empty()).await;
    let reviewer = w.session_of(&id, "T1", "reviewer");
    let call = kagent_core::protocol::ToolCall { id: "c".into(), name: "probe_c".into(), input: serde_json::json!({}) };
    let (msg, status) = w.agent.execute_call(&reviewer, "t", &call, &tokio_util::sync::CancellationToken::new(), kagent_core::tool::PrivilegeMethod::None).await;
    assert!(msg.content.contains("read-only") && status != kagent_core::protocol::ToolCallStatus::Ok, "{}", msg.content);
    let implementer = w.session_of(&id, "T1", "implementer");
    let (msg, _) = w.agent.execute_call(&implementer, "t", &call, &tokio_util::sync::CancellationToken::new(), kagent_core::tool::PrivilegeMethod::None).await;
    assert!(msg.content.contains("probe_c done"), "{}", msg.content);
    hold.notify_one();
}

#[tokio::test]
async fn a_malformed_plan_is_sent_back_once_to_the_same_planner() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("I would do it in steps."), plan(&[("T1", &[], &[])])]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert_eq!(run.tasks.len(), 1);
    let seen = w.model.of(PLAN);
    assert_eq!(seen.len(), 2);
    assert!(seen[1].users.last().unwrap().contains("no JSON object") && seen[1].users.last().unwrap().contains("Fix every problem above"), "{:?}", seen[1].users);
    assert_eq!(w.workers(&run.id).len(), 1, "the same planner session");
    // The first request is free and has tools; the repair pass is held to the plan's schema and declares none.
    assert!(seen[0].schema.is_none() && !seen[0].tools.is_empty(), "{:?}", seen[0]);
    assert_eq!(seen[1].schema, Some(kagent_core::workflow::plan::schema()));
    assert!(seen[1].tools.is_empty(), "{:?}", seen[1].tools);
}

#[tokio::test]
async fn a_plan_with_a_trailing_sentence_needs_no_repair() {
    let w = wf().await;
    let Step::Say(r) = plan(&[("T1", &[], &[])]) else { unreachable!() };
    w.model.script(PLAN, vec![say(&format!("{}\nHope this helps!", r.text))]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert_eq!((run.tasks.len(), w.model.of(PLAN).len()), (1, 1), "one request, no repair");
}

#[tokio::test]
async fn a_later_turn_of_the_planner_is_free_again_after_the_repair() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("no plan"), plan(&[("T1", &[], &[])]), plan(&[("T2", &[], &[])])]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    w.engine.reject_plan(&run.id, "make it T2").unwrap();
    until(10, "the second plan", || w.model.of(PLAN).len() == 3).await;
    let seen = w.model.of(PLAN);
    assert!(seen[2].schema.is_none() && !seen[2].tools.is_empty(), "free again: {:?}", seen[2]);
}

#[tokio::test]
async fn a_plan_that_is_malformed_twice_fails_the_run() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("no plan"), say("```json\n{\"summary\":\"s\",\"tasks\":[{\"id\":\"a\",\"title\":\"t\",\"done_when\":[\"x\"],\"depends_on\":[\"zz\"]}]}\n```")]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::Failed).await;
    assert_eq!(run.reason, "the planner did not return a valid plan: tasks[0].depends_on: no task `zz`");
    assert_eq!(w.model.of(PLAN).len(), 2, "sent back once, not twice");
}

#[tokio::test]
async fn a_rejected_plan_goes_back_with_the_reason_and_three_rejections_stop_the_run() {
    let w = wf().await;
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])]), plan(&[("T1", &[], &[]), ("T2", &[], &[])]), plan(&[("T9", &[], &[])])]);
    let id = w.start("plan-only", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    assert!(w.engine.reject_plan(&id, "  ").is_err(), "a reason is needed");
    w.engine.reject_plan(&id, "split it in two").unwrap();
    until(10, "the second plan", || w.run(&id).state == RunState::AwaitingApproval && w.run(&id).tasks.len() == 2).await;
    assert!(w.model.of(PLAN)[1].users.last().unwrap().contains("The owner rejected your plan: split it in two"));
    assert_eq!(w.workers(&id).len(), 1, "the same planner session");
    w.engine.reject_plan(&id, "no").unwrap();
    until(10, "the third plan", || w.run(&id).state == RunState::AwaitingApproval && w.run(&id).tasks.len() == 1 && w.run(&id).tasks[0].id == "T9").await;
    w.engine.reject_plan(&id, "still no").unwrap();
    let run = w.until_state(&id, RunState::Stopped).await;
    assert_eq!(run.reason, "plan rejected 3 times");
}

#[tokio::test]
async fn the_owner_edits_the_plan_before_approving() {
    let w = wf().await;
    w.model.script("Implement T2: Renamed", vec![say("ok")]);
    w.model.script("Review T2: Renamed", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &[]), ("T2", &[], &[])]).await;
    assert!(w.engine.approve_plan(&id, Some(vec![TaskEdit { id: "T9".into(), title: None, class: None, assignee: None }])).is_err());
    w.engine.approve_plan(&id, Some(vec![TaskEdit { id: "T2".into(), title: Some("Renamed".into()), class: None, assignee: None }])).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks.len(), 1);
    assert_eq!(run.tasks[0].title, "Renamed");
    let saved: kagent_core::workflow::model::PlanDoc = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/plan.json"))).unwrap()).unwrap();
    assert_eq!(saved.tasks.len(), 1, "the edited plan is the one stored");
}

#[tokio::test]
async fn a_malformed_verdict_is_sent_back_once_and_a_second_one_fails_the_task() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("done")]);
    w.model.script("Review T1: Title T1", vec![say("fine I guess"), pass()]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;
    assert!(w.model.of("Review T1: Title T1")[1].users.last().unwrap().contains("Your review could not be used"));

    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("done")]);
    w.model.script("Review T1: Title T1", vec![say("no"), say("```json\n{\"verdict\":\"pass\",\"findings\":[]}\n```")]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.tasks[0].error.starts_with("the reviewer did not return a valid review"), "{}", run.tasks[0].error);
}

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
        .start_run(kagent_core::workflow::StartRequest { workflow: "plan-only".into(), project: w.project.to_string_lossy().to_string(), goal: "three".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true })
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
        .start_run(kagent_core::workflow::StartRequest { workflow: "coded".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true })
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
    assert!(w.engine.decide(&id, "T1", Decision::Accept).is_err(), "a paused run takes no decision");
    w.engine.continue_run(&id).await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks[0].rounds.len(), 1);
    let seen = w.model.of("Implement T1: Title T1");
    assert!(seen[1].users[0].contains("earlier attempt at this task was interrupted"), "{:?}", seen[1].users);
}

/// agent-loop.md F.2: the planner, the implementer and the reviewer are briefed with the template, and what the implementer
/// returns reaches the reviewer in four parts, `Verified: not stated` where it left one out.
#[tokio::test]
async fn the_three_roles_are_briefed_with_the_template_and_the_answer_is_read_in_its_parts() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("Result: changed a.rs\nVerified: cargo test, 12 passed\nNot verified: the UI\nOpen questions: none")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Implement T2: Title T2", vec![say("changed b.rs")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &["a.rs"]), ("T2", &["T1"], &["b.rs"])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;

    // The planner: the goal, the project, what done means (the plan block), what to return (the plan's form), no edits.
    let planner = &w.model.of(PLAN)[0].users[0];
    for part in ["Goal: Split this job into tasks", "What is already known:\n- the project folder is", "What done means (each line is checkable):\n- your last message holds the plan as ONE fenced json block", "What to return:\nThe plan as ONE fenced json block", "- you change nothing: read the project, do not edit it"] {
        assert!(planner.contains(part), "`{part}` in the planner's brief: {planner}");
    }
    // The implementer: the task, the done-when lines of the plan, the files, the dependencies with their source, the fixed four parts.
    let t2 = &w.model.of("Implement T2: Title T2")[0].users[0];
    for part in ["Goal: Your task T2: Title T2", "What is already known:", "(source: a task this one depends on)", "you are expected to touch: b.rs (source: the plan)", "What done means (each line is checkable):\n- T2 works", "Constraints (what must not be touched, what needs the owner):\n- change only what this task needs", "End your final answer with these four parts", "Budget: the limits of your profile."] {
        assert!(t2.contains(part), "`{part}` in the implementer's brief: {t2}");
    }
    // The first implementer's four parts are what the next one is told (T2 depends on T1) and what T1's reviewer reads.
    assert!(t2.contains("Result: changed a.rs | Verified: cargo test, 12 passed") || t2.contains("changed a.rs"), "{t2}");
    let r1 = &w.model.of("Review T1: Title T1")[0].users[0];
    assert!(r1.contains("the implementer's report: Result: changed a.rs | Verified: cargo test, 12 passed | Not verified: the UI | Open questions: none"), "{r1}");
    // T2's implementer said nothing of what it verified: the reviewer sees `not stated`.
    let r2 = &w.model.of("Review T2: Title T2")[0].users[0];
    assert!(r2.contains("Result: changed b.rs | Verified: not stated"), "{r2}");
}

/// A task with no `done_when` line cannot be briefed: the worker fails with the words of the refusal (the plan check makes it unreachable).
#[test]
fn an_implementer_brief_without_what_done_means_is_refused_with_what_is_missing() {
    use kagent_core::workflow::model::Task;
    let task: Task = serde_json::from_value(serde_json::json!({"id": "T1", "title": "t", "state": "waiting", "done_when": []})).unwrap();
    let err = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &Default::default()).unwrap_err();
    assert!(err.starts_with("not done: the brief lacks what done means (`done_when`)."), "{err}");
}

/// The run's limits reach the worker's brief in the engine's own unit (workflows.md section 17.10): requests and minutes, not "tool calls".
#[test]
fn an_implementer_brief_states_the_task_budget_in_requests_and_minutes() {
    use kagent_core::workflow::budget::Limits;
    use kagent_core::workflow::model::Task;
    let task: Task = serde_json::from_value(serde_json::json!({"id": "T1", "title": "t", "state": "waiting", "doneWhen": ["it works"]})).unwrap();
    let limits = Limits { requests: Some(40), tokens: None, minutes: Some(20) };
    let text = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &limits).unwrap();
    assert!(text.contains("Budget: at most 40 model requests, about 20 minutes."), "{text}");
    let none = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &Limits::default()).unwrap();
    assert!(none.contains("Budget: the limits of your profile."), "{none}");
}
