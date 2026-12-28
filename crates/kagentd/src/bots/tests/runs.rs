//! Runs on Telegram (bots.md section 12, T3): the wizard, the live message and what asks the owner, through the polling
//! task with the fake Telegram and a scripted engine.

use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{RunState, TaskState};

use super::*;
use crate::bots::fakes::{data, last_data};
use crate::bots::runs_api::RunView;
use crate::bots::runs_tg::fixtures::{question, run, task};
use crate::bots::runs_tg::EDIT_GAP;

fn updated(r: &Rig, id: &str) {
    let view = r.agent.flows.runs.lock().unwrap().iter().find(|v| v.id == id).cloned().unwrap();
    r.events.send(AgentEvent::RunUpdated { run_id: id.into(), project: view.project.clone(), state: view.state.word().into(), done: view.done(), total: view.tasks.len() }).unwrap();
}

fn add(r: &Rig, run: RunView) {
    r.agent.flows.runs.lock().unwrap().insert(0, run);
}

fn two_tasks() -> Vec<crate::bots::runs_api::TaskView> {
    vec![task("M.1", "Service core", TaskState::Implementing, 1), task("M.2", "Plot", TaskState::Waiting, 0)]
}

/// How many messages (not edits) show text that starts with `start`.
fn messages(r: &Rig, start: &str) -> usize {
    r.api.sent().iter().filter(|s| s.edit.is_none() && s.text.starts_with(start)).count()
}

async fn live(r: &Rig) -> i64 {
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> ")).await, "{:?}", r.api.sent());
    r.api.sent().iter().rev().find(|s| s.edit.is_none() && s.text.starts_with("> ")).map(|s| s.id).unwrap()
}

/// The id of the message that carries the last keyboard with a button `label`.
fn under(r: &Rig, label: &str) -> i64 {
    r.api.sent().iter().rev().find(|s| s.keyboard.as_ref().is_some_and(|k| data(k, label).is_some())).map(|s| s.id).unwrap_or_else(|| panic!("no keyboard with {label}"))
}

/// The id of the last message (not edit) that shows `text`.
fn id_of(r: &Rig, text: &str) -> i64 {
    r.api.sent().iter().rev().find(|s| s.edit.is_none() && s.text == text).map(|s| s.id).unwrap_or_else(|| panic!("no message {text:?}: {:?}", r.api.texts()))
}

#[tokio::test]
async fn a_run_is_started_from_buttons_and_the_goal_as_the_next_message() {
    let r = rig().await.paired(json!({})).await;
    *r.agent.flows.workflows.lock().unwrap() = vec![("plan-implement-review".into(), "A strong model plans.".into()), ("plan-only".into(), "Ends at the plan.".into())];
    *r.agent.flows.projects.lock().unwrap() = vec!["/home/u/alpha".into(), "/home/u/beta".into()];
    r.api.update(text(2, 42, "/run"));
    assert!(r.api.until(|s| s.text.starts_with("Pick a workflow:\nplan-implement-review: A strong model plans.")).await, "{:?}", r.api.sent());
    r.api.update(press(3, 42, under(&r, "plan-implement-review"), &last_data(&r.api, "plan-implement-review").unwrap()));
    assert!(r.api.until(|s| s.edit.is_some() && s.text.starts_with("plan-implement-review: pick the project")).await);
    let page = r.api.sent().last().cloned().unwrap();
    assert_eq!(page.keyboard.as_ref().unwrap().0.iter().flatten().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["alpha", "beta", "Cancel"]);
    r.api.update(press(4, 42, page.edit.unwrap(), &data(page.keyboard.as_ref().unwrap(), "beta").unwrap()));
    assert!(r.api.until(|s| s.text.starts_with("plan-implement-review in beta.\nSend the goal as your next message.")).await);
    // The goal is the next message: not a turn.
    r.api.update(text(5, 42, "Add a health endpoint"));
    assert!(r.api.until(|s| s.text == "Start plan-implement-review in beta?\n\nGoal: Add a health endpoint").await, "{:?}", r.api.sent());
    assert!(r.agent.sends().is_empty(), "the goal is no message for the agent");
    assert!(r.agent.flows.calls().is_empty(), "nothing started before Start");
    r.api.update(press(6, 42, under(&r, "Start"), &last_data(&r.api, "Start").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["start plan-implement-review /home/u/beta Add a health endpoint"]).await);
    // The live message of the run, with its buttons, and the summary message says it started.
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> Add a health endpoint  -  planning  -  0/0")).await, "{:?}", r.api.sent());
    for label in ["Pause", "Stop", "Details"] {
        assert!(last_data(&r.api, label).is_some(), "{label}");
    }
    assert!(r.api.until(|s| s.text.starts_with("Started plan-implement-review in beta: Add a health endpoint")).await);
    // Pressing Start again does not start a second run.
    r.api.update(press(7, 42, under(&r, "Start"), &last_data(&r.api, "Start").unwrap()));
    r.settle().await;
    assert_eq!(r.agent.flows.calls().len(), 1);
}

