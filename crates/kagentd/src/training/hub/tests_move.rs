//! Remove, Prepare and Cancel respect a Move of the models folder, and Remove never orphans files (datasets.md section 9, security work).

use std::sync::Arc;

use super::items::ItemState;
use super::tests_download::{fx, req};
use super::types::Source;
use super::Error;
use crate::local_models::move_root::run::Active;

#[tokio::test]
async fn remove_prepare_and_cancel_wait_for_a_move() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    f.ds.change(|items| items[0].state = ItemState::Failed).unwrap();
    *f.r.lm.moves.active.lock().unwrap() = Some(Arc::new(Active { id: "move-x".into(), cancel: Default::default(), current: Default::default() }));
    let busy = Error::Conflict("a Move of the models is going: wait for it to end".into());
    assert_eq!(f.ds.remove(&item.key), Err(busy.clone()));
    assert_eq!(f.ds.prepare(&item.key).await, Err(busy.clone()));
    assert_eq!(f.ds.cancel(&item.key), Err(busy.clone()));
    assert!(f.folder("repo").join("rows/data__train.jsonl").is_file(), "nothing was deleted during the Move");
    assert_eq!(f.ds.item(&item.key).unwrap().state, ItemState::Failed);
    *f.r.lm.moves.active.lock().unwrap() = None;
    assert!(f.ds.remove(&item.key).is_ok());
}

/// The item as a change of folder plus a Move leaves it: its recorded folder under an old models folder that is gone.
fn recorded_elsewhere(f: &super::tests_download::Fx, old: &std::path::Path) {
    let rel = f.folder("repo").strip_prefix(f.r.lm.models_dir()).unwrap().to_path_buf();
    let gone = old.join(rel).display().to_string();
    f.ds.change(|items| items[0].folder = gone).unwrap();
}

#[tokio::test]
async fn remove_after_a_move_finds_the_files_in_the_new_folder() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let ready = f.wait_state(&item.key, ItemState::Ready).await;
    let old = tempfile::tempdir().unwrap();
    recorded_elsewhere(&f, &old.path().join("previous-models"));
    assert!(f.ds.remove(&item.key).unwrap().is_empty());
    assert!(!f.folder("repo").exists(), "the files the Move brought were removed, not orphaned");
    assert!(f.ds.items().is_empty() && f.t.t.datasets_list().iter().all(|d| Some(&d.id) != ready.dataset_id.as_ref()));
}

#[tokio::test]
async fn remove_after_a_move_refuses_a_link_in_the_new_folder_and_says_where() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("item");
    std::fs::rename(f.folder("repo"), &real).unwrap();
    std::os::unix::fs::symlink(&real, f.folder("repo")).unwrap();
    let old = tempfile::tempdir().unwrap();
    recorded_elsewhere(&f, &old.path().join("previous-models"));
    let refused = f.ds.remove(&item.key).unwrap_err();
    assert_eq!(refused, Error::Conflict(format!("the files of this dataset are in {}, which is not a folder KAgent made (it moved or became a link): nothing was deleted", f.folder("repo").display())));
    assert!(real.join("rows/data__train.jsonl").is_file() && f.ds.item(&item.key).is_some(), "nothing was deleted and the item stays");
    // Files that are nowhere any more: only the item goes.
    std::fs::remove_file(f.folder("repo")).unwrap();
    assert!(f.ds.remove(&item.key).unwrap().is_empty());
    assert!(f.ds.items().is_empty());
}
