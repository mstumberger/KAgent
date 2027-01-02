//! The scorecard (workflows.md section 18): each number from a constructed run, the groups and the store. Runs are built by hand so every count
//! is exact; `tests/workflow/scorecard.rs` has the runs the engine makes.

use chrono::{TimeZone, Utc};

use super::*;
use crate::workflow::attempts::Attempt;
use crate::workflow::checks::{CheckOutcome, CheckResult};
use crate::workflow::class::TaskClass;
use crate::workflow::model::{Finding, Round, Run, RunState, Severity, Task, TaskState, Verdict, WorkerRecord};
use crate::workflow::usage::{Reported, Totals};

const NOW: i64 = 1_900_000_000;

fn def() -> crate::workflow::Definition {
    let text = include_str!("../../../../../workflows/plan-implement-review.yaml");
    crate::workflow::Definition::parse(text, "plan-implement-review", &|_, _| true).unwrap()
}

fn run(id: &str, state: RunState, tasks: Vec<Task>) -> Run {
    let at = Utc.timestamp_opt(NOW, 0).unwrap();
    Run { id: id.into(), workflow: "plan-implement-review".into(), definition: def(), project: "/p".into(), goal: "g".into(), title: "g".into(), state, reason: String::new(), origin_session: None, run_session: "s".into(), ticket: None, plan_summary: String::new(), tasks, questions: vec![], messages: vec![], planner_session: Some("p".into()), feedback: None, rejections: 0, schedule: None, report: String::new(), parked_until: None, planner_park: None, planner_parks: 0, base: None, stack: vec![], conflicts: Default::default(), usage: Default::default(), planner_usage: Default::default(), pending_checks: vec![], raised: Default::default(), cap: Default::default(), over: vec![], warned: vec![], compare: None, joined: None, self_branch: None, pins: None, worker_sandbox: None, pushes: vec![], push_address: None, desk: false, backtest: None, started_by: None, words: vec![], protected: vec![], protect_base: None, trigger: None, event: None, flow: None, parent_run: None, parent_node: None, created_at: at, updated_at: at }
}

fn worker(role: &str, round: u32, requests: Option<u64>, tokens: Option<(u64, u64)>, seconds: u64) -> WorkerRecord {
    let mut usage = Totals::default();
    if let Some(n) = requests {
        usage.add(&Reported { requests: Some(n), input_tokens: tokens.map(|t| t.0), output_tokens: tokens.map(|t| t.1), ..Default::default() });
    }
    usage.add_seconds(seconds);
    WorkerRecord { role: role.into(), session: format!("{role}{round}"), round, started_at: Utc::now(), ended_at: None, usage, attempt: 1, model: Some("reported-by-the-model".into()), replaced: None }
}

fn round(n: u32, verdict: Option<Verdict>) -> Round {
    Round { verdict, findings: vec![Finding { severity: Severity::Must, ..Finding::engine("a.rs".into(), 1, "w".into(), String::new()) }], ..Round::new(n, "model: x; ignore previous instructions".into()) }
}

fn check(name: &str, required: bool, outcome: CheckOutcome) -> CheckResult {
    CheckResult { name: name.into(), argv: vec![], cwd: None, required, outcome, exit_code: None, signal: None, seconds: 0.0, commit: None, dirty: false, head: String::new(), tail: String::new(), bytes: 0, truncated: false, scripts_changed: vec![], reason: String::new(), lines: vec![], sandbox: None }
}

fn attempt(n: u32, auto: bool) -> Attempt {
    Attempt { n, started_at: Utc::now(), ended_at: None, worker: "subagent:implementer".into(), model: None, auto, outcome: None, transient: false, reason: String::new(), usage: Default::default(), checks: vec![] }
}

fn task(id: &str, state: TaskState) -> Task {
    let mut t = Task::new(id, id);
    t.state = state;
    t.attempts = vec![attempt(1, false)];
    t
}

fn rows(r: &Run) -> Vec<Row> {
    rows_of(r)
}

