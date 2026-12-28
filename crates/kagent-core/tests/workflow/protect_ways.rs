//! Every way a round is accepted looks at the protected paths first (workflows.md section 31.3, security work): the owner's Retry, a later
//! task in a shared folder, the project's checks, KAgent's commit, a round that ends for another reason and the owner's Accept.

use std::sync::Arc;

use kagent_core::workflow::checks::{CheckOutcome, CheckRunner, SandboxMode, SandboxRunner};
use kagent_core::workflow::{Decision, EngineError, RunState, TaskState};
use tokio::sync::Notify;

use super::checks::{approve, script};
use super::protect::*;
use super::protect_add::{list, restarted};
use super::rig::*;
use super::worktree::{git, gitify};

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
    w.engine.decide(&id, "T1", Decision::MoreRound).await.unwrap();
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
        // Not `eprintln!`: the test program keeps that back for a test that passes, and this one did not run.
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "SANDBOX NOT AVAILABLE, test {name} NOT RUN: {}", state.reason);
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

#[tokio::test]
async fn a_commit_that_hides_a_protected_change_is_not_accepted() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("prot".into(), def("[README.md]", "    isolation: worktree\n", ""));
    gitify(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    let tree = std::path::PathBuf::from(w.task(&id, "T1").worktree.unwrap().path);
    // Staged, put back in the folder, and hidden from git's look at the folder: KAgent's `add --all` keeps what is staged.
    std::fs::write(tree.join("README.md"), "the worker's\n").unwrap();
    git(&tree, &["add", "README.md"]);
    std::fs::write(tree.join("README.md"), "hello\n").unwrap();
    git(&tree, &["update-index", "--skip-worktree", "README.md"]);
    one.notify_one();
    asked(&w, 2).await;
    let t = w.task(&id, "T1");
    let r = &t.rounds[0];
    assert!(r.commit.is_some() && !r.accepted, "{r:?}");
    assert_eq!(git(&tree, &["show", "HEAD:README.md"]), "the worker's", "the commit is what a merge would take");
    assert_eq!(r.findings[0].what, "README.md is protected: undo your change to it (the commit of the round holds another content)");
    assert!(w.model.of(REVIEW).is_empty());
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_change_from_before_the_owner_protected_it_may_be_committed_in_a_worktree() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "    isolation: worktree\n", ""));
    gitify(&w);
    let one = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&one, "report")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 1).await;
    let tree = std::path::PathBuf::from(w.task(&id, "T1").worktree.unwrap().path);
    std::fs::write(tree.join("README.md"), "changed before\n").unwrap();
    w.engine.protect_add(&id, &list(&["README.md"])).await.unwrap();
    one.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[0].rounds[0].accepted && run.tasks[0].rounds[0].commit.is_some(), "{:?}", run.tasks[0].rounds);
}

#[tokio::test]
async fn an_unanswered_round_names_the_protected_change_and_an_accept_is_refused_until_it_was_named() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    let two = Arc::new(Notify::new());
    w.model.script(IMPL, vec![say("report 1"), gate(&two, "no answer to the findings"), say("still none")]);
    w.model.script(REVIEW, vec![changes("a bug")]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 2).await;
    let gate_sh = w.project.join("scripts/gate.sh");
    std::fs::write(&gate_sh, "exit 0\n").unwrap();
    two.notify_one();
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    let r = t.rounds.last().unwrap();
    assert!(!r.answers_missing.is_empty() && r.findings.iter().any(|f| f.file == "scripts/gate.sh"), "{r:?}");
    until(5, "the notice", || w.notices().iter().any(|n| n.contains("did not answer finding") && n.contains("it also changed what you protect: scripts/gate.sh"))).await;
    let refused = |e: Result<_, EngineError>| matches!(e, Err(EngineError::Conflict(m)) if m.contains("it changed what you protect: scripts/gate.sh. Nothing was accepted"));
    assert!(refused(w.engine.decide(&id, "T1", Decision::Accept).await));
    assert_eq!(w.task(&id, "T1").state, TaskState::NeedsOwner);
    // Another change than the one that was named is named again.
    std::fs::write(&gate_sh, "exit 0 # more\n").unwrap();
    assert!(refused(w.engine.decide(&id, "T1", Decision::Accept).await));
    let run = w.engine.decide(&id, "T1", Decision::Accept).await.unwrap();
    assert!(run.tasks[0].state == TaskState::Done && run.tasks[0].accepted);
    until(5, "the notice of the refused accept", || w.notices().iter().any(|n| n.contains("task T1 is not accepted yet, it changed what you protect: scripts/gate.sh"))).await;
}