#[tokio::test]
async fn cancel_leaves_the_goal_and_the_next_message_is_a_message_again() {
    let r = rig().await.paired(json!({})).await;
    *r.agent.flows.workflows.lock().unwrap() = vec![("plan-only".into(), "x".into())];
    *r.agent.flows.projects.lock().unwrap() = vec!["/home/u/alpha".into()];
    r.api.update(text(2, 42, "/run"));
    assert!(r.api.until(|s| s.text.starts_with("Pick a workflow")).await);
    r.api.update(press(3, 42, under(&r, "plan-only"), &last_data(&r.api, "plan-only").unwrap()));
    assert!(r.api.until(|s| s.text.contains("pick the project")).await);
    r.api.update(press(4, 42, under(&r, "alpha"), &last_data(&r.api, "alpha").unwrap()));
    assert!(r.api.until(|s| s.text.contains("Send the goal as your next message")).await);
    r.api.update(text(5, 42, "/cancel"));
    assert!(r.api.until(|s| s.text == "Cancelled: no run was started.").await);
    r.agent.ends_with(TurnStatus::Completed, "hi");
    r.api.update(text(6, 42, "hello"));
    assert!(r.api.until(|s| s.text == "hi").await);
    assert!(r.agent.flows.calls().is_empty());
    r.api.update(text(7, 42, "/cancel"));
    assert!(r.api.until(|s| s.text == "Nothing is waiting for an answer.").await);
}

#[tokio::test]
async fn the_live_message_is_edited_as_tasks_move_at_most_every_three_seconds_and_a_burst_is_one_edit() {
    let r = rig().await.paired(json!({})).await;
    add(&r, run("run_1", RunState::Working, two_tasks()));
    updated(&r, "run_1");
    let message = live(&r).await;
    assert!(last_data(&r.api, "Pause").is_some());
    let edits = |r: &Rig| r.api.sent().iter().filter(|s| s.edit == Some(message)).count();
    assert_eq!(edits(&r), 0);
    // The same state again: nothing is sent.
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!((edits(&r), r.clock.sleeps().len()), (0, 0), "an event that changes nothing is no edit");

    // A burst while the edit waits for its turn: one edit, with the newest state.
    r.clock.hold(true);
    r.agent.flows.edit("run_1", |v| v.tasks[0].state = TaskState::InReview);
    updated(&r, "run_1");
    assert!(eventually(|| !r.clock.sleeps().is_empty()).await, "the edit waits for its turn");
    assert_eq!(r.clock.sleeps(), [EDIT_GAP], "three seconds since the last edit");
    r.agent.flows.edit("run_1", |v| v.tasks[0].state = TaskState::Done);
    updated(&r, "run_1");
    r.agent.flows.edit("run_1", |v| v.tasks[1].state = TaskState::Implementing);
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(edits(&r), 0, "nothing goes before its turn");
    r.clock.release();
    assert!(r.api.until(|s| s.edit == Some(message) && s.text.contains("[x] M.1 Service core\n[~] M.2 Plot  -  working, round 1")).await, "{:?}", r.api.sent());
    r.settle().await;
    assert_eq!(edits(&r), 1, "the burst became one edit with the newest state: {:?}", r.api.sent());
    // The buttons are the same ones: nothing was made again.
    let kept = last_data(&r.api, "Pause").unwrap();
    assert!(r.api.sent().iter().filter(|s| s.edit == Some(message)).all(|s| s.keyboard.as_ref().and_then(|k| data(k, "Pause")) == Some(kept.clone()) || s.keyboard.is_none()));
}