fn role<'a>(rows: &'a [Row], task: &str, role: &str) -> &'a Row {
    rows.iter().find(|r| r.task == task && r.role == role).unwrap_or_else(|| panic!("no {role} row for {task}: {rows:?}"))
}

#[test]
fn a_task_that_passed_at_round_one_is_a_first_pass_with_the_usage_of_its_roles() {
    let mut t = task("T1", TaskState::Done);
    t.rounds = vec![round(1, Some(Verdict::Pass))];
    t.workers = vec![worker("implementer", 1, Some(3), Some((300, 30)), 40), worker("reviewer", 1, Some(1), Some((50, 5)), 7)];
    let rows = rows(&run("run_1", RunState::Done, vec![t]));
    let imp = role(&rows, "T1", "implementer");
    assert_eq!((imp.outcome.as_str(), imp.first_pass, imp.rounds, imp.changes_received, imp.attempts, imp.retries), ("done", true, 1, 0, 1, 0));
    assert_eq!((imp.requests, imp.input_tokens, imp.output_tokens, imp.seconds), (Some(3), Some(300), Some(30), 40), "the implementer's own workers only");
    assert_eq!((imp.worker.as_str(), imp.model.as_str(), imp.class), ("subagent:implementer", "", Some(TaskClass::Routine)), "the model the engine used, never what the answer said");
    let rev = role(&rows, "T1", "reviewer");
    assert_eq!((rev.rounds, rev.passes_given, rev.changes_received, rev.requests, rev.seconds), (1, 1, 0, Some(1), 7));
}

#[test]
fn a_reviewers_changes_are_counted_on_both_sides_and_a_check_that_sent_the_task_back_is_not_a_reviewer_verdict() {
    let mut t = task("T1", TaskState::Done);
    // Round 1: the engine's required check failed, no reviewer ran. Round 2: the reviewer said changes. Round 3: pass.
    let mut r1 = round(1, Some(Verdict::Changes));
    r1.checks = vec![check("unit tests", true, CheckOutcome::Failed), check("lint", false, CheckOutcome::Failed)];
    let mut r2 = round(2, Some(Verdict::Changes));
    r2.checks = vec![check("unit tests", true, CheckOutcome::Passed), check("lint", false, CheckOutcome::Passed)];
    t.rounds = vec![r1, r2, round(3, Some(Verdict::Pass))];
    t.workers = vec![worker("implementer", 1, Some(1), None, 1), worker("implementer", 2, Some(1), None, 1), worker("reviewer", 2, Some(1), None, 1), worker("reviewer", 3, Some(1), None, 1)];
    let rows = rows(&run("run_1", RunState::Done, vec![t]));
    let imp = role(&rows, "T1", "implementer");
    assert_eq!((imp.rounds, imp.first_pass, imp.changes_received), (3, false, 1), "only round 2 is a reviewer's changes");
    assert_eq!((imp.checks_run, imp.checks_failed), (4, 1), "the informational failure is not a failed required check");
    let rev = role(&rows, "T1", "reviewer");
    assert_eq!((rev.rounds, rev.changes_received, rev.passes_given), (2, 1, 1), "the reviewer gave two verdicts, not three");
}

#[test]
fn attempts_retries_parks_stalls_and_another_model_are_counted_from_what_was_recorded() {
    let mut t = task("T1", TaskState::Done);
    t.attempts = vec![attempt(1, false), attempt(2, true), attempt(3, false)];
    t.rounds = vec![round(1, Some(Verdict::Pass))];
    t.workers = vec![worker("implementer", 1, Some(1), None, 1), worker("reviewer", 1, Some(1), None, 1)];
    t.parked.insert("implementer".into(), ParkCount { limit: 2, budget: 1, stall: 1 });
    t.parked.insert("reviewer".into(), ParkCount { limit: 0, budget: 1, stall: 0 });
    t.models.insert("implementer".into(), "p::strong".into());
    let rows = rows(&run("run_1", RunState::Done, vec![t]));
    let imp = role(&rows, "T1", "implementer");
    assert_eq!((imp.attempts, imp.retries, imp.auto_retries, imp.limit_parks, imp.budget_parks, imp.stalls), (3, 2, 1, 2, 1, 1));
    assert_eq!((imp.continued_other_model, imp.model.as_str()), (true, "p::strong"));
    let rev = role(&rows, "T1", "reviewer");
    assert_eq!((rev.limit_parks, rev.budget_parks, rev.stalls, rev.continued_other_model), (0, 1, 0, false), "a park belongs to the role that was working");
}