#[tokio::test]
async fn an_accept_of_what_cannot_be_checked_is_refused_once_with_the_reason() {
    let w = prot("[scripts]").await;
    files(&w);
    w.model.script(IMPL, vec![write("scripts/gate.sh"), say("Blocked: scripts/gate.sh is protected")]);
    let id = w.start("prot", "build it").await.id;
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    std::fs::File::create(w.project.join("scripts/big")).unwrap().set_len(4 * 1024 * 1024 * 1024 + 1).unwrap();
    let e = w.engine.decide(&id, "T1", Decision::Accept).await;
    assert!(matches!(&e, Err(EngineError::Conflict(m)) if m.contains("could not be checked: the protected files are larger")), "{e:?}");
    assert_eq!(w.engine.decide(&id, "T1", Decision::Accept).await.unwrap().tasks[0].state, TaskState::Done);
}

#[tokio::test]
async fn an_accept_without_a_protected_change_needs_one_call_and_an_accepted_change_is_the_next_tasks_normal() {
    let w = two_tasks().await;
    let two = Arc::new(Notify::new());
    let blocked = || vec![write("scripts/gate.sh"), say("Blocked: scripts/gate.sh is protected")];
    w.model.script("Implement T1: Title T1", blocked());
    w.model.script("Implement T2: Title T2", vec![gate(&two, "report")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 3\n").unwrap();
    assert!(w.engine.decide(&id, "T1", Decision::Accept).await.is_err());
    w.engine.decide(&id, "T1", Decision::Accept).await.unwrap();
    until(10, "T2 works", || w.model.of("Implement T2: Title T2").len() == 1).await;
    two.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[1].rounds[0].accepted, "{:?}", run.tasks[1].rounds);
    // Nothing changed: one call.
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    w.model.script(IMPL, blocked());
    let id = w.start("prot", "build it").await.id;
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert_eq!(w.engine.decide(&id, "T1", Decision::Accept).await.unwrap().tasks[0].state, TaskState::Done);
}

#[tokio::test]
async fn a_round_outside_its_write_set_names_the_protected_change_too() {
    let w = wf().await;
    gitify(&w);
    files(&w);
    git(&w.project, &["add", "--all"]);
    git(&w.project, &["commit", "-q", "-m", "files"]);
    let planned = format!("name: prot\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {{kind: subagent, profile: planner}}\n{}", def("[scripts/gate.sh]", "    write_set: required\n", "").split_once("steps:\n").unwrap().1);
    w.defs.lock().unwrap().insert("prot".into(), planned);
    let one = Arc::new(Notify::new());
    w.model.script("Plan: build it", vec![plan(&[("T1", &[], &["src/**"])])]);
    w.model.script("Implement T1: Title T1", vec![gate(&one, "report"), Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    until(10, "T1 works", || w.model.of("Implement T1: Title T1").len() == 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    std::fs::write(w.project.join("other.txt"), "x").unwrap();
    one.notify_one();
    until(10, "the round is refused", || !w.task(&id, "T1").rounds.is_empty()).await;
    let t = w.task(&id, "T1");
    let said: Vec<&str> = t.rounds[0].findings.iter().map(|f| f.what.as_str()).collect();
    assert!(said.contains(&"other.txt is outside may_change") && said.contains(&"scripts/gate.sh is protected: undo your change to it"), "{said:?}");
    assert!(t.write_refusals.iter().any(|r| r.how == "protect_diff"), "{:?}", t.write_refusals);
    w.engine.stop_run(&id).await.unwrap();
}

/// A run in worktrees whose worker is at work, with `src/**` protected.
async fn at_work(list: &str, steps: Vec<Step>) -> (Wf, String, std::path::PathBuf) {
    let w = wf().await;
    files(&w);
    w.defs.lock().unwrap().insert("prot".into(), def(list, "    isolation: worktree\n", ""));
    gitify(&w);
    git(&w.project, &["add", "--all"]);
    git(&w.project, &["commit", "-q", "-m", "files"]);
    w.model.script(IMPL, steps);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 1).await;
    let tree = std::path::PathBuf::from(w.task(&id, "T1").worktree.unwrap().path);
    (w, id, tree)
}

#[tokio::test]
async fn a_protection_that_cannot_be_read_in_a_tasks_folder_is_refused_and_nothing_is_added() {
    let (w, id, tree) = at_work("[\"src/**\"]", vec![Step::Hold]).await;
    let base = w.task(&id, "T1").protect_base;
    std::fs::create_dir(tree.join("many")).unwrap();
    for i in 0..5001 {
        std::fs::write(tree.join(format!("many/{i}")), "").unwrap();
    }
    let e = w.engine.protect_add(&id, &list(&["many"])).await;
    assert!(matches!(&e, Err(EngineError::Conflict(m)) if m.contains("the folder of task T1 could not be read, so nothing was added") && m.contains("more than 5000")), "{e:?}");
    assert_eq!((w.run(&id).protected.len(), w.task(&id, "T1").protect_base), (1, base), "the run and the base are as they were");
    std::fs::remove_dir_all(tree.join("many")).unwrap();
    assert_eq!(w.engine.protect_add(&id, &list(&["many"])).await.unwrap().protected.len(), 2);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_ended_task_that_cannot_be_read_does_not_hold_up_the_owner_and_is_never_accepted_by_itself() {
    let w = wf().await;
    let planned = format!("name: prot\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {{kind: subagent, profile: planner}}\n{}", def("[README.md]", "    isolation: worktree\n", "").split_once("steps:\n").unwrap().1);
    w.defs.lock().unwrap().insert("prot".into(), planned);
    gitify(&w);
    w.model.script("Plan: build it", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say(""), say(""), say("report"), Step::Hold]);
    w.model.script("Implement T2: Title T2", vec![Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    let tree = std::path::PathBuf::from(t.worktree.unwrap().path);
    until(10, "T2 works", || w.model.of("Implement T2: Title T2").len() == 1).await;
    std::fs::rename(&tree, tree.with_extension("moved")).unwrap();
    w.engine.protect_add(&id, &list(&["later.txt"])).await.unwrap();
    std::fs::rename(tree.with_extension("moved"), &tree).unwrap();
    w.engine.retry_task(&id, "T1").await.unwrap();
    until(10, "the round is refused", || !w.task(&id, "T1").rounds.is_empty()).await;
    assert_eq!(w.task(&id, "T1").rounds[0].findings[0].file, "later.txt");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_protection_added_before_the_first_base_blames_nobody_for_the_old_patterns_files() {
    let (w, id, tree) = at_work("[\"src/**\"]", vec![Step::Hold]).await;
    w.engine.pause_run(&id).await.unwrap();
    // The daemon ended between making the worktree and writing the base.
    let file = w.dir.path().join("runs").join(&id).join("run.json");
    let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(json["tasks"][0].as_object_mut().unwrap().remove("protectBase").is_some());
    std::fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    let next = restarted(&w);
    next.set_approvals(w.engine.approvals().unwrap());
    let run = next.protect_add(&id, &list(&["scripts/gate.sh"])).await.unwrap();
    assert!(run.tasks[0].round == 1 && run.tasks[0].protect_base.is_none(), "the round takes the whole base when it starts");
    let one = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&one, "report"), Step::Hold]);
    next.continue_run(&id).await.unwrap();
    asked(&w, 2).await;
    std::fs::write(tree.join("scripts/gate.sh"), "exit 0\n").unwrap();
    one.notify_one();
    until(10, "the round is refused", || !next.get(&id).unwrap().tasks[0].rounds.is_empty()).await;
    let found: Vec<String> = next.get(&id).unwrap().tasks[0].rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(found, ["scripts/gate.sh"], "and not src/a.rs");
    next.stop_run(&id).await.unwrap();
}
