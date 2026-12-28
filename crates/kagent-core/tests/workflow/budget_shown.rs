//! H4 (workflows.md section 17.5 and 17.8): what the run says of its budgets (`workflow_status`, the report, the computed view the page reads),
//! that the other tasks go on while one waits, and that what Telegram and the board call to continue a parked run does not start a task at a budget.

use std::time::Duration;

use kagent_core::workflow::{budget_view, report, EngineConfig, RunState, TaskState};

use super::budget::text;
use super::rig::*;

const TASK: &str = "Implement T1: build the thing";

#[tokio::test]
async fn the_other_tasks_that_have_budget_go_on_while_one_waits() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), text("two", "budget:\n  task: {requests: 2}\n", true, "", 2));
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![call("probe_a"), call("probe_a"), say("never asked")]);
    w.model.script("Implement T2: Title T2", vec![say("T2 done")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("two", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state), (TaskState::Parked, TaskState::Done), "T2 had its own budget and finished");
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 2);
    // The run is not over: T1 waits for the owner, who can still decide.
    assert_eq!((run.parked_until, run.reason.starts_with("waiting for you")), (None, true));
}

#[tokio::test]
async fn status_report_and_view_say_what_the_engine_enforces() {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", "budget:\n  run: {requests: 9}\n  task: {tokens: 300}\n", false, "", 1));
    w.model.script(TASK, vec![with_usage(call("probe_a"), 200, 50, None), with_usage(call("probe_a"), 100, 10, None), say("never asked")]);
    let id = w.start("capped", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    // What `workflow_status` tells the Brain: the numbers of the gate, and what the task waits for.
    let status = report::status(&run);
    assert!(status.contains("    budget: requests not limited, tokens 360 of 300, minutes not limited"), "{status}");
    assert!(status.contains("    waiting for the owner: budget: tokens, used 360 of 300 (60 over the limit)"), "{status}");
    assert!(status.contains("Budget of the run: requests 2 of 9, tokens not limited, minutes not limited"), "{status}");
    assert!(status.contains("Over its limit: task T1, tokens: 360 of 300 (the last answer passed the limit)"), "{status}");
    // The page's view is computed by the same functions: the limits that apply and what is used.
    let v = budget_view::view(&run);
    assert_eq!((v["run"]["limits"]["requests"].clone(), v["run"]["used"]["requests"].clone(), v["tasks"]["T1"]["limits"]["tokens"].clone(), v["tasks"]["T1"]["used"]["tokens"].clone()), (9.into(), 2.into(), 300.into(), 360.into()));
    // A dropped task says where it stopped in the report, with the overshoot.
    w.engine.decide(&id, "T1", kagent_core::workflow::Decision::Drop).await.unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.report.contains("stopped at its budget: 360 of 300 tokens") && run.report.contains("Over its limit: task T1, tokens: 360 of 300"), "{}", run.report);
}

#[tokio::test]
async fn what_telegram_and_the_board_call_to_continue_a_parked_run_does_not_start_a_task_at_a_budget() {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", "budget:\n  task: {requests: 1}\n", false, "", 1));
    w.model.script(TASK, vec![say("done")]);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    assert!(w.engine.continue_run(&id).await.is_err(), "Continue of a parked run skips a task at a budget, so there is nothing to continue");
    assert_eq!((w.run(&id).tasks[0].state, w.model.of(TASK).len()), (TaskState::Parked, 1));
}