#[tokio::test]
async fn pause_continue_details_and_stop_that_asks_first() {
    let r = rig().await.paired(json!({})).await;
    let mut t = task("M.1", "Service core", TaskState::Implementing, 1);
    t.report = "Wrote the service. Password hunter2 was in the env.".into();
    add(&r, run("run_1", RunState::Working, vec![t]));
    updated(&r, "run_1");
    let message = live(&r).await;
    r.api.update(press(2, 42, message, &last_data(&r.api, "Pause").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["pause run_1"]).await);
    assert!(r.api.until(|s| s.edit == Some(message) && s.text.contains("paused") && s.keyboard.as_ref().is_some_and(|k| data(k, "Continue").is_some())).await, "{:?}", r.api.sent());
    // Details: the report of the working task, with the secret taken out.
    r.api.update(press(3, 42, message, &last_data(&r.api, "Details").unwrap()));
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("Task M.1 Service core") && s.text.contains("Password <redacted> was in the env.")).await, "{:?}", r.api.sent());
    // The buttons of the live message were used up by the press, and made again at once.
    r.api.update(press(4, 42, message, &last_data(&r.api, "Continue").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["pause run_1", "continue run_1"]).await);
    // Stop asks first.
    assert!(r.api.until(|s| s.edit == Some(message) && s.keyboard.as_ref().is_some_and(|k| data(k, "Pause").is_some())).await);
    r.api.update(press(5, 42, message, &last_data(&r.api, "Stop").unwrap()));
    assert!(r.api.until(|s| s.text.starts_with("Stop the run \"Set up agent skill\"?") && s.keyboard.is_some()).await);
    assert_eq!(r.agent.flows.calls().len(), 2, "nothing is stopped yet");
    let ask = r.api.sent().iter().rev().find(|s| s.text.starts_with("Stop the run")).map(|s| s.id).unwrap();
    r.api.update(press(6, 42, ask, &last_data(&r.api, "Cancel").unwrap()));
    assert!(r.api.until(|s| s.text == "Cancelled.").await);
    assert_eq!(r.agent.flows.calls().len(), 2);
    r.api.update(press(7, 42, message, &last_data(&r.api, "Stop").unwrap()));
    assert!(eventually(|| messages(&r, "Stop the run") == 2).await);
    r.api.update(press(8, 42, r.api.sent().iter().rev().find(|s| s.text.starts_with("Stop the run")).map(|s| s.id).unwrap(), &last_data(&r.api, "Stop run").unwrap()));
    assert!(eventually(|| r.agent.flows.calls().last().map(String::as_str) == Some("stop run_1")).await);
    assert!(r.api.until(|s| s.text == "Stopping the run.").await);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("Run Set up agent skill: stopped (stopped by the owner)")).await, "{:?}", r.api.sent());
}

#[tokio::test]
async fn the_plan_is_asked_once_and_approve_changes_and_stop_do_what_the_board_does() {
    let r = rig().await.paired(json!({})).await;
    let mut v = run("run_1", RunState::AwaitingApproval, two_tasks());
    v.plan_summary = "Two steps.".into();
    add(&r, v);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.text.starts_with("Plan to approve:") && s.keyboard.is_some()).await, "{:?}", r.api.sent());
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(messages(&r, "Plan to approve:"), 1, "told once");
    let plan_id = r.api.sent().iter().find(|s| s.text.starts_with("Plan to approve:")).map(|s| s.id).unwrap();
    let kb = r.api.sent().iter().rev().find(|s| s.text.starts_with("Plan to approve:")).unwrap().keyboard.clone().unwrap();
    assert_eq!(kb.0[0].iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Approve", "Changes", "Stop"]);
    let (approve, changes) = (data(&kb, "Approve").unwrap(), data(&kb, "Changes").unwrap());

    // Changes: the next message is the reason, and the planner gets it.
    r.api.update(press(3, 42, plan_id, &changes));
    assert!(r.api.until(|s| s.text.ends_with("Send what should change as your next message. /cancel leaves.")).await, "{:?}", r.api.sent());
    r.api.update(text(4, 42, "Use SQLite, not Postgres"));
    assert!(eventually(|| r.agent.flows.calls() == ["reject run_1 Use SQLite, not Postgres"]).await, "{:?}", r.agent.flows.calls());
    assert!(r.agent.sends().is_empty(), "the reason is no message for the agent");
    // The button of the old message is used up: Approve does nothing.
    r.api.update(press(5, 42, plan_id, &approve));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|(_, t)| t.as_deref() == Some("This button has expired."))).await);
    assert_eq!(r.agent.flows.calls().len(), 1);

    // A new plan after the rejection is a new message; Approve approves it.
    r.agent.flows.edit("run_1", |v| v.state = RunState::AwaitingApproval);
    updated(&r, "run_1");
    assert!(eventually(|| messages(&r, "Plan to approve:") == 2).await, "{:?}", r.api.sent());
    let again = r.api.sent().iter().rev().find(|s| s.text.starts_with("Plan to approve:")).unwrap().clone();
    let id = again.id;
    r.api.update(press(6, 42, id, &data(again.keyboard.as_ref().unwrap(), "Approve").unwrap()));
    assert!(eventually(|| r.agent.flows.calls().last().map(String::as_str) == Some("approve run_1")).await);
    assert!(r.api.until(|s| s.edit == Some(id) && s.text.ends_with("Approved from Telegram.") && s.keyboard.is_none()).await, "{:?}", r.api.sent());
}

