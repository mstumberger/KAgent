//! Every way a round is accepted looks at the protected paths first (workflows.md section 31.3, security work): the owner's Retry, a later
//! task in a shared folder, the project's checks, KAgent's commit, a round that ends for another reason and the owner's Accept.

use std::sync::Arc;

use kagent_core::workflow::{Decision, TaskState};
use tokio::sync::Notify;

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
