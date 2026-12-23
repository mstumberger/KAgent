//! The `pushed` rung (workflows.md section 27.7): lifted only by KAgent's own push record (`run.pushes`) for this task's commit.

use serde_json::json;

use super::*;
use crate::workflow::ladder_words::{ladder_words, outcome};
use crate::workflow::model::{CommitLine, Round};
use crate::workflow::push::Facts;
use crate::workflow::push_step::{PushEntry, PushState};

const SHA: &str = "abcdef1234567890abcdef1234567890abcdef12";
const OTHER: &str = "0123456789abcdef0123456789abcdef01234567";

fn run_with(tasks: Vec<Task>) -> Run {
    let mut r: Run = serde_json::from_value(json!({"id": "run_1", "workflow": "w", "definition": {"name": "w", "description": "d", "steps": []}, "project": "/p", "goal": "g", "title": "g", "state": "done", "runSession": "rs", "createdAt": "2026-12-16T00:00:00Z", "updatedAt": "2026-12-16T00:00:00Z"})).unwrap();
    r.tasks = tasks;
    r
}

fn committed(id: &str, sha: &str) -> Task {
    let mut t = Task::new(id, "t");
    t.state = TaskState::Done;
    t.changed_files = vec!["a.rs".into()];
    t.rounds.push(Round { report: "I pushed it to origin. pushed!".into(), commit: Some(sha.into()), ..Round::new(1, String::new()) });
    t
}

fn entry(task: &str, state: PushState, sha: &str, branch: &str) -> PushEntry {
    let facts = Facts { remote: "origin".into(), host: "github.com".into(), path: "o/r.git".into(), branch: branch.into(), sha: sha.into(), previous: None, commits: vec![CommitLine { sha: sha.into(), subject: "KAgent: round 1".into() }], commit_count: 1, files: 1, url_hash: "h".into() };
    PushEntry { task: task.into(), n: 1, state, facts: Some(facts), fingerprint: "f".into(), reason: "pushed, said the worker".into(), pushed: (state == PushState::Pushed).then(|| sha.to_string()), pushed_at: None, pull_request: None, failed_at: None, address_note: String::new() }
}

#[test]
fn a_finished_push_of_the_tasks_branch_lifts_the_ladder_to_pushed() {
    let mut run = run_with(vec![committed("T1", SHA)]);
    run.pushes.push(entry("T1", PushState::Pushed, SHA, "ship/run_1/t1"));
    let l = of(&run, &run.tasks[0]);
    assert_eq!((l.rung, l.pushed.as_deref(), l.push_note.as_deref()), (Rung::Pushed, Some("ship/run_1/t1"), None));
    assert_eq!(ladder_words(&l), "pushed ship/run_1/t1 at abcdef1, tests not run");
    assert!(outcome(&run).contains("1 pushed by KAgent's own record") && outcome(&run).ends_with("Nothing was merged."), "{}", outcome(&run));
}

#[test]
fn a_push_that_did_not_finish_leaves_the_ladder_where_it_was() {
    for state in [PushState::Failed, PushState::Refused, PushState::Denied, PushState::Asking] {
        let mut run = run_with(vec![committed("T1", SHA)]);
        run.pushes.push(entry("T1", state, SHA, "ship/run_1/t1"));
        let l = of(&run, &run.tasks[0]);
        assert_eq!((l.rung, l.pushed.is_none()), (Rung::Committed, true), "{state:?}");
        assert_eq!(ladder_words(&l), "committed abcdef1, tests not run; not pushed", "{state:?}");
    }
}

#[test]
fn a_push_of_another_tasks_branch_does_not_lift_this_task() {
    let mut run = run_with(vec![committed("T1", SHA), committed("T2", OTHER)]);
    run.pushes.push(entry("T2", PushState::Pushed, OTHER, "ship/run_1/t2"));
    assert_eq!(of(&run, &run.tasks[0]).rung, Rung::Committed);
    assert_eq!(of(&run, &run.tasks[1]).rung, Rung::Pushed);
}

#[test]
fn a_push_of_a_different_commit_than_the_verified_one_does_not_lift_and_the_words_say_why() {
    let mut run = run_with(vec![committed("T1", SHA)]);
    run.pushes.push(entry("T1", PushState::Pushed, OTHER, "ship/run_1/t1"));
    let l = of(&run, &run.tasks[0]);
    assert_eq!((l.rung, l.pushed.is_none()), (Rung::Committed, true));
    assert_eq!(ladder_words(&l), "committed abcdef1, tests not run; not pushed (the push of ship/run_1/t1 was commit 0123456, not the task's commit abcdef1)");
}

#[test]
fn a_task_with_no_recorded_commit_is_not_lifted_by_a_push_entry() {
    let mut t = committed("T1", SHA);
    t.rounds[0].commit = None;
    let mut run = run_with(vec![t]);
    run.pushes.push(entry("T1", PushState::Pushed, SHA, "ship/run_1/t1"));
    assert_ne!(of(&run, &run.tasks[0]).rung, Rung::Pushed);
}

#[test]
fn a_workers_text_claiming_pushed_changes_nothing() {
    let mut t = committed("T1", SHA);
    t.rounds[0].report = "Pushed ship/run_1/t1 to origin at abcdef1. The push is done.".into();
    t.error = "pushed".into();
    let run = run_with(vec![t]);
    let l = of(&run, &run.tasks[0]);
    assert_eq!((l.rung, l.pushed.is_none()), (Rung::Committed, true));
    assert!(ladder_words(&l).ends_with("; not pushed"));
    // An entry whose own words say pushed but whose state is failed does not count either (its `reason` carries a remote's text).
    let mut run = run;
    run.pushes.push(entry("T1", PushState::Failed, SHA, "ship/run_1/t1"));
    assert_eq!(of(&run, &run.tasks[0]).rung, Rung::Committed);
}
