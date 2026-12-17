//! H2 (workflows.md section 15): the attempts of a task, one new attempt after a transient failure of a subagent and never after the
//! others, the owner's Retry of a failed task with its dependents, a retry in a worktree, a restart in the middle of an attempt.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::{EngineError, RunState, TaskState};
use tokio::sync::Notify;

use super::coder::{coded, Play};
use super::restart::restarted;
use super::rig::*;
use super::worktree::{git, gitify, iso, ISO, REPORT};

const PLAN: &str = "Plan: build the thing";
const IMPL: &str = "Implement T1: Title T1";
const REVIEW: &str = "Review T1: Title T1";
const REFUSED: &str = "error sending request for url (https://api.example.test): connection refused";
const TIMED_OUT: &str = "the model did not answer in 300 s (a worker's request is limited)";

/// A run with one task, approved, and the end of it.
async fn one_task(w: &Wf, implement: Vec<Step>, review: Vec<Step>) -> String {
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])])]);
    w.model.script(IMPL, implement);
    w.model.script(REVIEW, review);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    id
}

#[tokio::test]
async fn an_unreachable_provider_and_a_request_timeout_each_get_one_new_attempt() {
    for error in [REFUSED, TIMED_OUT, "dns error: failed to lookup address information", "502 bad gateway"] {
        let w = wf().await;
        let id = one_task(&w, vec![fail(error), say("changed a.rs")], vec![pass()]).await;
        let run = w.until_state(&id, RunState::Done).await;
        let t = run.task("T1").unwrap();
        assert_eq!((t.state, t.attempts.len(), t.auto_retries), (TaskState::Done, 2, 1), "{error}");
        let (first, second) = (&t.attempts[0], &t.attempts[1]);
        assert_eq!((first.n, first.outcome.as_deref(), first.transient, first.auto), (1, Some("failed"), true, false), "{error}");
        assert!(first.reason.contains(error.split(':').next().unwrap()) && first.ended_at.is_some(), "{}", first.reason);
        assert_eq!((second.n, second.outcome.as_deref(), second.auto), (2, Some("done"), true));
        // The worker of attempt 2 is a new one, told that files may already be changed; the failed request counted nothing.
        assert_eq!(t.workers.iter().filter(|x| x.role == "implementer").map(|x| x.attempt).collect::<Vec<_>>(), [1, 2]);
        assert!(w.model.of(IMPL)[1].users[0].contains("an earlier attempt at this task was interrupted"), "{:?}", w.model.of(IMPL)[1].users);
        assert_eq!(first.usage.requests, None);
        // The times come from the engine's clock (injected here), not from the wall.
        assert!(first.started_at.to_rfc3339().starts_with("2030-01-01T10:00:00") && second.started_at == first.ended_at.unwrap(), "{:?} {:?}", first.started_at, second.started_at);
        assert!(w.notices().iter().any(|n| n.contains("attempt 2 starts by itself, once")), "{:?}", w.notices());
        assert!(run.report.contains("attempts: 2") && run.report.contains("|     attempt 2, started by itself: done"), "{}", run.report);
    }
}

#[tokio::test]
async fn a_reviewer_that_cannot_be_reached_is_tried_again_and_the_implementer_does_not_run_twice() {
    let w = wf().await;
    let id = one_task(&w, vec![say("changed a.rs")], vec![fail(TIMED_OUT), pass()]).await;
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.attempts.len(), t.rounds.len(), w.model.of(IMPL).len(), w.model.of(REVIEW).len()), (2, 1, 1, 2));
}

#[tokio::test]
async fn a_second_transient_failure_fails_the_task_and_a_task_makes_at_most_two_attempts_by_itself() {
    let w = wf().await;
    let id = one_task(&w, vec![fail(REFUSED), fail(REFUSED), say("never asked")], vec![pass()]).await;
    let run = w.until_state(&id, RunState::Failed).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.state, t.attempts.len(), w.model.of(IMPL).len()), (TaskState::Failed, 2, 2));
    assert!(t.error.contains("connection refused") && t.error.contains("the new attempt failed the same way"), "{}", t.error);
    assert_eq!((t.attempts[1].outcome.as_deref(), t.attempts[1].transient, t.attempts[1].auto), (Some("failed"), true, true));
    // Nothing starts again by itself, however long we wait.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!((w.run(&id).task("T1").unwrap().attempts.len(), w.model.of(IMPL).len(), w.model.of(REVIEW).len()), (2, 2, 0));
}