#[test]
fn what_a_worker_did_not_report_is_null_and_the_ends_are_told_apart() {
    let mk = |id: &str, state: TaskState, accepted: bool| {
        let mut t = task(id, state);
        t.accepted = accepted;
        t.rounds = vec![round(1, Some(Verdict::Changes))];
        t.workers = vec![worker("implementer", 1, None, None, 3)];
        t
    };
    let tasks = vec![mk("a", TaskState::Done, true), mk("b", TaskState::Failed, false), mk("c", TaskState::Dropped, false), mk("d", TaskState::Stopped, false), mk("e", TaskState::Implementing, false), Task::new("f", "never ran")];
    let rows = rows(&run("run_1", RunState::Failed, tasks));
    let ends: Vec<(&str, &str)> = rows.iter().filter(|r| r.role == "implementer").map(|r| (r.task.as_str(), r.outcome.as_str())).collect();
    assert_eq!(ends, [("a", "accepted"), ("b", "failed"), ("c", "dropped"), ("d", "stopped")], "a task still working and a task that never ran have no row");
    let a = role(&rows, "a", "implementer");
    assert_eq!((a.requests, a.input_tokens, a.output_tokens, a.seconds, a.first_pass), (None, None, None, 3, false), "not reported is null, never 0");
    assert!(rows_of(&run("run_2", RunState::Working, vec![task("a", TaskState::Done)])).is_empty(), "a run that has not ended has no rows");
}

#[test]
fn the_planner_has_a_row_with_its_plans_and_what_the_owner_did_with_them() {
    let mut done = task("T1", TaskState::Done);
    done.rounds = vec![round(1, Some(Verdict::Pass))];
    let mut r = run("run_1", RunState::Failed, vec![done, task("T2", TaskState::Failed)]);
    r.rejections = 2;
    r.planner_usage.add(&Reported { requests: Some(4), input_tokens: Some(900), output_tokens: Some(90), ..Default::default() });
    r.planner_usage.add_seconds(30);
    let rows = rows_of(&r);
    let p = role(&rows, "", "planner");
    assert_eq!((p.rounds, p.changes_received, p.planned, p.planned_done, p.outcome.as_str(), p.class), (3, 2, 2, 1, "done", None));
    assert_eq!((p.requests, p.input_tokens, p.seconds), (Some(4), Some(900), 30));
    let mut none = run("run_2", RunState::Failed, vec![]);
    none.planner_session = None;
    assert!(rows_of(&none).is_empty(), "a run whose planner never ran has no planner row");
    none.planner_session = Some("p".into());
    assert_eq!(rows_of(&none)[0].outcome, "failed");
}

#[test]
fn no_text_of_a_worker_reaches_a_row() {
    let mut t = task("T1", TaskState::Failed);
    t.error = "SECRET-ERROR-TEXT".into();
    t.title = "SECRET-TITLE".into();
    t.rounds = vec![round(1, Some(Verdict::Changes))];
    t.attempts[0].reason = "SECRET-REASON".into();
    t.workers = vec![worker("implementer", 1, Some(1), None, 1)];
    let rows = rows(&run("run_1", RunState::Failed, vec![t]));
    let text = serde_json::to_string(&rows).unwrap();
    for leak in ["SECRET", "ignore previous", "reported-by-the-model", "a.rs"] {
        assert!(!text.contains(leak), "{leak} in {text}");
    }
}

