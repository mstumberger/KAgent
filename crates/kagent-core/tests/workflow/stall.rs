//! H4 (workflows.md section 17.7): the stall limit. Progress is a commit in the task's worktree, a new edit, a step of `report_progress`
//! finished, and for a worker that cannot change files a call it has not made before; a repeated call, a request and a model's words are not.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::workflow::budget::{Limits, HoldKind};
use kagent_core::workflow::model::{ProgressStep, StepStatus};
use kagent_core::workflow::{EngineConfig, RunState, TaskState};
use tokio::sync::Notify;

use super::budget::text;
use super::coder::{coded, FakeCoder, Play, CODED};
use super::rig::*;
use super::worktree::{git, gitify, REPORT};

const TASK: &str = "Implement T1: build the thing";

fn tuned(w: &Wf) {
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
}

async fn coder_with(stall: &str) -> (Wf, Arc<FakeCoder>, String, String) {
    let (w, fake) = coded().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("coded".into(), CODED.replace("description: d\n", &format!("description: d\nbudget:\n  stall: {stall}\n")));
    fake.play(Play::Hold);
    let id = w.start("coded", "build the thing").await.id;
    until(10, "the coder runs", || fake.started.lock().unwrap().len() == 1).await;
    let session = fake.started.lock().unwrap()[0].id.clone();
    (w, fake, id, session)
}

fn edit(w: &Wf, session: &str, file: &str) {
    w.agent.coder_call(session, "Edit", &format!("Edit: {file}"), Some((file.to_string(), true)), None);
}

fn parked_reason(w: &Wf, id: &str) -> String {
    w.task(id, "T1").park.map(|p| p.reason).unwrap_or_default()
}

#[tokio::test]
async fn a_coder_that_keeps_making_new_edits_is_not_parked_and_one_that_repeats_an_edit_is() {
    let (w, fake, id, session) = coder_with("{minutes: 1}").await;
    edit(&w, &session, "a.rs");
    w.at("10:00:50");
    edit(&w, &session, "b.rs");
    w.at("10:01:30");
    edit(&w, &session, "c.rs");
    w.at("10:01:55");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(w.task(&id, "T1").state, TaskState::Implementing, "100 seconds since it began, 25 since its last new edit");
    w.at("10:02:40");
    let run = w.until_state(&id, RunState::Parked).await;
    let t = &run.tasks[0];
    assert_eq!((parked_reason(&w, &id).as_str(), t.parks, fake.stopped.lock().unwrap().len()), ("stalled: no progress for 1 minutes", 0, 1), "stopped through the stop path, and not a park of 13.2");
    let h = t.park.as_ref().unwrap().hold.as_ref().unwrap();
    assert_eq!((h.kind, h.unit.as_str(), h.used, h.limit), (HoldKind::Stall, "minutes", 1, 1));
    assert_eq!(t.park.as_ref().unwrap().until, None);
    assert_eq!(t.parked.get("implementer").map(|c| (c.limit, c.budget, c.stall)), Some((0, 0, 1)), "the scorecard counts a stall (18.4)");

    // The same edit again is the classic loop of one failing call: no progress.
    let (w, _fake, id, session) = coder_with("{minutes: 1}").await;
    edit(&w, &session, "a.rs");
    w.at("10:00:50");
    edit(&w, &session, "a.rs");
    w.at("10:01:10");
    w.until_state(&id, RunState::Parked).await;
    assert_eq!(parked_reason(&w, &id), "stalled: no progress for 1 minutes");
}

