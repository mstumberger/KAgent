//! The gate in the desk's build (factory.md section 11.5, workflows.md section 16.9): a project with `scripts/gate.sh` has its command
//! approved once and the ticket is `in_review` when the build is done and the gate passed (the note says so); until it is approved the
//! ticket is not in review; a gate that did not pass keeps a finished run out of review; a project without one says "no gate".

use std::sync::Arc;

use kagent_core::workflow::checks::{CheckOutcome, SandboxMode};
use kagent_core::workflow::RunState;

use super::go::Caller;
use super::tests_go::{build_rig_engine, state};
use super::Phase;
use crate::tickets::{Kind, State};

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]).args(args).current_dir(dir).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

/// The project holds a gate that prints two steps and passes.
fn put_gate(project: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(project.join("scripts")).unwrap();
    let path = project.join("scripts/gate.sh");
    std::fs::write(&path, "#!/bin/sh\necho '[gate] hygiene    ok       0s  3 added lines'\necho '[gate] tests      ok       9s  12 tests passed'\necho '[gate] PASSED'\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(project, &["add", "scripts/gate.sh"]);
    git(project, &["commit", "-q", "-m", "gate"]);
}

#[tokio::test]
async fn a_build_is_in_review_only_after_the_gate_passed_and_the_owner_approved_its_command() {
    let (r, engine) = build_rig_engine().await;
    put_gate(&r.project);
    let project = std::fs::canonicalize(&r.project).unwrap().to_string_lossy().to_string();
    // The test runs the owner's gate as he would after choosing "not sandboxed" (the sandbox has its own tests).
    engine.approvals().unwrap().set_policy(&project, SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let view = r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    let run_id = view.build_run.clone().unwrap();
    // Waiting for the approval of the gate's command: nothing has passed, so the ticket is not in review.
    let run = engine.get(&run_id).unwrap();
    assert_eq!(run.state, RunState::AwaitingChecks);
    assert_eq!(run.pending_checks.len(), 1);
    assert_eq!(run.pending_checks[0].argv, ["scripts/gate.sh", "--fast"]);
    state(&r, &t.key, State::InProgress).await;
    assert!(r.notes(&t.key).iter().any(|n| n.contains("approve its check commands")), "{:?}", r.notes(&t.key));
    let hashes: Vec<String> = run.pending_checks.iter().map(|p| p.hash.clone()).collect();
    engine.approve_checks(&run_id, &hashes).unwrap();
    state(&r, &t.key, State::InReview).await;
    let done = engine.get(&run_id).unwrap();
    assert_eq!(done.state, RunState::Done);
    let g = &done.tasks[0].rounds.last().unwrap().checks[0];
    assert_eq!((g.name.as_str(), g.outcome, g.lines.len()), ("gate", CheckOutcome::Passed, 3), "{g:?}");
    assert!(r.notes(&t.key).iter().any(|n| n.contains("Gate: passed (2 steps).")), "{:?}", r.notes(&t.key));
}

#[tokio::test]
async fn a_finished_run_whose_gate_did_not_pass_is_not_put_in_review() {
    let (r, engine) = build_rig_engine().await;
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let view = r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    let run_id = view.build_run.clone().unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while engine.get(&run_id).unwrap().state != RunState::Done {
        assert!(std::time::Instant::now() < end, "the run never ended: {:?}", engine.get(&run_id).unwrap().state);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    while !r.notes(&t.key).iter().any(|n| n.contains("The build is done: read the diff")) {
        assert!(std::time::Instant::now() < end, "the ticket never followed the run: {:?}", r.notes(&t.key));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // The same finished run with a gate result that is not a pass (a definition whose gate is informational can end done like this).
    let mut run = engine.get(&run_id).unwrap();
    assert_eq!(run.state, RunState::Done);
    let round = run.tasks[0].rounds.last_mut().unwrap();
    let mut g = round.checks[0].clone();
    assert_eq!(g.outcome, CheckOutcome::NoGate, "the project has no gate");
    g.outcome = CheckOutcome::Failed;
    g.exit_code = Some(1);
    g.lines = vec!["[gate] clippy     FAIL    3s  1 finding".into()];
    round.checks[0] = g;
    let sync = crate::runs::tickets::TicketSync::new(r.tickets.clone(), Arc::clone(&engine));
    sync.sync(&run);
    assert_eq!(r.tickets.get(&t.key).unwrap().state, State::Backlog);
    let notes = r.notes(&t.key);
    assert!(notes.iter().any(|n| n.contains("it is not in review") && n.contains("the gate did not pass") && n.contains("[gate] clippy     FAIL")), "{notes:?}");
}