#[tokio::test]
async fn nothing_else_is_ever_retried_by_itself() {
    // A key the provider rejected, a model that answered nothing, an overloaded provider, a refusal in the model's words, a tool's error.
    for error in ["401 unauthorized: invalid api key", "the model gave no answer (asked twice): try again, or choose another chat model", "503 service unavailable: overloaded", "the model refused: it cannot help with this", "tool crashed"] {
        let w = wf().await;
        let id = one_task(&w, vec![fail(error), say("would be attempt 2")], vec![pass()]).await;
        let run = w.until_state(&id, RunState::Failed).await;
        let t = run.task("T1").unwrap();
        assert_eq!((t.state, t.attempts.len(), t.auto_retries, w.model.of(IMPL).len()), (TaskState::Failed, 1, 0, 1), "{error}");
        assert_eq!((t.attempts[0].outcome.as_deref(), t.attempts[0].transient), (Some("failed"), false), "{error}");
    }
    // A malformed verdict twice is a failed task, not a transient one.
    let w = wf().await;
    let id = one_task(&w, vec![say("changed")], vec![say("not a verdict"), say("still not")]).await;
    let run = w.until_state(&id, RunState::Failed).await;
    assert_eq!((run.task("T1").unwrap().attempts.len(), w.model.of(IMPL).len()), (1, 1));
    // A reviewer's rejection is the loop of 3.3: needs the owner after three rounds, one attempt, still open.
    let w = wf().await;
    let id = one_task(&w, vec![say("r1"), fixed("r2", "f1"), fixed("r3", "f3")], vec![changes("a"), changes("b"), changes("c")]).await;
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert_eq!((t.attempts.len(), t.attempts[0].ended_at.is_none(), t.auto_retries), (1, true, 0));
}

#[tokio::test]
async fn a_coder_failure_is_never_retried_whatever_its_words_say() {
    let (w, fake) = coded().await;
    fake.play(Play::Fail("connection refused: the provider could not be reached"));
    fake.play(Play::Report(&["a.rs"], "would be attempt 2"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Failed).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.attempts.len(), t.attempts[0].transient, fake.started.lock().unwrap().len()), (1, false, 1));
    assert!(t.error.contains("connection refused"), "{}", t.error);
}

#[tokio::test]
async fn a_usage_limit_parks_and_a_stop_ends_the_attempt_without_a_new_one() {
    let w = wf().await;
    let id = one_task(&w, vec![fail("429 quota exceeded: rate limit"), say("after the reset")], vec![pass()]).await;
    let run = w.until_state(&id, RunState::Parked).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.state, t.attempts.len(), t.attempts[0].ended_at.is_none(), t.auto_retries), (TaskState::Parked, 1, true, 0), "parking is not a failure");
    w.engine.stop_run(&id).await.unwrap();
    let t = w.task(&id, "T1");
    assert_eq!((t.attempts.len(), t.attempts[0].outcome.as_deref(), t.attempts[0].reason.as_str()), (1, Some("stopped"), "stopped by the owner"));
}

const FOUR: [(&str, &[&str], &[&str]); 4] = [("T1", &[], &[]), ("T2", &["T1"], &[]), ("T3", &["T2"], &[]), ("T4", &[], &[])];