#[tokio::test]
async fn a_plan_approved_on_the_board_is_marked_handled_in_the_chat() {
    let r = rig().await.paired(json!({})).await;
    add(&r, run("run_1", RunState::AwaitingApproval, two_tasks()));
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.text.starts_with("Plan to approve:")).await);
    r.agent.flows.edit("run_1", |v| v.state = RunState::Working);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit.is_some() && s.text.starts_with("Plan to approve:") && s.text.ends_with("Handled.") && s.keyboard.is_none()).await, "{:?}", r.api.sent());
}

#[tokio::test]
async fn a_workers_question_is_answered_by_a_button_or_by_a_reply_and_only_while_it_is_open() {
    let r = rig().await.paired(json!({})).await;
    let mut v = run("run_1", RunState::Working, two_tasks());
    v.questions = vec![question("q1", &["Postgres", "SQLite"], QuestionState::Open), question("q2", &[], QuestionState::Open)];
    add(&r, v);
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.text.starts_with("> ")).await);
    // Not escalated: the Brain may answer; the owner is not asked yet.
    r.settle().await;
    assert_eq!(messages(&r, "Run Set up agent skill: the worker"), 0);
    r.agent.flows.edit("run_1", |v| v.questions.iter_mut().for_each(|q| q.state = QuestionState::Escalated));
    updated(&r, "run_1");
    assert!(eventually(|| messages(&r, "Run Set up agent skill: the worker of task M.2 asks:") == 2).await, "{:?}", r.api.sent());
    let asks: Vec<_> = r.api.sent().into_iter().filter(|s| s.text.contains("asks:")).collect();
    let with_options = asks.iter().find(|s| s.keyboard.is_some()).cloned().unwrap();
    let without = asks.iter().find(|s| s.keyboard.is_none() || s.keyboard.as_ref().is_some_and(|k| k.0.is_empty())).cloned().unwrap();
    assert!(with_options.text.contains("Pick an option, or reply") && without.text.ends_with("Reply to this message with your answer."));
    let (id_options, id_plain) = (with_options.id, without.id);
    // A plain message is a turn, not an answer.
    r.agent.ends_with(TurnStatus::Completed, "ok");
    r.api.update(text(2, 42, "what is going on?"));
    assert!(r.api.until(|s| s.text == "ok").await);
    assert_eq!(r.agent.flows.calls().len(), 0);
    // A button.
    r.api.update(press(3, 42, id_options, &data(with_options.keyboard.as_ref().unwrap(), "SQLite").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["answer run_1 q1 SQLite"]).await);
    assert!(r.api.until(|s| s.edit == Some(id_options) && s.text.ends_with("Answered from Telegram: SQLite")).await, "{:?}", r.api.sent());
    // A reply to the other question.
    let mut reply = text(4, 42, "Use the existing one");
    reply.message.as_mut().unwrap().reply_to_message = Some(Box::new(crate::bots::telegram_api::Message { message_id: id_plain, ..Default::default() }));
    r.api.update(reply);
    assert!(eventually(|| r.agent.flows.calls().last().map(String::as_str) == Some("answer run_1 q2 Use the existing one")).await, "{:?}", r.agent.flows.calls());
    assert!(r.api.until(|s| s.text == "Answered.").await);
    // A reply to a question that was answered meanwhile (on the board): refused by the same function.
    let mut late = text(5, 42, "too late");
    late.message.as_mut().unwrap().reply_to_message = Some(Box::new(crate::bots::telegram_api::Message { message_id: id_plain, ..Default::default() }));
    r.api.update(late);
    r.settle().await;
    assert_eq!(r.agent.flows.calls().len(), 2, "answered once");
}

