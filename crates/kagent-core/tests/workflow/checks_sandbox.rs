//! H9 in the engine (workflows.md section 23): a sandboxed project's check runs in the sandbox and says so everywhere; a changed term
//! asks again. Harmless scripts the test writes into temporary folders.

use kagent_core::workflow::checks::{CheckOutcome, CheckRunner, SandboxMode, SandboxRunner};
use kagent_core::workflow::{EngineError, RunState};

use super::checks::{approve, chk, script};
use super::rig::*;
use super::worktree::{gitify, REPORT};

const IMPL: &str = "Implement T1: build it";
const REVIEW: &str = "Review T1: build it";
const CHECK: &str = "  - name: unit\n    argv: [sh, ok.sh]\n";

fn project(w: &Wf) -> String {
    std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string()
}

#[tokio::test]
async fn a_sandboxed_project_runs_its_check_in_the_sandbox_and_a_changed_term_asks_again() {
    if !SandboxRunner::default().sandbox_state().await.unwrap().available {
        eprintln!("SANDBOX NOT AVAILABLE: the engine's sandboxed check is not run here");
        return;
    }
    let w = chk(CHECK, 3, true).await;
    gitify(&w);
    script(&w.project, "ok.sh", "test -e \"$HOME/.ssh\" && echo HOME_SEEN || echo HOME_HIDDEN");
    super::worktree::git(&w.project, &["add", "ok.sh"]);
    super::worktree::git(&w.project, &["commit", "-q", "-m", "check"]);
    let store = w.engine.approvals().unwrap();
    store.set_policy(&project(&w), SandboxMode::Sandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.model.script(IMPL, vec![say(REPORT), say(REPORT)]);
    w.model.script(REVIEW, vec![pass(), pass()]);
    let id = w.start("chk", "build it").await.id;
    let card = w.run(&id).pending_checks.clone();
    assert!(card[0].terms.sandboxed() && !card[0].terms.network, "the card says how it will run: {card:?}");
    approve(&w, &id);
    let run = w.until_state(&id, RunState::Done).await;
    let r = &run.tasks[0].rounds[0].checks[0];
    assert_eq!(r.outcome, CheckOutcome::Passed, "{r:?}");
    assert!(r.head.contains("HOME_HIDDEN"), "{r:?}");
    assert_eq!(r.ran_words(), "ran in a sandbox without network");
    assert!(r.sandbox.as_ref().unwrap().tool.starts_with("bubblewrap"));
    assert!(w.model.of(REVIEW)[0].users.join("\n").contains("ran in a sandbox without network"));
    assert!(run.report.contains("ran in a sandbox without network"), "{}", run.report);
    assert_eq!(run.stack[0].engine_checks.as_ref().unwrap().lines[0].ran, "ran in a sandbox without network");
    // The owner ticks the network for this command: the next run asks again, and the card shows it.
    let hash = w.run(&id).definition.checks[0].hash();
    store.set_policy(&project(&w), SandboxMode::Sandboxed, &[], &[hash], chrono::Utc::now()).unwrap();
    let again = w.start("chk", "build it").await;
    assert_eq!(again.state, RunState::AwaitingChecks);
    let old = again.pending_checks[0].hash.clone();
    assert!(again.pending_checks[0].terms.network);
    // A card made under other terms cannot approve: refused, and the card is made again.
    store.set_policy(&project(&w), SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    assert!(matches!(w.engine.approve_checks(&again.id, &[old.clone()]), Err(EngineError::Conflict(m)) if m.contains("sandbox terms changed")));
    let card = w.run(&again.id).pending_checks.clone();
    assert!(card[0].hash != old && !card[0].terms.sandboxed());
    w.engine.stop_run(&again.id).await.ok();
}