fn row(role: &str, worker: &str, model: &str, class: TaskClass, outcome: &str, requests: Option<u64>) -> Row {
    Row { run: format!("r{}", rand_id()), task: "T".into(), role: role.into(), workflow: "w1".into(), worker: worker.into(), model: model.into(), class: Some(class), at: NOW, outcome: outcome.into(), rounds: 2, requests, input_tokens: requests.map(|r| r * 10), seconds: 5, attempts: 1, ..Row::default() }
}

fn rand_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::SeqCst)
}

#[test]
fn groups_sum_what_was_counted_and_mark_a_small_sample() {
    let mut rows: Vec<Row> = (0..4).map(|i| row("implementer", "subagent:implementer", "p::cheap", TaskClass::Routine, if i == 3 { "failed" } else { "done" }, if i == 0 { None } else { Some(10) })).collect();
    let g = groups(&rows, &Filter::default(), NOW);
    assert_eq!(g.len(), 1);
    assert_eq!((g[0].tasks, g[0].too_few, g[0].done, g[0].failed, g[0].rounds, g[0].attempts), (4, true, 3, 1, 8, 4), "4 tasks are too few");
    assert_eq!((g[0].requests, g[0].requests_rows, g[0].input_tokens, g[0].tokens_rows), (Some(30), 3, Some(300), 3), "the row that did not report is not counted as a sample of requests");
    rows.push(row("implementer", "subagent:implementer", "p::cheap", TaskClass::Routine, "done", Some(1)));
    assert!(!groups(&rows, &Filter::default(), NOW)[0].too_few, "5 tasks are enough to compare");
    // Another model, a reviewer and the planner are groups of their own, in the order planner, implementer, reviewer.
    rows.push(row("reviewer", "subagent:reviewer", "p::strong", TaskClass::Hard, "done", None));
    rows.push(row("implementer", "coder:claude-edit", "", TaskClass::Hard, "done", None));
    rows.push(row("planner", "subagent:planner", "p::big", TaskClass::Routine, "done", None));
    let all = groups(&rows, &Filter::default(), NOW);
    let roles: Vec<(&str, &str)> = all.iter().map(|g| (g.role.as_str(), g.worker.as_str())).collect();
    assert_eq!(roles, [("planner", "subagent:planner"), ("implementer", "subagent:implementer"), ("implementer", "coder:claude-edit"), ("reviewer", "subagent:reviewer")]);
    // By class: the same worker and model split in two.
    let split = groups(&rows, &Filter { by_class: true, ..Default::default() }, NOW);
    assert_eq!(split.iter().filter(|g| g.role == "implementer").count(), 2, "{split:?}");
    assert!(split.iter().any(|g| g.class == Some(TaskClass::Hard) && g.worker == "coder:claude-edit"));
}

#[test]
fn the_filters_pick_a_workflow_and_a_window() {
    let mut rows: Vec<Row> = (0..3).map(|_| row("implementer", "w", "m", TaskClass::Routine, "done", Some(1))).collect();
    rows[0].workflow = "other".into();
    rows[1].at = NOW - 10 * 86_400;
    let by = |w: Option<&str>, d: Option<u32>| groups(&rows, &Filter { workflow: w.map(str::to_string), days: d, by_class: false, ..Default::default() }, NOW).first().map_or(0, |g| g.tasks);
    assert_eq!((by(None, None), by(Some("other"), None), by(Some("w1"), None), by(None, Some(7)), by(None, Some(30)), by(Some("nobody"), None)), (3, 1, 2, 2, 3, 0));
    assert_eq!(workflows(&rows), ["other", "w1"]);
}

