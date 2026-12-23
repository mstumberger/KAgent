use serde_json::json;

use super::*;
use crate::protocol::ToolCall;
use crate::workflow::model::{Round, WorkerRecord};

fn shell(id: &str, command: &str) -> Message {
    Message::assistant("", vec![ToolCall { id: id.into(), name: "shell".into(), input: json!({"command": command}) }])
}

fn result(id: &str, out: &str, failed: bool) -> Message {
    Message::tool_result(&ToolCall { id: id.into(), name: "shell".into(), input: json!({}) }, out, failed)
}

#[test]
fn test_commands_are_told_by_their_words() {
    for c in ["cargo test -p x", "cd web && pnpm test", "python -m pytest -q", "scripts/gate.sh --fast", "npx tsc -b"] {
        assert!(is_test_command(c), "{c}");
    }
    for c in ["cat tests.txt", "echo cargo-tested", "ls", "mytsc --watch"] {
        assert!(!is_test_command(c), "{c}");
    }
    assert_eq!(counts_of("test result: ok. 12 passed; 1 failed; 0 ignored").as_deref(), Some("12 passed, 1 failed"));
    assert_eq!(counts_of("nothing here"), None);
}

#[test]
fn the_tool_log_gives_the_test_commands_with_their_exit() {
    let log = vec![shell("c1", "ls"), result("c1", "a", false), shell("c2", "cargo test"), result("c2", "5 passed", false), shell("c3", "pytest"), result("c3", "1 failed", true), shell("c4", "cargo test")];
    let ran = ran_of(&log, &[]);
    assert_eq!(ran.iter().map(|r| (r.call.as_str(), r.passed)).collect::<Vec<_>>(), [("c2", true), ("c3", false)], "c4 has no result: its exit is not known");
    assert_eq!(ran[0].counts.as_deref(), Some("5 passed, 0 failed"));
    assert!(ran_of(&log, &["c2".into(), "c3".into()]).is_empty(), "calls of an earlier round are not counted again");
}

fn run_with(t: Task) -> Run {
    let mut r: Run = serde_json::from_value(json!({"id": "run_1", "workflow": "w", "definition": {"name": "w", "description": "d", "steps": []}, "project": "/p", "goal": "g", "title": "g", "state": "working", "runSession": "rs", "createdAt": "2026-12-16T00:00:00Z", "updatedAt": "2026-12-16T00:00:00Z"})).unwrap();
    r.tasks.push(t);
    r
}

#[test]
fn a_task_is_said_by_its_highest_recorded_rung() {
    let mut t = Task::new("T1", "t");
    t.state = TaskState::Done;
    t.changed_files = vec!["a.rs".into()];
    t.rounds.push(Round { report: "Changed a.rs; cargo test passes.".into(), verdict: Some(crate::workflow::model::Verdict::Pass), ..Round::new(1, String::new()) });
    let run = run_with(t.clone());
    let l = of(&run, &run.tasks[0]);
    assert_eq!((l.rung, l.checks.len()), (Rung::Edited, 0));
    assert_eq!(super::super::ladder_words::ladder_words(&l), "edited (1 file), not committed, tests not run; not pushed");
    assert!(super::super::ladder_words::claim_note(&run, &run.tasks[0]).is_some(), "the report claims a test no record shows");
    // A commit and a test command of the worker.
    t.rounds[0].commit = Some("abcdef1234567890".into());
    t.rounds[0].ran = vec![Ran { call: "c1".into(), command: "cargo test".into(), passed: true, counts: Some("3 passed, 0 failed".into()) }];
    let run = run_with(t);
    let l = of(&run, &run.tasks[0]);
    assert_eq!(l.rung, Rung::Committed);
    assert_eq!(super::super::ladder_words::ladder_words(&l), "committed abcdef1, tests pass (cargo test passed: 3 passed, 0 failed); not pushed");
    assert!(super::super::ladder_words::claim_note(&run, &run.tasks[0]).is_none());
}

#[test]
fn an_idle_worker_without_its_return_is_waiting_not_done() {
    let mut t = Task::new("T1", "t");
    t.state = TaskState::Implementing;
    t.round = 1;
    let at = chrono::Utc::now();
    t.workers.push(WorkerRecord { role: "implementer".into(), session: "w1".into(), round: 1, started_at: at, ended_at: Some(at), usage: Default::default(), attempt: 1, model: None, replaced: None });
    let run = run_with(t);
    assert!(waiting(&run.tasks[0]));
    assert_eq!(run.counts().0, 0);
    assert!(super::super::ladder_words::outcome(&run).contains("1 waiting for a worker's return"));
    assert_eq!(super::super::ladder_words::ladder_words(&of(&run, &run.tasks[0])), "waiting for its worker's return");
}
