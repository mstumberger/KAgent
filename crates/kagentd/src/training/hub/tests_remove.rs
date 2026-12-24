//! Remove and a restart of the daemon (datasets.md section 9, security work): only what the manifest names, inside the item's folder, no link
//! followed; the state file and the downloader's rows come back after a restart.

use std::sync::Arc;
use std::time::Duration;

use super::items::{ItemState, MANIFEST};
use super::tests_download::{fx, req, rows_jsonl};
use super::types::Source;
use super::{Error, HubDatasets};
use crate::local_models::hub::Hub;
use crate::local_models::tests::{gpu, rig};

#[tokio::test]
async fn remove_deletes_only_its_own_files_and_follows_no_link() {
    let f = fx().await;
    let outside = tempfile::tempdir().unwrap();
    let theirs = outside.path().join("keep.jsonl");
    std::fs::write(&theirs, b"the owner's").unwrap();
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    let top = f.folder("repo");
    // A file of the dataset replaced by a link to the owner's file, and a file of the owner put beside the rows.
    std::fs::remove_file(top.join("raw/data/train.jsonl")).unwrap();
    std::os::unix::fs::symlink(&theirs, top.join("raw/data/train.jsonl")).unwrap();
    std::fs::write(top.join("rows/notes.txt"), b"mine").unwrap();
    let left = f.ds.remove(&item.key).unwrap();
    assert_eq!(std::fs::read(&theirs).unwrap(), b"the owner's", "the link was not followed");
    assert!(std::fs::symlink_metadata(top.join("raw/data/train.jsonl")).is_err(), "the link itself is gone");
    assert_eq!(left, vec!["rows/notes.txt".to_string()]);
    assert!(top.join("rows/notes.txt").exists() && !top.join("rows/README.md").exists() && !top.join(MANIFEST).exists());
    assert!(f.ds.item(&item.key).is_none());
    std::fs::remove_dir_all(&top).unwrap();
    // A folder replaced by a link: nothing below it is deleted.
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap_or_else(|e| panic!("{e}"));
    f.wait_state(&item.key, ItemState::Ready).await;
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("train.jsonl"), b"elsewhere").unwrap();
    std::fs::remove_dir_all(top.join("raw/data")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), top.join("raw/data")).unwrap();
    let left = f.ds.remove(&item.key).unwrap();
    assert_eq!(std::fs::read(elsewhere.path().join("train.jsonl")).unwrap(), b"elsewhere");
    assert!(left.contains(&"raw/data".to_string()) || left.contains(&"raw/data/train.jsonl".to_string()), "{left:?}");
}

#[tokio::test]
async fn remove_refuses_a_moved_folder_and_deletes_nothing() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    let top = f.folder("repo");
    let moved = top.with_file_name("moved");
    std::fs::rename(&top, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &top).unwrap();
    assert_eq!(f.ds.remove(&item.key).unwrap_err(), Error::Conflict("the folder of this dataset moved or became a link: nothing was deleted".into()));
    assert!(moved.join("raw/data/train.jsonl").exists() && f.ds.item(&item.key).is_some());
}

#[tokio::test]
async fn remove_after_restart_works_from_the_state_file() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    let again = HubDatasets::new(f.r.lm.clone(), Hub::viewer_for_test(f.viewer.base()), f.t.t.clone());
    assert_eq!(again.items().len(), 1);
    assert!(again.remove(&item.key).unwrap().is_empty());
    assert!(!f.folder("repo").exists(), "the empty folders went too");
    assert!(again.items().is_empty() && f.ds.items().is_empty());
}

#[tokio::test]
async fn the_item_state_survives_a_restart_as_paused_rows() {
    let f = fx().await;
    f.serve(&rows_jsonl(60_000), &f.parquet);
    f.hub.slow(true);
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    for _ in 0..1000 {
        if f.r.lm.download_rows().iter().any(|r| r.done_bytes > 0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut again = rig(gpu(12288, 12000), 64000).await;
    {
        let m = Arc::get_mut(&mut again.lm).unwrap();
        m.dirs = f.r.lm.dirs.clone();
        m.hub = Hub::for_test(f.hub.base(), f.r.lm.dirs.config.join("hf.secret"));
    }
    again.lm.restore();
    let ds = HubDatasets::new(again.lm.clone(), Hub::viewer_for_test(f.viewer.base()), f.t.t.clone());
    let v = HubDatasets::item_view(&ds.item(&item.key).unwrap(), &again.lm.download_rows());
    assert_eq!(v["state"], "downloading");
    let states: Vec<&str> = v["files"].as_array().unwrap().iter().map(|x| x["state"].as_str().unwrap()).collect();
    assert!(states.contains(&"paused"), "{v}");
    f.ds.cancel(&item.key).unwrap();
}