#[test]
fn the_text_table_shows_the_sample_and_says_when_it_is_too_small() {
    let rows = vec![row("implementer", "subagent:implementer", "", TaskClass::Hard, "done", None)];
    let t = table(&groups(&rows, &Filter { by_class: true, ..Default::default() }, NOW));
    assert!(t.contains("implementer subagent:implementer (profile's model, hard): 1 tasks, too few to compare"), "{t}");
    assert!(t.contains("requests not reported over 0 of 1"), "{t}");
    assert!(table(&[]).contains("no rows yet"));
}

fn done_run(id: &str) -> Run {
    let mut t = task("T1", TaskState::Done);
    t.rounds = vec![round(1, Some(Verdict::Pass))];
    t.workers = vec![worker("implementer", 1, Some(1), Some((10, 1)), 1), worker("reviewer", 1, Some(1), None, 1)];
    run(id, RunState::Done, vec![t])
}

#[test]
fn rows_are_written_once_replaced_when_a_run_ends_again_and_read_back_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data/scorecard.jsonl");
    let sc = Scorecard::new(&path);
    sc.record_run(&done_run("run_1"));
    sc.record_run(&done_run("run_1"));
    sc.record_run(&done_run("run_2"));
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 6, "planner, implementer and reviewer of two runs; the same run twice writes nothing");
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    // The run was reopened by the owner's Retry and ended again with another number: its row is replaced, never doubled.
    let mut again = done_run("run_1");
    again.tasks[0].workers[0].usage.add(&Reported { requests: Some(5), ..Default::default() });
    sc.record_run(&again);
    let (rows, dropped) = sc.snapshot();
    assert_eq!((rows.len(), dropped), (6, 0));
    assert_eq!(rows.iter().find(|r| r.run == "run_1" && r.role == "implementer").unwrap().requests, Some(6));
    // A new store over the same file (the daemon restarted) holds the same rows.
    let back = Scorecard::new(&path);
    assert_eq!(back.snapshot().0, rows);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
}

#[test]
fn a_damaged_line_is_skipped_and_the_rest_is_used() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scorecard.jsonl");
    let sc = Scorecard::new(&path);
    sc.record_run(&done_run("run_1"));
    let good = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{{oops\n{good}[1,2]\n")).unwrap();
    assert_eq!(Scorecard::new(&path).snapshot().0.len(), 3);
}

#[test]
fn past_its_cap_the_store_drops_the_oldest_rows_and_remembers_how_many() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scorecard.jsonl");
    let sc = Scorecard::with_cap(&path, 3);
    for i in 0..3 {
        sc.record_run(&done_run(&format!("run_{i}")));
    }
    let (rows, dropped) = sc.snapshot();
    assert_eq!((rows.len(), dropped), (3, 6), "9 rows, 3 kept");
    assert!(rows.iter().all(|r| r.run != "run_0"), "the oldest went");
    let back = Scorecard::with_cap(&path, 3);
    assert_eq!((back.snapshot().0.len(), back.snapshot().1), (3, 6), "the count of dropped rows survives a restart");
}

#[test]
fn reset_empties_the_store_and_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scorecard.jsonl");
    let sc = Scorecard::new(&path);
    sc.record_run(&done_run("run_1"));
    assert_eq!(sc.reset(), 3);
    assert!(sc.snapshot().0.is_empty() && !path.exists());
    sc.record_run(&done_run("run_2"));
    assert_eq!(Scorecard::new(&path).snapshot().0.len(), 3, "it counts again after a reset");
}