#[tokio::test]
async fn a_task_after_its_rounds_needs_the_owners_decision_and_the_end_comes_once_with_the_tickets() {
    let r = rig().await.paired(json!({})).await;
    let mut t = task("M.3", "cfo plot", TaskState::NeedsOwner, 3);
    t.report = "Done, I think.".into();
    t.findings = vec!["plot.py:10 no test".into()];
    add(&r, run("run_1", RunState::Working, vec![t]));
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.text.contains("needs your decision after 3 round(s).") && s.text.contains("plot.py:10 no test")).await, "{:?}", r.api.sent());
    let ask = r.api.sent().iter().rev().find(|s| s.text.contains("needs your decision")).cloned().unwrap();
    assert_eq!(ask.keyboard.as_ref().unwrap().0[0].iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["One more round", "Accept", "Drop"]);
    let id = ask.id;
    r.api.update(press(2, 42, id, &data(ask.keyboard.as_ref().unwrap(), "Accept").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["decide run_1 M.3 Accept"]).await);
    assert!(r.api.until(|s| s.edit == Some(id) && s.text.ends_with("Decided from Telegram: Accept.")).await);

    // The end: the report and the tickets, once; the live message loses its buttons.
    r.agent.flows.edit("run_1", |v| {
        v.state = RunState::Done;
        v.report = "All done. The key was hunter2.".into();
        v.ticket = Some("KA-7".into());
        v.tasks[0].ticket = Some("KA-8".into());
    });
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("Run Set up agent skill: done\n1/1 tasks done") && s.text.contains("All done. The key was <redacted>.") && s.text.ends_with("Tickets: KA-7, KA-8")).await, "{:?}", r.api.sent());
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(messages(&r, "Run Set up agent skill: done"), 1, "the end is told once");
    assert!(r.api.sent().iter().any(|s| s.edit.is_some() && s.text.starts_with("> Set up agent skill  -  done") && s.keyboard.is_none()));
}

#[tokio::test]
async fn a_run_started_elsewhere_is_followed_only_when_the_setting_says_so_and_never_while_unpaired() {
    let r = rig().await.paired(json!({"notifyRuns": false})).await;
    add(&r, run("run_1", RunState::Working, two_tasks()));
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(messages(&r, "> "), 0, "a run of the board is not followed while notifyRuns is off");
    // A run started on Telegram is followed whatever the setting says.
    *r.agent.flows.workflows.lock().unwrap() = vec![("plan-only".into(), "x".into())];
    *r.agent.flows.projects.lock().unwrap() = vec!["/home/u/alpha".into()];
    r.api.update(text(2, 42, "/run"));
    assert!(r.api.until(|s| s.text.starts_with("Pick a workflow")).await);
    r.api.update(press(3, 42, under(&r, "plan-only"), &last_data(&r.api, "plan-only").unwrap()));
    assert!(r.api.until(|s| s.text.contains("pick the project")).await);
    r.api.update(press(4, 42, under(&r, "alpha"), &last_data(&r.api, "alpha").unwrap()));
    assert!(r.api.until(|s| s.text.contains("Send the goal")).await);
    r.api.update(text(5, 42, "do it"));
    assert!(r.api.until(|s| s.text.starts_with("Start plan-only in alpha?")).await);
    r.api.update(press(6, 42, under(&r, "Start"), &last_data(&r.api, "Start").unwrap()));
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> do it  -  planning")).await);
    // With the setting on, the board's run is told.
    ok(r.bots.patch(json!({"notifyRuns": true})));
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> Set up agent skill")).await, "{:?}", r.api.sent());
    // The bot switched off: nothing is sent.
    ok(r.bots.patch(json!({"enabled": false})));
    assert!(eventually(|| r.bots.known().status == PollState::Disabled).await);
    let sent = r.sent();
    r.agent.flows.edit("run_1", |v| v.state = RunState::AwaitingApproval);
    updated(&r, "run_1");
    r.settle().await;
    assert_eq!(r.sent(), sent);
}

