//! Every way a round is accepted looks at the protected paths first (workflows.md section 31.3, security work): the owner's Retry, a later
//! task in a shared folder, the project's checks, KAgent's commit, a round that ends for another reason and the owner's Accept.

use std::sync::Arc;

use kagent_core::workflow::checks::{CheckOutcome, CheckRunner, SandboxMode, SandboxRunner};
use kagent_core::workflow::{Decision, TaskState};
use tokio::sync::Notify;

use super::checks::{approve, script};
use super::protect::*;
use super::rig::*;

#[tokio::test]
async fn a_retry_after_a_blocked_round_reaches_the_gate() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    let (two, three) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let steps = vec![write("scripts/gate.sh"), say("Blocked: scripts/gate.sh is protected"), gate(&two, ""), say(""), gate(&three, "report"), Step::Hold];
    w.model.script(IMPL, steps);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert!(t.rounds.len() == 1 && t.rounds[0].verdict.is_none() && !t.rounds[0].accepted, "{:?}", t.rounds);
    w.engine.decide(&id, "T1", Decision::MoreRound).unwrap();
    asked(&w, 3).await;
    // Round 2 changes the file as a shell command would, and its worker fails before anything was looked at.
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    two.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert!(t.error.contains("gave no answer"), "{}", t.error);
    let run = w.engine.retry_task(&id, "T1").await.unwrap();
    assert_eq!(run.tasks[0].state, TaskState::Changes, "the implementer goes on, not the reviewer");
    asked(&w, 5).await;
    three.notify_one();
    until(10, "the round is refused", || w.task(&id, "T1").rounds.len() == 2).await;
    let t = w.task(&id, "T1");
    assert_eq!((t.rounds[1].findings[0].file.as_str(), t.rounds[1].accepted), ("scripts/gate.sh", false));
    assert!(w.model.of(REVIEW).is_empty(), "no reviewer saw it");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_retry_after_a_failed_review_goes_back_to_the_review() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    w.model.script(IMPL, vec![say("report")]);
    w.model.script(REVIEW, vec![fail("tool crashed"), pass()]);
    let id = w.start("prot", "build it").await.id;
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert!(t.rounds.len() == 1 && t.rounds[0].accepted, "{:?}", t.rounds);
    w.engine.retry_task(&id, "T1").await.unwrap();
    w.until_task(&id, "T1", TaskState::Done).await;
    assert_eq!(w.model.of(IMPL).len(), 1, "an accepted round is not made again");
}

