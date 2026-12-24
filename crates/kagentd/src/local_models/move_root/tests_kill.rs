//! A daemon killed at every step of a file's move recovers it at the next start to "not moved" or "moved", never neither (the table
//! "Recovery" of models-folder.md section 8.1). The kill is the `kill_after` seam: the work stops right after that state is written,
//! with no end in the journal and the lock left behind, as a killed daemon leaves them.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::{json, Value};

use super::http::test_click;
use super::journal::{self, temp_of, Step};
use super::tests::{mrig, old_download, plan, run_move, sha, state_of, M};
use super::super::tests_router::wait_for;

const BYTES: &[u8] = b"GGUF the only copy";

/// Start a Move of one old-layout file that is killed after `kill`; the file, its destination.
async fn killed(kill: Step, exdev: bool) -> (M, PathBuf, PathBuf) {
    let m = mrig().await;
    m.r.lm.moves.cfg.exdev.store(exdev, Ordering::SeqCst);
    let from = old_download(&m, "au/Repo-GGUF/q4.gguf", BYTES);
    let to = m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    *m.r.lm.moves.cfg.kill_after.lock().unwrap() = Some(kill);
    let id = plan(&m).await["planId"].as_str().unwrap().to_string();
    Arc::clone(&m.r.lm).move_start(test_click(), &id).await.unwrap();
    wait_for("the killed work to stop", || m.r.lm.moves.active.lock().unwrap().is_none()).await;
    let j = journal::load(&m.r.lm.dirs.data).unwrap().unwrap();
    assert!(j.ended_at.is_none() && j.files[0].state == kill, "killed right after {kill:?}: {j:?}");
    // Never neither: at the moment of the kill one whole copy is there.
    let whole = |p: &Path| std::fs::read(p).is_ok_and(|b| b == BYTES);
    assert!(whole(&from) || whole(&to), "after {kill:?} neither copy is whole");
    (m, from, to)
}

fn run_of(m: &M) -> Value {
    m.r.lm.move_status()["run"].clone()
}

fn not_moved(m: &M, from: &Path, to: &Path, kill: Step) {
    let run = run_of(m);
    assert_eq!(run["state"], "interrupted", "{kill:?}: {run}");
    assert_eq!(state_of(&run, from), "planned", "{kill:?}: {run}");
    assert_eq!(std::fs::read(from).unwrap(), BYTES, "{kill:?}: the source stays whole");
    assert!(!to.exists() && !temp_of(to).exists(), "{kill:?}: nothing of the move is left");
    assert_eq!(m.r.lm.known_files().iter().map(|k| k.path.clone()).collect::<Vec<_>>(), vec![from.to_path_buf()], "{kill:?}: the record names the source");
}

fn moved(m: &M, from: &Path, to: &Path, kill: Step) {
    let run = run_of(m);
    assert_eq!((run["state"].as_str(), state_of(&run, from).as_str()), (Some("interrupted"), "recorded"), "{kill:?}: {run}");
    assert!(!from.exists(), "{kill:?}: the second copy is gone");
    assert_eq!(std::fs::read(to).unwrap(), BYTES, "{kill:?}: the destination is whole");
    assert!(!temp_of(to).exists());
    assert!(m.r.lm.is_checked(to, &sha(BYTES), BYTES.len() as u64), "{kill:?}: the record names the destination");
    let lock = super::super::migrate::journal::root(&m.r.lm.dirs.data).join(super::super::migrate::journal::LOCK);
    assert!(!lock.exists(), "the lock the killed run left is gone");
}

#[tokio::test]
async fn a_kill_after_each_step_across_file_systems_recovers_to_moved_or_not_moved() {
    for (kill, want_moved) in [(Step::Copying, false), (Step::Copied, false), (Step::Verified, false), (Step::Placed, true), (Step::SourceGone, true), (Step::Recorded, true)] {
        let (m, from, to) = killed(kill, true).await;
        if kill == Step::Copying {
            // The kill came while the temp was being written: half of it is on disk.
            std::fs::write(temp_of(&to), &BYTES[..4]).unwrap();
        }
        m.r.lm.recover_moves();
        if want_moved { moved(&m, &from, &to, kill) } else { not_moved(&m, &from, &to, kill) }
        // A file left "not moved" moves with the next Move.
        if !want_moved {
            assert_eq!(state_of(&run_move(&m).await, &from), "recorded");
            assert_eq!(std::fs::read(&to).unwrap(), BYTES);
        }
    }
}