#[tokio::test]
async fn runs_lists_the_running_first_and_a_button_sends_the_live_message_again() {
    let r = rig().await.paired(json!({})).await;
    let mut old = run("run_1", RunState::Done, vec![task("M.1", "a", TaskState::Done, 1)]);
    old.title = "Old job".into();
    let mut now_running = run("run_2", RunState::Working, two_tasks());
    now_running.title = "New job".into();
    *r.agent.flows.runs.lock().unwrap() = vec![old, now_running];
    *r.agent.flows.workflows.lock().unwrap() = vec![("plan-only".into(), "x".into())];
    r.api.update(text(2, 42, "/runs"));
    assert!(r.api.until(|s| s.text == "Runs (1/1):\n1. New job  -  working  -  0/2\n2. Old job  -  done  -  1/1").await, "{:?}", r.api.sent());
    assert!(last_data(&r.api, "New run").is_some());
    r.api.update(press(3, 42, id_of(&r, "Runs (1/1):\n1. New job  -  working  -  0/2\n2. Old job  -  done  -  1/1"), &last_data(&r.api, "1. New job").unwrap()));
    assert!(r.api.until(|s| s.edit.is_none() && s.text.starts_with("> New job  -  working  -  0/2")).await);
    // Open it again: a new live message, and the old one has no buttons that work.
    let first_live = r.api.sent().iter().rev().find(|s| s.edit.is_none() && s.text.starts_with("> New job")).map(|s| s.id).unwrap();
    let old_pause = last_data(&r.api, "Pause").unwrap();
    r.api.update(text(4, 42, "/runs"));
    assert!(eventually(|| messages(&r, "Runs (1/1)") == 2).await);
    r.api.update(press(5, 42, r.api.sent().iter().rev().find(|s| s.text.starts_with("Runs (1/1)")).map(|s| s.id).unwrap(), &last_data(&r.api, "1. New job").unwrap()));
    assert!(eventually(|| messages(&r, "> New job") == 2).await, "{:?}", r.api.sent());
    r.api.update(press(6, 42, first_live, &old_pause));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|(_, t)| t.as_deref() == Some("This button has expired."))).await);
    assert!(r.agent.flows.calls().is_empty());
}

#[tokio::test]
async fn a_refused_change_is_told_and_nothing_is_edited_into_a_lie() {
    let r = rig().await.paired(json!({})).await;
    add(&r, run("run_1", RunState::Working, two_tasks()));
    updated(&r, "run_1");
    let message = live(&r).await;
    *r.agent.flows.refuse.lock().unwrap() = Some("the run has ended already".into());
    r.api.update(press(2, 42, message, &last_data(&r.api, "Pause").unwrap()));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|(_, t)| t.as_deref() == Some("Not done: the run has ended already"))).await);
    assert!(r.agent.flows.calls().is_empty());
    assert!(!r.api.texts().iter().any(|t| t.contains("paused")));
}

#[tokio::test]
async fn a_refused_accept_names_the_protected_paths_and_asks_again() {
    let r = rig().await.paired(json!({})).await;
    add(&r, run("run_1", RunState::Working, vec![task("M.3", "cfo plot", TaskState::NeedsOwner, 3)]));
    updated(&r, "run_1");
    assert!(r.api.until(|s| s.text.contains("needs your decision")).await, "{:?}", r.api.sent());
    let first = under(&r, "Accept");
    let why = format!("task M.3: it changed what you protect: {}scripts/gate.sh. Nothing was accepted. Accept again to take it like this", "a/long/path/of/a/fixture, ".repeat(8));
    *r.agent.flows.refuse.lock().unwrap() = Some(why.clone());
    r.api.update(press(2, 42, first, &last_data(&r.api, "Accept").unwrap()));
    assert!(r.api.until(|s| s.edit == Some(first) && s.text.ends_with(&format!("Not done: {why}"))).await, "whole, in the message: {:?}", r.api.sent());
    // The same question again, with buttons that work.
    assert!(eventually(|| under(&r, "Accept") != first).await, "{:?}", r.api.sent());
    *r.agent.flows.refuse.lock().unwrap() = None;
    r.api.update(press(3, 42, under(&r, "Accept"), &last_data(&r.api, "Accept").unwrap()));
    assert!(eventually(|| r.agent.flows.calls() == ["decide run_1 M.3 Accept"]).await, "{:?}", r.agent.flows.calls());
}