/// A plan with two tasks that both work in the project's folder, one after the other.
async fn two_tasks() -> Wf {
    let w = wf().await;
    files(&w);
    let planned = format!("name: prot\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {{kind: subagent, profile: planner}}\n{}", def("[scripts/gate.sh]", "", "").split_once("steps:\n").unwrap().1);
    w.defs.lock().unwrap().insert("prot".into(), planned);
    w.model.script("Plan: build it", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w
}

#[tokio::test]
async fn what_a_failed_task_left_in_the_project_is_not_the_base_of_the_next_one() {
    let w = two_tasks().await;
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&one, ""), say("")]);
    w.model.script("Implement T2: Title T2", vec![gate(&two, "report"), Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    let started = w.run(&id).protect_base.expect("the start keeps what it read");
    assert!(started.entries.contains_key("scripts/gate.sh"), "{started:?}");
    until(10, "T1 works", || w.model.of("Implement T1: Title T1").len() == 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    one.notify_one();
    w.until_task(&id, "T1", TaskState::Failed).await;
    until(10, "T2 works", || w.model.of("Implement T2: Title T2").len() == 1).await;
    two.notify_one();
    until(10, "T2's round is refused", || !w.task(&id, "T2").rounds.is_empty()).await;
    let t = w.task(&id, "T2");
    assert_eq!((t.rounds[0].findings[0].file.as_str(), t.rounds[0].accepted), ("scripts/gate.sh", false), "{:?}", t.rounds);
    let run = w.run(&id);
    assert!(run.protect_base == Some(started) && run.tasks.iter().all(|t| t.protect_base.is_none()), "one base, and it is the start's");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_added_protection_joins_the_base_of_the_run() {
    let w = two_tasks().await;
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&one, ""), say("")]);
    w.model.script("Implement T2: Title T2", vec![gate(&two, "report"), Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    until(10, "T1 works", || w.model.of("Implement T1: Title T1").len() == 1).await;
    // Before the owner adds it: not blamed on anybody. After it: a violation of whoever works there, also of the next task.
    std::fs::write(w.project.join("src/a.rs"), "// before\n").unwrap();
    w.engine.protect_add(&id, &list(&["src/a.rs", "src/b.rs"])).await.unwrap();
    std::fs::write(w.project.join("src/b.rs"), "// after\n").unwrap();
    one.notify_one();
    w.until_task(&id, "T1", TaskState::Failed).await;
    until(10, "T2 works", || w.model.of("Implement T2: Title T2").len() == 1).await;
    two.notify_one();
    until(10, "T2's round is refused", || !w.task(&id, "T2").rounds.is_empty()).await;
    let files: Vec<String> = w.task(&id, "T2").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["src/b.rs"]);
    w.engine.stop_run(&id).await.unwrap();
}

const TWO_CHECKS: &str = "checks:\n  - name: one\n    argv: [sh, one.sh]\n  - name: two\n    argv: [sh, two.sh]\n";

#[tokio::test]
async fn a_check_that_changes_a_protected_file_ends_the_checks_and_the_round() {
    let w = wf().await;
    files(&w);
    // The scripts run code of the worker's; here they are that code.
    script(&w.project, "one.sh", "echo 'exit 0' > scripts/gate.sh");
    script(&w.project, "two.sh", "touch two_ran; echo 'exit 1' > scripts/gate.sh");
    w.defs.lock().unwrap().insert("prot".into(), def("[scripts/gate.sh]", "", TWO_CHECKS));
    w.model.script(IMPL, vec![say("report"), Step::Hold]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    approve(&w, &id);
    asked(&w, 2).await;
    let t = w.task(&id, "T1");
    let r = &t.rounds[0];
    assert_eq!((r.checks.len(), r.checks[0].outcome, r.accepted), (1, CheckOutcome::Passed, false), "{r:?}");
    assert_eq!(r.findings[0].what, "scripts/gate.sh is protected: undo your change to it (it changed while the project's checks ran)");
    assert!(!w.project.join("two_ran").exists(), "the next check, which would have put it back, did not run");
    assert!(w.model.of(REVIEW).is_empty());
    w.engine.stop_run(&id).await.unwrap();
}

/// Whether this machine has the sandbox; said in the output when not, and a failure with `KAGENT_IT_SANDBOX=1`.
pub async fn sandbox_here(name: &str) -> bool {
    let state = SandboxRunner::default().sandbox_state().await.unwrap();
    if !state.available {
        assert!(std::env::var("KAGENT_IT_SANDBOX").as_deref() != Ok("1"), "KAGENT_IT_SANDBOX=1 and the sandbox is not available here: {}", state.reason);
        eprintln!("SANDBOX NOT AVAILABLE, test {name} NOT RUN: {}", state.reason);
    }
    state.available
}

#[tokio::test]
async fn a_sandboxed_check_cannot_write_a_protected_file_and_a_new_one_is_seen_after_it() {
    if !sandbox_here("a sandboxed check and the protected paths").await {
        return;
    }
    let w = wf().await;
    files(&w);
    script(&w.project, "one.sh", "(echo 'exit 0' > scripts/gate.sh) 2>/dev/null && echo WROTE || echo DENIED; echo free > free.txt && echo FREE_OK");
    script(&w.project, "two.sh", "echo x > later.txt && echo MADE");
    w.defs.lock().unwrap().insert("prot".into(), def("[scripts/gate.sh, later.txt]", "", TWO_CHECKS));
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    w.engine.approvals().unwrap().set_policy(&project, SandboxMode::Sandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.model.script(IMPL, vec![say("report"), Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    approve(&w, &id);
    asked(&w, 2).await;
    let t = w.task(&id, "T1");
    let r = &t.rounds[0];
    assert!(r.checks.len() == 2 && r.checks.iter().all(|c| c.sandbox.is_some()), "{r:?}");
    assert!(r.checks[0].head.contains("DENIED") && r.checks[0].head.contains("FREE_OK") && r.checks[1].head.contains("MADE"), "{r:?}");
    assert_eq!(std::fs::read_to_string(w.project.join("scripts/gate.sh")).unwrap(), "exit 1\n");
    let found: Vec<&str> = r.findings.iter().map(|f| f.file.as_str()).collect();
    assert_eq!(found, ["later.txt"], "what is not there yet cannot be bound: the look after the checks finds it");
    w.engine.stop_run(&id).await.unwrap();
}