#[tokio::test]
async fn a_kill_after_each_step_on_one_file_system_recovers_to_moved_or_not_moved() {
    for (kill, want_moved) in [(Step::Linking, false), (Step::Placed, true), (Step::SourceGone, true), (Step::Recorded, true)] {
        let (m, from, to) = killed(kill, false).await;
        m.r.lm.recover_moves();
        if want_moved { moved(&m, &from, &to, kill) } else { not_moved(&m, &from, &to, kill) }
    }
    // Killed after the link itself, before `placed` was written: the destination is a second name of the source, so it is placed.
    let (m, from, to) = killed(Step::Linking, false).await;
    std::fs::hard_link(&from, &to).unwrap();
    m.r.lm.recover_moves();
    moved(&m, &from, &to, Step::Linking);
    // Killed after the checked copy was linked into place, before `placed` was written.
    let (m, from, to) = killed(Step::Verified, true).await;
    std::fs::hard_link(temp_of(&to), &to).unwrap();
    m.r.lm.recover_moves();
    moved(&m, &from, &to, Step::Verified);
}

#[tokio::test]
async fn a_kill_after_a_duplicate_was_found_keeps_both_or_finishes() {
    let m = mrig().await;
    let from = old_download(&m, "au/R/q4.gguf", BYTES);
    let to = super::tests::put(&m.root.join("kagent/hf/au/R/q4.gguf"), BYTES);
    *m.r.lm.moves.cfg.kill_after.lock().unwrap() = Some(Step::Duplicate);
    let id = plan(&m).await["planId"].as_str().unwrap().to_string();
    Arc::clone(&m.r.lm).move_start(test_click(), &id).await.unwrap();
    wait_for("the killed work to stop", || m.r.lm.moves.active.lock().unwrap().is_none()).await;
    m.r.lm.recover_moves();
    assert_eq!(state_of(&run_of(&m), &from), "planned");
    assert!(from.exists() && to.exists(), "both are kept");
}

#[tokio::test]
async fn recovery_waits_for_the_folder_and_refuses_a_journal_that_names_another_place() {
    let (m, from, to) = killed(Step::Placed, true).await;
    // The disk is not mounted at the next start: nothing is decided, the journal keeps no end.
    let away = m.r._dir.path().join("disk/away");
    std::fs::rename(&m.root, &away).unwrap();
    m.r.lm.recover_moves();
    assert!(journal::load(&m.r.lm.dirs.data).unwrap().unwrap().ended_at.is_none());
    assert_eq!(std::fs::read(away.join("au/Repo-GGUF/q4.gguf")).unwrap(), BYTES, "the source is not touched");
    std::fs::rename(&away, &m.root).unwrap();
    m.r.lm.recover_moves();
    moved(&m, &from, &to, Step::Placed);

    // A journal edited to name the owner's own file outside the Move's folders as the source: it is never removed.
    let (m, _from, to) = killed(Step::Placed, true).await;
    let precious = super::tests::put(&m.r._dir.path().join("precious/own.gguf"), b"the owner's");
    let path = journal::dir(&m.r.lm.dirs.data).join("journal.json");
    let mut j: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    use std::os::unix::fs::MetadataExt;
    let pm = std::fs::metadata(&precious).unwrap();
    j["files"][0]["from"] = json!(precious);
    (j["files"][0]["dev"], j["files"][0]["ino"]) = (json!(pm.dev()), json!(pm.ino()));
    std::fs::write(&path, j.to_string()).unwrap();
    m.r.lm.recover_moves();
    assert_eq!(std::fs::read(&precious).unwrap(), b"the owner's");
    let run = run_of(&m);
    assert_eq!(state_of(&run, &precious), "failed", "{run}");
    assert!(to.exists());
}

/// Killed after the source was unlinked and before `sourceGone` was written (fix round S14): the journal says `placed`, the source is
/// already gone, the destination is whole. Recovery finishes it as moved, on one file system and across two.
#[tokio::test]
async fn a_kill_between_the_unlink_of_the_source_and_source_gone_recovers_to_moved() {
    for exdev in [true, false] {
        let (m, from, to) = killed(Step::Placed, exdev).await;
        std::fs::remove_file(&from).unwrap();
        m.r.lm.recover_moves();
        moved(&m, &from, &to, Step::Placed);
    }
}