#[tokio::test]
async fn the_owners_retry_starts_a_failed_task_again_and_unblocks_what_depended_on_it() {
    let w = wf().await;
    w.model.script(PLAN, vec![plan(&FOUR)]);
    w.model.script(IMPL, vec![fail("tool crashed"), say("fixed")]);
    for t in ["T1", "T2", "T3", "T4"] {
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
    for t in ["T2", "T3", "T4"] {
        w.model.script(&format!("Implement {t}: Title {t}"), vec![say("ok")]);
    }
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    // Today's rule (3.3): the dependents of a failed task are blocked, down the chain, and the run is failed.
    assert_eq!([TaskState::Failed, TaskState::Blocked, TaskState::Blocked, TaskState::Done], [run.tasks[0].state, run.tasks[1].state, run.tasks[2].state, run.tasks[3].state]);
    assert!(run.report.contains("T1 Title T1: failed"));
    let run = w.engine.retry_task(&id, "T1").await.unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[1].state, run.tasks[2].state), (RunState::Working, TaskState::Implementing, TaskState::Waiting, TaskState::Waiting), "reopened and unblocked");
    assert!(run.tasks[1].error.is_empty() && run.tasks[0].error.is_empty() && run.report.is_empty());
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Done), "{:?}", run.tasks.iter().map(|t| t.state).collect::<Vec<_>>());
    let t = run.task("T1").unwrap();
    assert_eq!((t.attempts.len(), t.attempts[0].outcome.as_deref(), t.attempts[1].outcome.as_deref(), t.attempts[1].auto), (2, Some("failed"), Some("done"), false), "the owner's attempt is not an automatic one");
    assert!(run.report.contains("Run ") && run.report.contains("4 of 4 tasks done"), "{}", run.report);
}

#[tokio::test]
async fn retry_in_a_working_run_and_the_refusals() {
    let w = wf().await;
    let hold = Arc::new(Notify::new());
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[]), ("T4", &[], &[])])]);
    w.model.script(IMPL, vec![fail("tool crashed"), say("fixed")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Implement T4: Title T4", vec![gate(&hold, "late")]);
    w.model.script("Review T4: Title T4", vec![pass()]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_task(&id, "T1", TaskState::Failed).await;
    // T4 is still working, so the run is working: Retry goes on in it. T4 is not a failed task.
    assert!(matches!(w.engine.retry_task(&id, "T4").await, Err(EngineError::Conflict(m)) if m.contains("only a failed task can be retried")));
    assert!(matches!(w.engine.retry_task(&id, "zz").await, Err(EngineError::NotFound(_))));
    assert!(matches!(w.engine.retry_task("run_nope", "T1").await, Err(EngineError::NotFound(_))));
    let run = w.engine.retry_task(&id, "T1").await.unwrap();
    assert_eq!(run.state, RunState::Working);
    w.until_task(&id, "T1", TaskState::Done).await;
    hold.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.task("T1").unwrap().attempts.len(), 2);
    // An ended run (done, stopped) takes no Retry.
    assert!(matches!(w.engine.retry_task(&id, "T1").await, Err(EngineError::Conflict(m)) if m.contains("the run is done")));
}

#[tokio::test]
async fn a_paused_or_stopped_run_takes_no_retry_and_a_dropped_dependency_stays_blocked() {
    let w = wf().await;
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[]), ("T2", &["T1"], &[]), ("T5", &[], &[]), ("T6", &["T5"], &[])])]);
    w.model.script(IMPL, vec![fail("tool crashed")]);
    w.model.script("Implement T5: Title T5", vec![fail("tool crashed")]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Failed).await;
    // The run has ended: Retry of T5 and T1 reopens it. Retrying T1 unblocks T2 only; T6 stays blocked by the failed T5.
    w.model.script(IMPL, vec![Step::Hold]);
    let run = w.engine.retry_task(&id, "T1").await.unwrap();
    assert_eq!((run.tasks[1].state, run.tasks[3].state), (TaskState::Waiting, TaskState::Blocked));
    until(10, "T1 works", || w.running_workers(&id) == 1).await;
    let run = w.engine.pause_run(&id).await.unwrap();
    assert!(matches!(w.engine.retry_task(&id, "T5").await, Err(EngineError::Conflict(m)) if m.contains("paused: continue it first")), "{:?}", run.state);
    assert_eq!(w.task(&id, "T1").attempts.last().unwrap().outcome.as_deref(), Some("paused"));
    w.engine.stop_run(&id).await.unwrap();
    assert!(matches!(w.engine.retry_task(&id, "T5").await, Err(EngineError::Conflict(m)) if m.contains("the run is stopped")));
}

