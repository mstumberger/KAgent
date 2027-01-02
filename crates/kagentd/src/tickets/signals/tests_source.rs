//! The source of the worker snapshots over the engine's runs (`snaps_of`): which workers are seen, with which record.

use chrono::{DateTime, Duration, TimeZone, Utc};
use kagent_core::agent::children::{ChildStatus, Pulse};
use kagent_core::workflow::model::{TaskTree, WorkerRecord};
use kagent_core::workflow::{Definition, Run, RunState, Task, TaskState};

use super::worker_scope::snaps_of;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 23, 9, 0, 0).unwrap()
}

fn run(state: RunState, tasks: Vec<Task>) -> Run {
    let def = Definition::parse(include_str!("../../../../../workflows/plan-only.yaml"), "plan-only", &|_, _| true).unwrap();
    Run {
        id: "run_ab12".into(),
        workflow: "build".into(),
        definition: def,
        project: "/p".into(),
        goal: String::new(),
        title: String::new(),
        state,
        reason: String::new(),
        origin_session: None,
        run_session: "run-s".into(),
        ticket: None,
        plan_summary: String::new(),
        tasks,
        questions: vec![],
        messages: vec![],
        planner_session: None,
        feedback: None,
        rejections: 0,
        schedule: None,
        report: String::new(),
        parked_until: None,
        planner_park: None,
        planner_parks: 0,
        base: None,
        stack: Vec::new(),
        conflicts: Default::default(),
        usage: Default::default(),
        planner_usage: Default::default(),
        pending_checks: Vec::new(),
        raised: Default::default(),
        cap: Default::default(),
        over: Vec::new(),
        warned: Vec::new(),
        compare: None,
        joined: None,
        self_branch: None,
        pins: None,
        worker_sandbox: None,
        pushes: vec![],
        push_address: None,
        desk: false, backtest: None, started_by: None, words: vec![], protected: vec![], protect_base: None, trigger: None, event: None, flow: None, parent_run: None, parent_node: None,
        created_at: t0(),
        updated_at: t0(),
    }
}

fn task(id: &str, ticket: Option<&str>, session: &str, ended: bool) -> Task {
    let mut t = Task::new(id, id);
    t.state = TaskState::Implementing;
    t.ka_ticket = ticket.map(String::from);
    t.files = vec!["src/a.rs".into()];
    t.workers.push(WorkerRecord { role: "implementer".into(), session: session.into(), round: 1, started_at: t0(), ended_at: ended.then_some(t0()), usage: Default::default(), attempt: 1, model: None, replaced: None });
    t
}

fn pulse(external: bool, changed: &[&str]) -> Pulse {
    Pulse {
        status: ChildStatus::Running,
        external,
        started_at: Some(t0()),
        active_at: Some(t0()),
        last_action: None,
        steering: Vec::new(),
        changed: changed.iter().map(|s| s.to_string()).collect(),
        same_call: 0,
        same_call_tool: String::new(),
        same_error: 0,
        same_error_tool: String::new(),
    }
}

/// The record of the children of the parent `run-s`: `w1` a subagent that wrote outside its files, `w2` a coder; a child of another parent is none.
fn pulse_of(parent: &str, id: &str) -> Option<Pulse> {
    match (parent, id) {
        ("run-s", "w1") => Some(pulse(false, &["/p/src/a.rs", "/p/src/other.rs"])),
        ("run-s", "w2") => Some(pulse(true, &["/p/src/other.rs"])),
        ("other-parent", "w3") => Some(pulse(false, &[])),
        _ => None,
    }
}

#[test]
fn a_running_worker_of_a_task_with_a_ticket_under_the_runs_session_gives_one_snapshot() {
    let now = t0() + Duration::minutes(1);
    let runs = vec![run(RunState::Working, vec![task("t1", Some("KA-1"), "w1", false), task("t2", None, "w1", false), task("t3", Some("KA-3"), "w3", false), task("t4", Some("KA-4"), "w1", true)])];
    let got = snaps_of(&runs, &pulse_of, now);
    assert_eq!(got.iter().map(|s| (s.key.as_str(), s.session.as_str())).collect::<Vec<_>>(), vec![("KA-1", "w1")], "no ticket, a child of another parent, an ended worker: none");
    assert_eq!(got[0].outside, 1, "one of the two written paths is outside the task's files");
    assert!(snaps_of(&[run(RunState::Done, vec![task("t1", Some("KA-1"), "w1", false)])], &pulse_of, now).is_empty(), "a run that does not work: none");
}

#[test]
fn a_worktree_is_the_only_root_so_a_write_in_the_main_checkout_is_outside() {
    let mut t = task("t1", Some("KA-1"), "w1", false);
    t.worktree = Some(TaskTree { n: 1, path: "/p/.wt/t1".into(), branch: "b".into(), base_branch: "main".into(), base_sha: "0".into(), base_kind: "project".into(), also_depends: vec![] });
    let got = snaps_of(&[run(RunState::Working, vec![t])], &pulse_of, t0());
    assert_eq!(got[0].outside, 2, "/p/src/a.rs is the owner's checkout, not the task's worktree");
}

#[test]
fn a_coders_snapshot_has_no_off_scope_count_whatever_it_says_it_wrote() {
    let got = snaps_of(&[run(RunState::Working, vec![task("t1", Some("KA-1"), "w2", false)])], &pulse_of, t0());
    assert_eq!((got.len(), got[0].outside, got[0].pulse.external), (1, 0, true));
}
