//! The gate as a check (workflows.md section 16.9, factory.md section 11.5): a check named `gate` runs the project's `scripts/gate.sh`;
//! a project without it has no gate; the gate's line per step is recorded as facts; the verdict of a run follows the last round.

use kagent_core::workflow::checks::gate::{self, Verdict};
use kagent_core::workflow::checks::CheckOutcome;
use kagent_core::workflow::{RunState, TaskState};

use super::checks::{approve, chk, script};
use super::rig::*;
use super::worktree::REPORT;

const IMPL: &str = "Implement T1: build it";
const REVIEW: &str = "Review T1: build it";
const GATE: &str = "  - name: gate\n    argv: [scripts/gate.sh, --fast]\n";

fn put_gate(w: &Wf, body: &str) {
    std::fs::create_dir_all(w.project.join("scripts")).unwrap();
    script(&w.project.join("scripts"), "gate.sh", body);
}

#[tokio::test]
async fn a_gate_that_passes_is_recorded_with_its_lines_and_the_run_has_the_verdict_passed() {
    let w = chk(GATE, 3, false).await;
    put_gate(&w, "echo '[gate] hygiene    ok       0s  3 added lines'; echo 'noise the gate printed'; echo '[gate] clippy     ok      40s  0 findings, 0 known'; echo '[gate] PASSED; left out: format'");
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("chk", "build it").await.id;
    assert_eq!(w.run(&id).state, RunState::AwaitingChecks, "the gate is a command like any other: the owner approves it once");
    approve(&w, &id);
    let run = w.until_state(&id, RunState::Done).await;
    let g = &run.tasks[0].rounds[0].checks[0];
    assert_eq!((g.name.as_str(), g.outcome), ("gate", CheckOutcome::Passed));
    assert_eq!(g.lines, ["[gate] hygiene    ok       0s  3 added lines", "[gate] clippy     ok      40s  0 findings, 0 known", "[gate] PASSED; left out: format"], "only the gate's own lines are facts");
    assert_eq!(gate::verdict(&run), Verdict::Passed { steps: 2 });
    assert_eq!(gate::words(&gate::verdict(&run)), "the gate passed (2 steps)");
}

#[tokio::test]
async fn a_project_without_a_gate_has_no_gate_and_nothing_is_asked_or_failed() {
    let w = chk(GATE, 3, false).await;
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass()]);
    let run = w.start("chk", "build it").await;
    assert_eq!(run.state, RunState::Working, "no script, so nothing to approve");
    assert!(run.pending_checks.is_empty());
    let run = w.until_state(&run.id, RunState::Done).await;
    let g = &run.tasks[0].rounds[0].checks[0];
    assert_eq!(g.outcome, CheckOutcome::NoGate);
    assert!(!g.blocks(), "no gate is not a failure");
    assert_eq!(gate::verdict(&run), Verdict::NoGate);
    assert!(run.report.contains("no gate"), "{}", run.report);
    assert!(w.model.of(REVIEW)[0].users.join("\n").contains("no gate"), "the reviewer is told");
}

#[tokio::test]
async fn a_required_gate_that_fails_goes_back_and_a_gate_that_is_not_required_cannot_make_the_run_pass() {
    let w = chk(GATE, 2, false).await;
    put_gate(&w, "echo '[gate] clippy     FAIL    3s  1 finding'; exit 1");
    w.model.script(IMPL, vec![say(REPORT), fixed(REPORT, "f1")]);
    let id = w.start("chk", "build it").await.id;
    approve(&w, &id);
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    let run = w.run(&id);
    assert!(matches!(gate::verdict(&run), Verdict::Failed(why) if why.contains("task T1: the gate failed: exit status 1")));
    // The same gate, informational: the run is done and the verdict still says it did not pass.
    let w = chk("  - name: gate\n    argv: [scripts/gate.sh]\n    required: false\n", 3, false).await;
    put_gate(&w, "echo '[gate] tests      FAIL    9s  1 failed'; exit 1");
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("chk", "build it").await.id;
    approve(&w, &id);
    let run = w.until_state(&id, RunState::Done).await;
    assert!(matches!(gate::verdict(&run), Verdict::Failed(_)), "{:?}", gate::verdict(&run));
    assert_eq!(gate::lines_of_run(&run), ["[gate] tests      FAIL    9s  1 failed"]);
}

#[test]
fn only_the_gates_own_lines_are_kept_once_and_bounded() {
    let head = "[gate] a ok\nother\n[gate] b ok\n";
    let tail = "[gate] b ok\n[gate] c\u{7}ok\n";
    assert_eq!(gate::lines_of(head, tail), ["[gate] a ok", "[gate] b ok", "[gate] cok"]);
    let many: String = (0..40).map(|i| format!("[gate] step {i}\n")).collect();
    assert_eq!(gate::lines_of(&many, "").len(), 24);
    let long = format!("[gate] {}", "x".repeat(500));
    assert_eq!(gate::lines_of(&long, "")[0].chars().count(), 200);
}
