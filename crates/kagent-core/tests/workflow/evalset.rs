//! Evaluation sets (workflows.md section 32): revisions, who can join, what a set protects. Temporary repositories, the scripted model.

use kagent_core::workflow::{EngineError, RunState};

use super::rig::*;
use super::worktree::{gitify, iso, REPORT};

/// A finished run of the isolated workflow with a planner and one task.
pub async fn finished(w: &Wf, goal: &str) -> String {
    w.model.script(&format!("Plan: {goal}"), vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("iso", goal).await.id;
    w.until_state(&id, RunState::Done).await;
    id
}

pub async fn repo() -> Wf {
    let w = iso().await;
    gitify(&w);
    w
}

fn refused(r: Result<kagent_core::workflow::evalset::Revision, EngineError>) -> String {
    r.expect_err("refused").to_string()
}

#[tokio::test]
async fn a_revision_is_never_overwritten() {
    let w = repo().await;
    let (a, b) = (finished(&w, "one").await, finished(&w, "two").await);
    let first = w.engine.create_set("auth-work", std::slice::from_ref(&a), "the first").unwrap();
    assert_eq!((first.revision, first.runs.len(), first.runs[0].run.as_str()), (1, 1, a.as_str()));
    let file = w.dir.path().join("evalsets/auth-work/rev-1.json");
    let before = std::fs::read(&file).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    let second = w.engine.revise_set("auth-work", std::slice::from_ref(&b), &[], "added").unwrap();
    assert_eq!((second.revision, second.runs.len()), (2, 2));
    let third = w.engine.revise_set("auth-work", &[], std::slice::from_ref(&a), "").unwrap();
    assert_eq!((third.revision, third.runs[0].run.as_str()), (3, b.as_str()));
    assert_eq!(std::fs::read(&file).unwrap(), before, "revision 1 is as it was");
    // Writing a revision that exists fails and leaves it.
    let sets = kagent_core::workflow::evalset::EvalSets::new(w.dir.path().join("evalsets"));
    let again = kagent_core::workflow::evalset::Revision { note: "other".into(), ..first };
    assert_eq!(sets.write(&again).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 3, "no temporary file is left");
    assert!(refused(w.engine.create_set("auth-work", &[a], "")).contains("exists already"));
    assert!(refused(w.engine.revise_set("auth-work", &[], &[b], "")).contains("1 to 50 runs, not 0"), "a set is never empty");
}

#[tokio::test]
async fn a_run_without_pins_or_base_or_plan_cannot_join_and_says_which() {
    let w = repo().await;
    let id = finished(&w, "one").await;
    // A run that did not work in worktrees has no base.
    w.model.script("Implement T1: flat", vec![say("done")]);
    w.model.script("Review T1: flat", vec![pass()]);
    let flat = w.start("implement-review", "flat").await.id;
    w.until_state(&flat, RunState::Done).await;
    let why = w.engine.can_join(&flat).unwrap_err().to_string();
    assert!(why.contains("no recorded base commit") && !why.contains("pins") && !why.contains("plan file"), "{why}");
    // A run that has not ended.
    w.model.script("Plan: waits", vec![plan(&[("T1", &[], &[])])]);
    w.defs.lock().unwrap().insert("gated".into(), super::worktree::ISO.replace("name: iso", "name: gated").replace("profile: planner}\n", "profile: planner}\n    gate: owner\n"));
    let open = w.start("gated", "waits").await.id;
    w.until_state(&open, RunState::AwaitingApproval).await;
    assert!(w.engine.can_join(&open).unwrap_err().to_string().contains("only a run that ended joins"));
    // The plan file gone.
    std::fs::remove_file(w.dir.path().join(format!("runs/{id}/plan.json"))).unwrap();
    assert_eq!(w.engine.can_join(&id).unwrap_err().to_string(), format!("run {id} cannot join a set: its plan file is missing"));
    // Pins of another daemon (another key) do not verify.
    w.engine.set_pin_key(b"another key".to_vec());
    let why = w.engine.can_join(&id).unwrap_err().to_string();
    assert!(why.contains("its pins do not verify") && why.contains("plan file"), "every missing part is named: {why}");
    assert!(refused(w.engine.create_set("s", &[id], "")).contains("cannot join a set"));
    assert!(!w.dir.path().join("evalsets").exists(), "nothing was written");
    assert!(refused(w.engine.create_set("Not A Name", &[flat], "")).contains("lower case"));
}

#[tokio::test]
async fn a_run_in_a_set_is_not_deletable() {
    let w = repo().await;
    let (a, b) = (finished(&w, "one").await, finished(&w, "two").await);
    assert!(w.engine.deletable(&a).is_ok());
    w.engine.create_set("auth-work", std::slice::from_ref(&a), "").unwrap();
    w.engine.revise_set("auth-work", std::slice::from_ref(&b), std::slice::from_ref(&a), "swapped").unwrap();
    let why = w.engine.deletable(&a).unwrap_err().to_string();
    assert_eq!(why, format!("run {a} is in the evaluation set auth-work: its record is kept"), "an old revision holds it too");
    assert!(w.engine.deletable(&b).is_err());
    assert!(w.engine.deletable("run_00000000").is_ok());
    // A set that cannot be read keeps every run.
    std::fs::write(w.dir.path().join("evalsets/auth-work/rev-3.json"), "{oops").unwrap();
    assert!(w.engine.deletable("run_00000000").unwrap_err().to_string().contains("is kept"));
}
