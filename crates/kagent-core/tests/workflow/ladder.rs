//! OH-5 (workflows.md sections 27.7 and 27.8): what a task reached is recorded from facts, and the texts about a run use no word above it.

use serde_json::json;

use kagent_core::workflow::ladder::{self, Rung};
use kagent_core::workflow::RunState;

use super::rig::*;

const IMPL: &str = "Implement T1: build the thing";
const REVIEW: &str = "Review T1: build the thing";
const GOAL: &str = "build the thing";

#[tokio::test]
async fn a_worker_that_says_tests_pass_with_no_test_command_is_edited_only_and_the_report_says_tests_not_run() {
    let w = wf().await;
    w.model.script(IMPL, vec![Step::Say(tool("write_file", json!({"path": "a.txt", "content": "x"}))), say("Changed a.txt; cargo test passes, all green.")]);
    w.model.script(REVIEW, vec![pass()]);
    let run = w.start("implement-review", GOAL).await;
    let run = w.until_state(&run.id, RunState::Done).await;
    let l = ladder::of(&run, &run.tasks[0]);
    assert_eq!((l.rung, l.checks.len(), l.commit.is_none()), (Rung::Edited, 0, true), "{l:?}");
    assert!(run.report.contains("- T1 build the thing: done (reviewed); recorded: edited (1 file), not committed, tests not run; not pushed"), "{}", run.report);
    assert!(run.report.contains("the worker's report says it tested; no test ran in its tool log"), "{}", run.report);
    assert!(run.report.starts_with(&format!("Run {} of implement-review. Outcome: 1 of 1 tasks done (reviewed or accepted); 1 edited and not committed; tests not run. Nothing was pushed or merged.", run.id)), "{}", run.report);
    // No text the engine wrote says tested or shipped.
    let notice = w.notices().into_iter().find(|n| n.contains("ended:")).unwrap();
    assert!(notice.contains("tests not run") && !notice.contains("tests pass") && !notice.contains("shipped"), "{notice}");
}

#[tokio::test]
async fn a_test_command_in_the_workers_tool_log_is_recorded_with_its_exit() {
    let w = wf().await;
    w.model.script(IMPL, vec![Step::Say(tool("write_file", json!({"path": "a.txt", "content": "x"}))), Step::Say(tool("shell", json!({"command": "cargo test -p thing"}))), say("Changed a.txt.")]);
    w.model.script(REVIEW, vec![pass()]);
    let run = w.start("implement-review", GOAL).await;
    let run = w.until_state(&run.id, RunState::Done).await;
    let t = &run.tasks[0];
    assert_eq!(t.rounds[0].ran.iter().map(|r| (r.command.as_str(), r.passed)).collect::<Vec<_>>(), [("cargo test -p thing", true)]);
    let l = ladder::of(&run, t);
    assert_eq!((l.rung, l.checks[0].by), (Rung::Checked, "worker"));
    assert!(run.report.contains("recorded: edited (1 file) and checked, not committed, tests pass (cargo test -p thing passed); not pushed"), "{}", run.report);
    // The status the Brain reads says the same.
    assert!(kagent_core::workflow::report::status(&run).contains("tests pass (cargo test -p thing passed)"));
}

#[tokio::test]
async fn a_run_of_ten_tasks_tells_the_owner_one_outcome_and_its_questions() {
    let w = wf().await;
    let ids: Vec<String> = (1..=10).map(|n| format!("T{n}")).collect();
    let tasks: Vec<(&str, &[&str], &[&str])> = ids.iter().map(|id| (id.as_str(), &[] as &[&str], &[] as &[&str])).collect();
    w.model.script("Plan: ten small things", vec![plan(&tasks)]);
    for id in &ids {
        w.model.script(&format!("Implement {id}: Title {id}"), vec![say("changed it")]);
        w.model.script(&format!("Review {id}: Title {id}"), vec![pass()]);
    }
    let run = w.start("plan-implement-review", "ten small things").await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&run.id, None).unwrap();
    w.until_state(&run.id, RunState::Done).await;
    let notices = w.notices();
    let ended: Vec<&String> = notices.iter().filter(|n| n.contains("ended:")).collect();
    let others: Vec<&String> = notices.iter().filter(|n| !n.contains("ended:")).collect();
    assert_eq!(ended.len(), 1, "{notices:?}");
    assert!(ended[0].contains("10 of 10 tasks done (reviewed or accepted)"), "{}", ended[0]);
    // Besides the outcome only what asked the owner: the plan that waited for his approval. No task, round or review made one.
    assert!(others.iter().all(|n| n.contains("needs you")), "{others:?}");
    assert!(others.len() <= 1, "{others:?}");
}
