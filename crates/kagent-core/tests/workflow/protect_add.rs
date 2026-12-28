//! What the owner protects while a run goes, and that it stays (workflows.md section 31.1): added with its base, kept over a restart and a
//! re-run, taken away by nothing.

use std::sync::Arc;

use kagent_core::workflow::protect::By;
use kagent_core::workflow::{Decision, Engine, EngineError, RunState, TaskState};
use serde_json::json;
use tokio::sync::Notify;

use super::protect::*;
use super::rig::*;

pub fn list(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn a_protection_added_during_a_run_holds_from_the_next_call_and_does_not_blame_the_running_round() {
    // The definition protects nothing: the run gets its first protection while a round runs.
    let w = prot("[]").await;
    files(&w);
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let blocked = Step::Gate(one.clone(), tool("write_file", json!({"path": "scripts/gate.sh", "content": "x"})));
    w.model.script(IMPL, vec![blocked, gate(&two, "report 1"), say("report 2\nf1: fixed - undone")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 1).await;
    // Changed before the owner protects it: not a violation.
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 2\n").unwrap();
    let run = w.engine.protect_add(&id, &list(&["scripts/", "src/a.rs"])).await.unwrap();
    assert_eq!(patterns(&run), [("scripts", By::Owner), ("src/a.rs", By::Owner)]);
    one.notify_one();
    asked(&w, 2).await;
    assert_eq!(ran(&w, "write_file"), 0, "the next call of the running worker is refused");
    assert_eq!(w.task(&id, "T1").write_refusals[0].how, "protect");
    // Changed after: a violation, and only that one.
    std::fs::write(w.project.join("src/a.rs"), "// changed\n").unwrap();
    two.notify_one();
    until(10, "the round is refused", || !w.task(&id, "T1").rounds.is_empty()).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["src/a.rs"]);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_change_that_was_a_violation_already_is_not_excused_by_an_added_pattern() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    std::fs::write(w.project.join("scripts/new.sh"), "x").unwrap();
    w.engine.protect_add(&id, &list(&["scripts/new.sh", "scripts/gate.sh", "**/*.sh"])).await.unwrap();
    one.notify_one();
    asked(&w, 2).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["scripts/gate.sh", "scripts/new.sh"]);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_added_protection_is_checked_and_a_run_that_ended_takes_none() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, _one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    for bad in [&["ok", "../x"][..], &[], &["/etc"], &[".git"]] {
        assert!(matches!(w.engine.protect_add(&id, &list(bad)).await, Err(EngineError::Invalid(m)) if m.starts_with("protect")), "{bad:?}");
    }
    assert_eq!(w.run(&id).protected.len(), 1, "nothing of a refused list is added");
    assert_eq!(w.engine.protect_add(&id, &list(&["scripts/"])).await.unwrap().protected.len(), 1, "not added twice");
    for n in 0..2 {
        let many: Vec<String> = (0..49).map(|i| format!("f{n}_{i}")).collect();
        w.engine.protect_add(&id, &many).await.unwrap();
    }
    assert!(matches!(w.engine.protect_add(&id, &list(&["a", "b"])).await, Err(EngineError::Invalid(m)) if m.contains("at most 100")));
    assert_eq!(w.run(&id).protected.len(), 99);
    w.engine.stop_run(&id).await.unwrap();
    assert!(matches!(w.engine.protect_add(&id, &list(&["late"])).await, Err(EngineError::Conflict(m)) if m.contains("the run is stopped")));
    assert!(matches!(w.engine.protect_add("run_x", &list(&["late"])).await, Err(EngineError::NotFound(_))));
}

/// A second engine over the same folder: the daemon after a restart.
pub fn restarted(w: &Wf) -> Arc<Engine> {
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(lookup_profile), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.recover();
    engine
}

#[tokio::test]
async fn nothing_removes_a_protection() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    w.engine.protect_add(&id, &list(&[".env"])).await.unwrap();
    // The definition loses its patterns while the run goes; the run is paused, stored, read by another daemon and continued.
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "", ""));
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    w.engine.pause_run(&id).await.unwrap();
    one.notify_one();
    let next = restarted(&w);
    let run = next.get(&id).unwrap();
    assert_eq!(patterns(&run), [("scripts", By::Definition), (".env", By::Owner)]);
    assert_eq!(run.protected, w.run(&id).protected);
    w.model.script(IMPL, vec![say("report 1")]);
    next.continue_run(&id).await.unwrap();
    until(10, "the change of before the pause is still a violation", || next.get(&id).unwrap().tasks[0].write_refusals.iter().any(|r| r.how == "protect_diff" && r.path == "scripts/gate.sh")).await;
    assert_eq!(next.get(&id).unwrap().protected, run.protected);
    next.stop_run(&id).await.unwrap();
    assert_eq!(next.get(&id).unwrap().protected, run.protected, "a stopped run keeps its record");
}

#[tokio::test]
async fn a_rerun_keeps_every_protection() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, _one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    w.engine.protect_add(&id, &list(&["src/*.rs", ".env"])).await.unwrap();
    w.engine.stop_run(&id).await.unwrap();
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "", ""));
    let hold = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&hold, "report")]);
    let new = w.engine.rerun(&id, true).await.unwrap();
    assert_ne!(new.id, id);
    assert_eq!(new.protected, w.run(&id).protected);
    assert_eq!(patterns(&new), [("scripts", By::Definition), ("src/*.rs", By::Owner), (".env", By::Owner)]);
    w.engine.stop_run(&new.id).await.unwrap();
}

#[tokio::test]
async fn no_act_of_the_owner_takes_a_protection_away() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    let blocked = || vec![write("scripts/gate.sh"), say("Blocked: scripts/gate.sh is protected")];
    let steps = [blocked(), vec![say(""), say(""), Step::Hold]].concat();
    w.model.script(IMPL, steps);
    let id = w.start("prot", "build it").await.id;
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    w.engine.protect_add(&id, &list(&[".env"])).await.unwrap();
    let all = w.run(&id).protected;
    assert_eq!(all.len(), 2);
    let kept = |after: &str| assert_eq!(w.run(&id).protected, all, "after {after}");
    // Fewer or none given again: added to, never replaced.
    w.engine.protect_add(&id, &list(&[".env"])).await.unwrap();
    assert!(w.engine.protect_add(&id, &[]).await.is_err());
    kept("a shorter list");
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "", ""));
    w.engine.set_tickets(&id, Some("KA-1"), &Default::default()).unwrap();
    kept("a ticket");
    w.engine.decide(&id, "T1", Decision::MoreRound).await.unwrap();
    kept("one more round");
    w.until_task(&id, "T1", TaskState::Failed).await;
    kept("a failure");
    w.engine.retry_task(&id, "T1").await.unwrap();
    kept("a Retry");
    w.engine.pause_run(&id).await.unwrap();
    kept("a pause");
    w.model.script(IMPL, blocked());
    w.engine.continue_run(&id).await.unwrap();
    kept("Continue");
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    w.engine.decide(&id, "T1", Decision::Accept).await.unwrap();
    w.until_state(&id, RunState::Done).await;
    kept("the end");
    w.model.script(IMPL, vec![Step::Hold]);
    let next = w.engine.rerun(&id, true).await.unwrap();
    assert_eq!(next.protected, all, "after a re-run");
    w.engine.stop_run(&next.id).await.unwrap();
}
