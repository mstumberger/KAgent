//! The pages do not walk the previous folder on every load (fix round C): the lookup of what the Move would bring is kept, and read
//! again when the folder changed, a Move ended, a record changed, or `TTL` passed.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::json;

use super::tests::{mrig, put, run_move, M};

fn walks(m: &M) -> usize {
    m.r.lm.moves.walks.load(Ordering::SeqCst)
}

/// The owner moved from `m.root` (holding one file of KAgent's) to a new folder: its place for that file and the file.
async fn changed(m: &M, to: &str) -> (PathBuf, PathBuf, PathBuf) {
    let own = put(&m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf"), b"GGUF prev");
    let new_root = m.r._dir.path().join(to);
    std::fs::create_dir_all(&new_root).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new_root}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    let dest = new_root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    (own, dest, new_root)
}

#[tokio::test]
async fn two_page_loads_in_a_row_walk_the_previous_folder_once() {
    let m = mrig().await;
    let (own, dest, _) = changed(&m, "disk2/models").await;
    let before = walks(&m);
    assert_eq!(m.r.lm.waiting_for_move().at(&dest), Some(own.as_path()));
    assert_eq!(m.r.lm.waiting_for_move().at(&dest), Some(own.as_path()));
    assert_eq!(walks(&m) - before, 1, "the second load reads the first one's answer");
    // After the interval it is read again.
    m.r.lm.moves.waiting.lock().unwrap().as_mut().unwrap().age_by(super::waiting::TTL);
    m.r.lm.waiting_for_move();
    assert_eq!(walks(&m) - before, 2);
}

#[tokio::test]
async fn the_answer_is_right_after_a_move_and_after_a_folder_change() {
    let m = mrig().await;
    let (own, dest, _) = changed(&m, "disk2/models").await;
    assert_eq!(m.r.lm.waiting_for_move().at(&dest), Some(own.as_path()));
    assert_eq!(run_move(&m).await["state"], "done");
    assert!(m.r.lm.waiting_for_move().at(&dest).is_none(), "the file came over: nothing waits any more");
    // A folder change: the file of the new folder is the previous folder's now, and the lookup is for the new place.
    let third = m.r._dir.path().join("disk3/models");
    std::fs::create_dir_all(&third).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": third}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    let at = third.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    assert_eq!(m.r.lm.waiting_for_move().at(&at), Some(dest.as_path()));
}