#[tokio::test]
async fn a_restart_in_the_middle_of_an_attempt_cuts_it_and_continue_opens_the_next() {
    let w = wf().await;
    let id = one_task(&w, vec![Step::Hold, say("report 2")], vec![pass()]).await;
    w.until_asked(&id, IMPL, 1, 1).await;
    let second = restarted(&w);
    let t = second.get(&id).unwrap().task("T1").unwrap().clone();
    assert_eq!(second.get(&id).unwrap().state, RunState::Paused);
    let a = &t.attempts[0];
    assert_eq!((t.attempts.len(), a.outcome.as_deref(), a.transient, a.reason.as_str(), a.ended_at.is_some()), (1, Some("restarted"), true, "the daemon restarted", true));
    w.engine.stop_run(&id).await.unwrap();
    // Nothing starts by itself (3.5); the owner's Continue opens attempt 2, which is not an automatic one.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(w.model.of(IMPL).len(), 1);
    second.continue_run(&id).await.unwrap();
    until(10, "done on the new engine", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    let t = second.get(&id).unwrap().task("T1").unwrap().clone();
    assert_eq!((t.attempts.len(), t.attempts[1].n, t.attempts[1].auto, t.auto_retries, t.attempts[1].outcome.as_deref()), (2, 2, false, 0, Some("done")));
    // And the attempts are in the file the next daemon reads.
    assert_eq!(restarted(&w).get(&id).unwrap().task("T1").unwrap().attempts.len(), 2);
}

#[tokio::test]
async fn a_new_attempt_in_a_worktree_continues_on_the_same_branch_with_its_commits_intact() {
    let w = iso().await;
    let base = gitify(&w);
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Plan: two rounds", vec![plan(&[("T1", &[], &[])])]);
    // Round 1 works and is sent back; round 2 loses its provider; its new attempt works on.
    w.model.script(IMPL, vec![gate(&r1, REPORT), fail(REFUSED), gate(&r2, &format!("{REPORT}\nf1: fixed - one more thing is done"))]);
    w.model.script(REVIEW, vec![changes("one more thing"), pass()]);
    let id = w.start("iso", "two rounds").await.id;
    until(10, "the worktree and the first worker", || w.run(&id).tasks.first().is_some_and(|t| t.worktree.is_some()) && w.model.of(IMPL).len() == 1).await;
    let tree = w.run(&id).tasks[0].worktree.clone().unwrap();
    std::fs::write(Path::new(&tree.path).join("a.txt"), "round one\n").unwrap();
    r1.notify_one();
    until(10, "attempt 2's worker waits", || w.model.of(IMPL).len() == 3).await;
    let tip1 = git(&w.project, &["rev-parse", &format!("refs/heads/{}", tree.branch)]);
    assert_ne!(tip1, base, "round 1's commit is on the branch");
    assert_eq!(w.run(&id).tasks[0].attempts.len(), 2);
    assert_eq!(w.run(&id).tasks[0].worktree.as_ref().unwrap().path, tree.path, "the same folder");
    assert_eq!(std::fs::read_to_string(Path::new(&tree.path).join("a.txt")).unwrap(), "round one\n", "nothing was reset");
    std::fs::write(Path::new(&tree.path).join("b.txt"), "round two\n").unwrap();
    r2.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.attempts.len(), t.worktree.as_ref().unwrap().branch.as_str()), (2, tree.branch.as_str()));
    // The branch: round 1's commit, then round 2's on top; no new branch, one linked worktree.
    let count = git(&w.project, &["rev-list", "--count", &format!("{base}..refs/heads/{}", tree.branch)]);
    assert_eq!(count, "2", "{}", git(&w.project, &["log", "--oneline", &tree.branch]));
    assert_eq!(git(&w.project, &["merge-base", "--is-ancestor", &tip1, &tree.branch]).as_str(), "", "round 1's commit is still in the branch");
    assert!(git(&w.project, &["branch", "--list", "kagent/*"]).lines().count() == 1);
    assert_eq!(git(&w.project, &["worktree", "list"]).lines().count(), 2);
    assert_eq!(git(&w.project, &["show", &format!("{}:b.txt", tree.branch)]), "round two");
    assert_eq!(git(&w.project, &["show", &format!("{}:a.txt", tree.branch)]), "round one");
    // The run's definition really was the isolated one.
    assert!(ISO.contains("isolation: worktree"));
}
