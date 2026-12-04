//! H7 (workflows.md section 20): two parallel worktree tasks that change the same line; the merge check says so as a fact, the
//! run still ends `done`, and nothing of the project is merged or changed.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::conflict::Outcome;
use kagent_core::workflow::RunState;
use tokio::sync::Notify;

use super::rig::*;
use super::worktree::{git, gitify, iso, REPORT};

#[tokio::test]
async fn parallel_tasks_that_change_the_same_line_are_said_not_to_merge_cleanly_and_the_run_ends_done() {
    let w = iso().await;
    let base = gitify(&w);
    w.model.script("Plan: two things", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&r1, REPORT)]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, REPORT)]);
    for t in ["T1", "T2"] {
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
    let id = w.start("iso", "two things").await.id;
    until(10, "both worktrees", || w.run(&id).tasks.len() == 2 && w.run(&id).tasks.iter().all(|t| t.worktree.is_some()) && w.running_workers(&id) == 2).await;
    let run = w.run(&id);
    let (t1, t2) = (run.tasks[0].worktree.clone().unwrap(), run.tasks[1].worktree.clone().unwrap());
    std::fs::write(Path::new(&t1.path).join("README.md"), "hello from T1\n").unwrap();
    std::fs::write(Path::new(&t2.path).join("README.md"), "hello from T2\n").unwrap();
    std::fs::write(Path::new(&t2.path).join("other.txt"), "only T2\n").unwrap();
    r1.notify_one();
    until(10, "T1's round is committed", || w.run(&id).tasks[0].rounds.len() == 1).await;
    r2.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    let project = std::fs::canonicalize(&w.project).unwrap();
    let p = run.conflicts.pairs.iter().find(|p| p.a == "T1" && p.b == "T2").unwrap_or_else(|| panic!("{:?}", run.conflicts));
    assert_eq!((p.outcome, p.files.as_slice(), p.file_count, p.b_kind.as_str()), (Outcome::Conflicts, ["README.md".to_string()].as_slice(), 1, "task"));
    assert_eq!(p.a_sha, git(&project, &["rev-parse", &format!("refs/heads/{}", t1.branch)]));
    assert_eq!(run.conflicts.note, "");
    assert!(run.conflicts.checked_at.is_some());
    assert_eq!(run.conflicts.pairs.len(), 1, "the project did not move: no head pair");
    // Facts, not actions: both tasks are done, the project is where it was, no branch was merged into another.
    assert!(run.tasks.iter().all(|t| t.state == kagent_core::workflow::TaskState::Done));
    assert_eq!((git(&project, &["status", "--porcelain"]), git(&project, &["rev-parse", "HEAD"])), (String::new(), base));
    assert_eq!(git(&project, &["rev-list", "--count", &format!("{}..{}", t1.branch, t2.branch)]), "1");
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/run.json"))).unwrap()).unwrap();
    assert_eq!(saved["conflicts"]["pairs"][0]["outcome"], "conflicts");
    assert_eq!(saved["conflicts"]["pairs"][0]["bKind"], "task");
}
