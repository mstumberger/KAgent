//! H1 (workflows.md section 14): what the workers of a run used, counted against the run, the task, the worker and the attempt. The
//! scripted model reports usage per answer; a fake coder says what its stream said. No network, no real tool.

use std::sync::Arc;

use kagent_core::agent::children::{ChildRequest, Profile};
use kagent_core::session::SessionOrigin;
use kagent_core::workflow::report;
use kagent_core::workflow::usage::Reported;
use kagent_core::workflow::RunState;
use tokio::sync::Notify;

use super::coder::{coded, Play};
use super::restart::restarted;
use super::rig::*;

const PLAN: &str = "Plan: build the thing";

#[tokio::test]
async fn every_answer_of_a_worker_is_counted_against_its_run_task_worker_and_attempt() {
    let w = wf().await;
    w.model.script(PLAN, vec![with_usage(plan(&[("T1", &[], &[]), ("T2", &["T1"], &[])]), 1000, 100, None)]);
    w.model.script("Implement T1: Title T1", vec![with_usage(say("changed a.rs"), 100, 20, Some(0.01))]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    w.model.script("Implement T2: Title T2", vec![with_usage(say("changed b.rs"), 200, 40, Some(0.02))]);
    w.model.script("Review T2: Title T2", vec![with_usage(pass(), 60, 12, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;

    let t1 = run.task("T1").unwrap();
    assert_eq!((t1.usage.requests, t1.usage.input_tokens, t1.usage.output_tokens), (Some(2), Some(150), Some(30)));
    assert_eq!((t1.usage.cost, t1.usage.unpriced_requests, t1.usage.unreported_requests), (Some(0.01), 1, 0), "the reviewer's answer carried no cost");
    let t2 = run.task("T2").unwrap();
    assert_eq!((t2.usage.requests, t2.usage.input_tokens, t2.usage.output_tokens), (Some(2), Some(260), Some(52)));
    // The run: the planner's answer and every task's.
    assert_eq!((run.usage.requests, run.usage.input_tokens, run.usage.output_tokens), (Some(5), Some(1410), Some(182)));
    assert_eq!((run.planner_usage.requests, run.planner_usage.input_tokens), (Some(1), Some(1000)));
    assert!((run.usage.cost.unwrap() - 0.03).abs() < 1e-9, "{:?}", run.usage.cost);
    // The worker and the attempt hold their share; the attempt of a finished task is closed and keeps it.
    let imp = t1.workers.iter().find(|x| x.role == "implementer").unwrap();
    assert_eq!((imp.usage.requests, imp.usage.input_tokens, imp.usage.cost), (Some(1), Some(100), Some(0.01)));
    assert_eq!(t1.attempts.len(), 1);
    assert_eq!((t1.attempts[0].usage.requests, t1.attempts[0].usage.input_tokens, t1.attempts[0].outcome.as_deref()), (Some(2), Some(150), Some("done")));
    // Wall time: the sum of the workers' (never less than a part of it).
    assert!(run.usage.seconds >= t1.usage.seconds + t2.usage.seconds);
    // The report and `workflow_status` carry the numbers the engine counted.
    assert!(run.report.contains("Usage: 5 requests, 1410 in / 182 out tokens, cost $0.0300 (partial, as reported)"), "{}", run.report);
    assert!(run.report.contains("of which the planner: 1 request, 1000 in / 100 out tokens, cost not reported"), "{}", run.report);
    assert!(run.report.contains("    usage: 2 requests, 150 in / 30 out tokens"), "{}", run.report);
    let status = report::status(&run);
    assert!(status.contains("Usage so far: 5 requests") && status.contains("    usage: 2 requests, 260 in / 52 out tokens"), "{status}");
    // usage.sqlite is the provider's counter: nothing of the run's counting reaches the sessions' own files.
    assert_eq!(w.model.requests(), 5);
}

#[tokio::test]
async fn an_answer_with_no_usage_is_not_reported_and_never_zero() {
    let w = wf().await;
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say("changed a.rs")]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    // The implementer's answer said nothing: its worker has "not reported"; the task has the reviewer's tokens and says one request had none.
    let imp = t.workers.iter().find(|x| x.role == "implementer").unwrap();
    assert_eq!((imp.usage.requests, imp.usage.input_tokens, imp.usage.output_tokens, imp.usage.cost), (Some(1), None, None, None));
    assert!(imp.usage.line().contains("tokens not reported") && imp.usage.line().contains("cost not reported"), "{}", imp.usage.line());
    assert_eq!((t.usage.requests, t.usage.input_tokens, t.usage.unreported_requests), (Some(2), Some(50), 1));
    assert!(t.usage.line().contains("(1 requests without counts)"), "{}", t.usage.line());
    // The planner's too: the run has a request count and no tokens from it.
    assert_eq!((run.planner_usage.requests, run.planner_usage.input_tokens), (Some(1), None));
    let json = serde_json::to_value(&run).unwrap();
    assert!(json["plannerUsage"]["inputTokens"].is_null() && json["plannerUsage"]["requests"] == 1, "{}", json["plannerUsage"]);
}

#[tokio::test]
async fn a_coder_says_what_its_stream_said_and_a_silent_one_says_not_reported() {
    let (w, fake) = coded().await;
    fake.play(Play::ReportUsage(&["a.rs"], "done a", Reported { model: None, requests: Some(5), input_tokens: Some(900), output_tokens: Some(120), cost: Some(0.12) }));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let coder = run.task("T1").unwrap().workers.iter().find(|x| x.role == "implementer").unwrap().clone();
    assert_eq!((coder.usage.requests, coder.usage.input_tokens, coder.usage.output_tokens, coder.usage.cost), (Some(5), Some(900), Some(120), Some(0.12)));
    assert!(coder.usage.line().contains("cost $0.1200 (as reported)"));

    // A tool that reports nothing (Antigravity, or a stream with no counts): not reported, never 0.
    let (w, fake) = coded().await;
    fake.play(Play::Report(&["a.rs"], "done a"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let coder = run.task("T1").unwrap().workers.iter().find(|x| x.role == "implementer").unwrap().clone();
    assert_eq!((coder.usage.requests, coder.usage.input_tokens, coder.usage.output_tokens, coder.usage.cost), (None, None, None, None));
    assert!(coder.usage.line().starts_with("requests not reported, tokens not reported, cost not reported"), "{}", coder.usage.line());
}

#[tokio::test]
async fn numbers_a_coder_tool_made_up_are_refused_and_shown_as_not_reported() {
    let (w, fake) = coded().await;
    fake.play(Play::ReportUsage(&["a.rs"], "done a", Reported { model: None, requests: Some(u64::MAX), input_tokens: Some(u64::MAX), output_tokens: Some(7), cost: Some(f64::NAN) }));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let coder = run.task("T1").unwrap().workers.iter().find(|x| x.role == "implementer").unwrap().clone();
    assert_eq!((coder.usage.requests, coder.usage.input_tokens, coder.usage.output_tokens, coder.usage.cost, coder.usage.refused), (None, None, Some(7), None, 1));
    assert!(coder.usage.line().contains("1 values refused"));
    for (cost, requests) in [(Some(-3.0), Some(1)), (Some(1e12), Some(2)), (Some(f64::INFINITY), Some(1_000_000))] {
        let (w, fake) = coded().await;
        fake.play(Play::ReportUsage(&[], "done", Reported { model: None, requests, input_tokens: None, output_tokens: None, cost }));
        w.model.script("Review T1: build the thing", vec![pass()]);
        let id = w.start("coded", "build the thing").await.id;
        let run = w.until_state(&id, RunState::Done).await;
        let u = &run.task("T1").unwrap().workers.iter().find(|x| x.role == "implementer").unwrap().usage;
        assert_eq!((u.cost, u.refused), (None, 1), "cost {cost:?}");
    }
}

#[tokio::test]
async fn the_numbers_survive_a_restart_and_a_finished_run_keeps_them() {
    let w = wf().await;
    w.model.script(PLAN, vec![with_usage(plan(&[("T1", &[], &[])]), 10, 5, None)]);
    w.model.script("Implement T1: Title T1", vec![with_usage(say("a"), 100, 20, Some(0.5))]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let second = restarted(&w);
    let back = second.get(&id).unwrap();
    assert_eq!(back.usage, run.usage);
    assert_eq!(back.task("T1").unwrap().usage, run.task("T1").unwrap().usage);
    assert_eq!(back.task("T1").unwrap().attempts, run.task("T1").unwrap().attempts);
    assert_eq!((back.usage.requests, back.usage.input_tokens, back.state), (Some(3), Some(160), RunState::Done));
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/run.json"))).unwrap()).unwrap();
    assert_eq!(saved["usage"]["requests"], 3);
    assert_eq!(saved["tasks"][0]["usage"]["inputTokens"], 150);
}

#[tokio::test]
async fn a_session_a_worker_started_counts_toward_the_workers_task() {
    let w = wf().await;
    let release = Arc::new(Notify::new());
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![with_usage(gate(&release, "changed a.rs"), 100, 20, None)]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    w.model.script("Helper H", vec![with_usage(say("found it"), 7, 3, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    // Its request is made (and held): the turn has saved its session before the test changes it below.
    w.until_asked(&id, "Implement T1: Title T1", 1, 1).await;
    until(10, "the implementer's record", || !w.run(&id).tasks[0].workers.is_empty()).await;
    let worker = w.session_of(&id, "T1", "implementer");
    // The depth rule keeps a worker from starting a subagent today; to see the counting, the worker's session is made an ordinary one.
    let mut meta = w.store.meta(&worker).await.unwrap();
    meta.origin = SessionOrigin::Chat;
    w.store.save_meta(&meta).await.unwrap();
    let helper = w.agent.start_child(ChildRequest { parent: worker.clone(), description: "Helper H".into(), prompt: "look around".into(), profile: Profile::builtin("explore").unwrap(), model: None, worker: false, no_digest: false, strong: None }).await.unwrap();
    until(10, "the helper answered", || w.run(&id).tasks[0].usage.requests == Some(1)).await;
    assert_eq!(w.agent.parent_of(&helper.id).as_deref(), Some(worker.as_str()));
    release.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.usage.requests, t.usage.input_tokens, t.usage.output_tokens), (Some(3), Some(157), Some(33)), "implementer, helper and reviewer");
    let imp = t.workers.iter().find(|x| x.role == "implementer").unwrap();
    assert_eq!((imp.usage.requests, imp.usage.input_tokens), (Some(2), Some(107)), "the helper counts toward its worker");
}

#[tokio::test]
async fn a_request_a_worker_makes_outside_its_loop_counts_toward_its_run_task_and_worker() {
    let w = wf().await;
    let release = Arc::new(Notify::new());
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![with_usage(gate(&release, "changed a.rs"), 100, 20, None)]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_asked(&id, "Implement T1: Title T1", 1, 1).await;
    until(10, "the implementer's record", || !w.run(&id).tasks[0].workers.is_empty()).await;
    let worker = w.session_of(&id, "T1", "implementer");
    // What compaction, a title and an image description tell the tap of a worker's session (H1 remainder).
    w.agent.tap_usage(&worker, Reported::answer("fake::summarizer", 300, 40, Some(0.004)));
    w.agent.tap_usage(&worker, Reported::answer("fake::vision", 70, 9, None));
    let run = w.run(&id);
    let t = run.task("T1").unwrap();
    assert_eq!((t.usage.requests, t.usage.input_tokens, t.usage.output_tokens, t.usage.cost), (Some(2), Some(370), Some(49), Some(0.004)));
    assert_eq!((run.usage.requests, run.usage.input_tokens), (Some(3), Some(370)), "the planner's request and the two outside the loop");
    release.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    let imp = t.workers.iter().find(|x| x.role == "implementer").unwrap();
    assert_eq!((run.usage.requests, run.usage.input_tokens), (Some(5), Some(520)), "the answers of the loop and the two outside it");
    assert_eq!((imp.usage.requests, imp.usage.input_tokens), (Some(3), Some(470)));
    assert!(run.report.contains("Usage: 5 requests"), "{}", run.report);
}