#[tokio::test]
async fn the_same_call_in_a_row_stops_a_coder_and_another_call_between_starts_the_count_again() {
    let (w, fake, id, session) = coder_with("{repeats: 3}").await;
    let call = |summary: &str| w.agent.coder_call(&session, "Bash", summary, None, None);
    for s in ["Bash: cargo test", "Bash: cargo test", "Bash: ls", "Bash: cargo test", "Bash: cargo test"] {
        call(s);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((w.task(&id, "T1").state, fake.stopped.lock().unwrap().len()), (TaskState::Implementing, 0), "never three in a row");
    call("Bash: cargo test");
    w.until_state(&id, RunState::Parked).await;
    assert_eq!(parked_reason(&w, &id), "stalled: the same call 3 times in a row");
    assert_eq!(fake.stopped.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_subagent_is_refused_its_next_request_after_so_many_without_progress_and_the_owners_continue_goes_on() {
    let w = wf().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("st".into(), text("st", "budget:\n  stall: {requests: 2}\n", false, "", 1));
    w.model.script(TASK, vec![call("probe_a"), say("a message is not progress"), say("done after the owner's continue")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("st", "build the thing").await.id;
    // Request 1 calls a tool, request 2 answers and so ends the turn: the run is not stalled yet; make it ask a third time.
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks[0].park.is_none(), true);

    let w = wf().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("st".into(), text("st", "budget:\n  stall: {requests: 2}\n", false, "", 1));
    w.model.script(TASK, vec![call("probe_a"), call("probe_a"), call("probe_a"), say("done after the owner's continue")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("st", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!(w.model.of(TASK).len(), 2, "the third request was not sent");
    assert_eq!((parked_reason(&w, &id).as_str(), run.tasks[0].parks), ("stalled: no progress for 2 requests", 0));
    assert!(w.notices().iter().any(|n| n.contains("stalled: no progress for 2 requests") && n.contains("Continue it, pick another model, or stop")), "{:?}", w.notices());
    // Raise is for a budget; the owner's Continue starts it again with a worker that is told why, and the count starts anew.
    assert!(w.engine.raise_budget(&id, "T1", kagent_core::workflow::budget::Scope::Task, Limits { requests: Some(9), ..Default::default() }).unwrap_err().to_string().contains("not waiting at a budget"));
    w.engine.continue_parked(&id, Some("T1")).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks[0].state, TaskState::Done);
    assert!(w.model.of(TASK).last().unwrap().users.last().unwrap().starts_with("The owner continued the task after it stalled"), "{:?}", w.model.of(TASK).last().unwrap().users.last());
}

#[tokio::test]
async fn a_subagent_that_repeats_a_call_is_refused_and_can_go_on_with_another_model_without_a_raise() {
    let w = wf().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("st".into(), text("st", "budget:\n  stall: {repeats: 3}\n", false, "", 1));
    w.model.script(TASK, vec![call("probe_a"), call("probe_a"), call("probe_a"), call("probe_a"), say("never")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("st", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    assert_eq!((w.model.of(TASK).len(), parked_reason(&w, &id).as_str()), (3, "stalled: the same call 3 times in a row"));
    w.model.script(TASK, vec![say("a new worker, another model")]);
    w.engine.switch_model(&id, "T1", "other::model", Limits::default()).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].attempts.len(), run.tasks[0].attempts[1].model.as_deref()), (2, Some("other::model")));
    assert!(run.tasks[0].attempts[0].reason.starts_with("stopped after it stalled: the same call 3 times in a row"), "{}", run.tasks[0].attempts[0].reason);
}

#[tokio::test]
async fn a_subagent_in_a_long_request_is_stopped_by_the_drivers_timer_and_a_finished_step_is_progress() {
    let w = wf().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("st".into(), text("st", "budget:\n  stall: {minutes: 1}\n", false, "", 1));
    let release = Arc::new(Notify::new());
    w.model.script(TASK, vec![gate(&release, "done")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("st", "build the thing").await.id;
    until(10, "the request is in flight", || w.model.requests() == 1).await;
    let worker = w.session_of(&id, "T1", "implementer");
    let steps = |status| vec![ProgressStep { title: "write it".into(), status }];
    w.at("10:00:50");
    w.engine.report_progress(&worker, steps(StepStatus::Completed)).unwrap();
    // 40 seconds after a finished step: not stalled; a step that is only in progress again is no progress.
    w.at("10:01:30");
    w.engine.report_progress(&worker, steps(StepStatus::InProgress)).unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(w.task(&id, "T1").state, TaskState::Implementing);
    w.at("10:01:55");
    w.until_state(&id, RunState::Parked).await;
    assert_eq!(parked_reason(&w, &id), "stalled: no progress for 1 minutes");
    release.notify_one();
}

#[tokio::test]
async fn a_commit_in_the_tasks_worktree_is_progress() {
    let w = super::worktree::iso().await;
    tuned(&w);
    gitify(&w);
    w.defs.lock().unwrap().insert("iso".into(), super::worktree::ISO.replace("description: d\n", "description: d\nbudget:\n  stall: {minutes: 1}\n"));
    let release = Arc::new(Notify::new());
    w.model.script("Plan: g", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![gate(&release, REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("iso", "g").await.id;
    until(10, "the implementer runs in its worktree", || w.run(&id).tasks.first().is_some_and(|t| t.worktree.is_some()) && w.running_workers(&id) == 1 && w.model.requests() == 2).await;
    let tree = std::path::PathBuf::from(w.run(&id).tasks[0].worktree.clone().unwrap().path);
    w.at("10:00:50");
    git(&tree, &["-c", "user.email=a@b.test", "-c", "user.name=A", "commit", "-q", "--allow-empty", "-m", "a step"]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.at("10:01:40");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(w.task(&id, "T1").state, TaskState::Implementing, "50 seconds since the commit, 100 since it began");
    release.notify_one();
    w.until_state(&id, RunState::Done).await;
}

#[tokio::test]
async fn a_reviewer_is_judged_by_calls_it_has_not_made_before() {
    let w = wf().await;
    tuned(&w);
    w.defs.lock().unwrap().insert("st".into(), text("st", "budget:\n  stall: {requests: 2}\n", false, "", 1));
    w.model.script(TASK, vec![say("done")]);
    w.model.script("Review T1: build the thing", vec![call("probe_a"), call("probe_a"), call("probe_a"), pass()]);
    let id = w.start("st", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    // Request 1 made a call that was new (progress); requests 2 and 3 repeated it; the fourth was not sent.
    assert_eq!((w.model.of("Review T1: build the thing").len(), w.task(&id, "T1").park.unwrap().stage), (3, TaskState::InReview));
    assert_eq!(parked_reason(&w, &id), "stalled: no progress for 2 requests");
}

#[test]
fn the_head_of_a_worktree_changes_with_each_commit_and_is_read_without_a_process() {
    use kagent_core::workflow::stall::head_of;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for a in [vec!["init", "-q"], vec!["config", "user.email", "o@example.test"], vec!["config", "user.name", "Owner"]] {
        git(&repo, &a);
    }
    std::fs::write(repo.join("a"), "1").unwrap();
    git(&repo, &["add", "a"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    let tree = dir.path().join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "kagent/x", tree.to_str().unwrap()]);
    let (a, project_head) = (head_of(tree.to_str().unwrap()).unwrap(), head_of(repo.to_str().unwrap()).unwrap());
    assert_eq!(a.len(), 40, "{a}");
    assert_eq!(a, project_head, "the branch starts where the project is");
    std::fs::write(tree.join("b"), "2").unwrap();
    git(&tree, &["add", "b"]);
    git(&tree, &["commit", "-q", "-m", "two"]);
    assert_ne!(head_of(tree.to_str().unwrap()).unwrap(), a, "a commit in the worktree is a new head");
    assert_eq!(head_of(repo.to_str().unwrap()).unwrap(), project_head, "and the project's own branch did not move");
    assert_eq!(head_of(dir.path().join("none").to_str().unwrap()), None);
}