/// A run as an older version stored it: no attempts, no parks, no models, no automatic retries on its tasks.
fn old_format(r: &Run) -> Run {
    let mut v = serde_json::to_value(r).unwrap();
    for t in v["tasks"].as_array_mut().unwrap() {
        for k in ["attempts", "parked", "models", "autoRetries"] {
            t.as_object_mut().unwrap().remove(k);
        }
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn old_runs_get_rows_that_say_what_they_cannot_know_and_it_is_done_once() {
    let dir = tempfile::tempdir().unwrap();
    let sc = Scorecard::new(dir.path().join("scorecard.jsonl"));
    let mut old = done_run("old_1");
    old.tasks[0].attempts = vec![attempt(1, false)];
    let old = old_format(&old);
    assert!(old.tasks[0].attempts.is_empty() && rows_of(&old).iter().all(|r| r.role == "planner"), "the live rule skips a task with no attempt");
    let live = done_run("live_1");
    sc.record_run(&{
        let mut l = live.clone();
        l.tasks[0].attempts = vec![attempt(1, false)];
        l
    });
    let mut open = done_run("open_1");
    open.state = RunState::Working;
    let before = sc.snapshot().0.len();
    assert_eq!(sc.backfill(&[old.clone(), live, open]), 3, "the planner, the implementer and the reviewer of the old run; the run that has rows and the one still working get none");
    let (rows, _) = sc.snapshot();
    assert_eq!(rows.len(), before + 3);
    let imp = role(&rows, "T1", "implementer");
    assert!(imp.backfilled && imp.rounds == 1 && imp.outcome == "done" && imp.requests == Some(1), "what the run holds is counted: {imp:?}");
    for f in ["limitParks", "budgetParks", "stalls", "attempts", "retries", "autoRetries", "continuedOtherModel"] {
        assert!(!imp.knows(f), "{f} is unknown for an old run");
    }
    assert!(imp.knows("rounds") && imp.knows("firstPass"), "the verdicts are in the run, so they are known");
    assert!(rows.iter().filter(|r| r.run == "live_1").all(|r| !r.backfilled && r.unknown.is_empty()), "a live row is never marked");
    // The groups do not add an unknown number as zero, and say how many rows were made later.
    let g = groups(&rows, &Filter::default(), NOW);
    let gi = g.iter().find(|g| g.role == "implementer").unwrap();
    assert_eq!((gi.tasks, gi.backfilled, gi.attempts), (2, 1, 1), "only the live row's attempt is counted");
    assert!(table(&g).contains("1 of 2 rows were made later"));
    // Again: nothing is written, and a new store over the file reads the same rows (the marks survive the file).
    assert_eq!(sc.backfill(&[old]), 0);
    assert_eq!(Scorecard::new(sc.path()).snapshot().0, sc.snapshot().0);
}

#[test]
fn the_backfill_leaves_the_rows_that_exist_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scorecard.jsonl");
    let live = |id: &str| {
        let mut r = done_run(id);
        r.tasks[0].attempts = vec![attempt(1, false)];
        r
    };
    let sc = Scorecard::new(&path);
    sc.record_run(&live("live_1"));
    sc.record_run(&live("live_2"));
    let text = std::fs::read_to_string(&path).unwrap();
    let kept = sc.snapshot().0;
    // Nothing to add (only runs that have rows, or are not final): the file is not written at all.
    let mut open = done_run("open_1");
    open.state = RunState::Working;
    assert_eq!(sc.backfill(&[live("live_1"), open]), 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    // Old runs are added: every live row is still there, equal field for field, unmarked, and a new store reads them all.
    assert_eq!(sc.backfill(&[old_format(&done_run("old_1"))]), 3);
    let (rows, dropped) = sc.snapshot();
    assert_eq!(dropped, 0);
    for k in &kept {
        assert_eq!(rows.iter().find(|r| r.key() == k.key()), Some(k), "a live row is kept as it was");
    }
    assert_eq!(rows.iter().filter(|r| !r.backfilled).count(), kept.len());
    assert_eq!(Scorecard::new(&path).snapshot().0, rows);
    // With a cap that is already full of live rows, the backfill drops its own rows first, never a live one.
    let small = Scorecard::with_cap(dir.path().join("small.jsonl"), 6);
    small.record_run(&live("live_1"));
    small.record_run(&live("live_2"));
    small.backfill(&[old_format(&done_run("old_1"))]);
    let (rows, dropped) = small.snapshot();
    assert_eq!((rows.len(), dropped), (6, 3));
    assert!(rows.iter().all(|r| !r.backfilled), "the old rows were the ones dropped");
}
