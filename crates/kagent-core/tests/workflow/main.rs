//! The workflow engine on the scripted model (workflows.md section 10): every path of the implement and review loop, the plan
//! and its approval, stop and restart in each state, the parallel limit. `mailbox.rs` has the questions and messages.

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/needs_git.rs"]
mod needs_git;
mod attempts;
mod authority;
mod backtest;
mod backtest_drops;
mod backtest_run;
mod backtest_sources;
mod backtest_stops;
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
mod evalset;
mod findings;
mod flow;
mod flow_each;
mod flow_fence;
mod flow_calls;
mod flow_guard;
mod flow_rig;
mod flow_rules;
mod flow_starts;
mod flow_tool;
mod foreign;
mod ladder;
mod mailbox;
mod park;
mod pins;
mod pins_today;
mod rig;
mod restart;
mod revoke;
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
mod protect;
mod protect_add;
mod protect_tools;
mod protect_ways;
mod plan_repair;
mod prompt_log;
mod run_control;
mod briefs;
mod event;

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
    w.engine.decide(&id, "T1", Decision::MoreRound).await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].rounds.len(), run.tasks[0].extra_rounds, run.tasks[0].accepted), (TaskState::Done, 4, 1, false));
}

#[tokio::test]
async fn after_three_rounds_the_owner_can_accept_as_it_is() {
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[])]).await;
    w.engine.decide(&id, "T1", Decision::Accept).await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[0].accepted && run.tasks[0].state == TaskState::Done);
    assert!(run.report.contains("accepted by the owner"));
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 3, "no fourth round");
}

#[tokio::test]
async fn after_three_rounds_a_dropped_task_blocks_its_dependents() {
    let w = wf().await;
    let id = three_rounds(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    w.engine.decide(&id, "T1", Decision::Drop).await.unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state), (TaskState::Dropped, TaskState::Blocked));
    assert!(run.tasks[1].error.contains("task T1 did not get done"));
    assert_eq!(run.reason, "0 task(s) failed, 1 blocked");
    assert!(w.model.of("Implement T2: Title T2").is_empty(), "a blocked task never starts");
    // A decision needs a task that needs one.
    assert!(w.engine.decide(&id, "T1", Decision::Accept).await.is_err());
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
