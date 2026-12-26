//! What the review asked of the preparation (datasets.md sections 7 to 9, security work): two files never make one rows file, a JSON Lines
//! file is opened through the models folder's guard (a link to a file outside is not read), and two quick Prepare clicks start one preparation.

use serde_json::json;

use super::items::ItemState;
use super::tests_download::{fx, fx_bare, req, rows_jsonl, small, REPO, SHA};
use super::tests_prepare::{env, parquet_item, wait_ds, with_fake};
use super::types::Source;
use super::Error;

#[tokio::test]
async fn two_files_that_would_make_one_rows_file_are_refused() {
    let f = fx().await;
    let (a, b) = (rows_jsonl(3), b"[]".to_vec());
    f.hub.json(&format!("/api/datasets/{REPO}/tree/{SHA}"), 200, json!([small("data/train.jsonl", &a), small("data/train.json", &b), small("data__train.jsonl", &a)]));
    let id = f.preview().await;
    for pair in [["data/train.jsonl", "data/train.json"], ["data/train.jsonl", "data__train.jsonl"]] {
        let refused = f.start(req(&id, Source::Repo, &pair)).await.unwrap_err();
        assert_eq!(refused, Error::Bad(format!("{} and {} would be prepared into the same rows file: choose one of them", pair[0], pair[1])));
    }
    assert!(f.ds.items().is_empty() && !f.folder("repo").exists(), "nothing was written");
}

#[tokio::test]
async fn a_downloaded_file_turned_into_a_link_is_not_read() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let ready = f.wait_state(&item.key, ItemState::Ready).await;
    let folder = std::path::PathBuf::from(&ready.folder);
    let before = std::fs::read_to_string(folder.join("rows/data__train.jsonl")).unwrap();
    // The verified file is replaced by a link to rows outside the models folder.
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = outside.path().join("other.jsonl");
    std::fs::write(&elsewhere, json!({"instruction": "Write fn outside_rows() -> u32 that returns one.", "solution": "pub fn outside_rows() -> u32 { 1 }"}).to_string() + "\n").unwrap();
    std::fs::remove_file(folder.join("raw/data/train.jsonl")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder.join("raw/data/train.jsonl")).unwrap();
    f.ds.change(|items| items[0].state = ItemState::Failed).unwrap();
    f.ds.prepare(&item.key).await.unwrap();
    let failed = f.wait_state(&item.key, ItemState::Failed).await;
    assert!(failed.error.as_deref().unwrap().starts_with("data/train.jsonl: "), "{:?}", failed.error);
    assert_eq!(std::fs::read_to_string(folder.join("rows/data__train.jsonl")).unwrap(), before, "nothing of the linked file became a row");
}

#[tokio::test]
async fn two_quick_prepare_clicks_start_one_preparation() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    // A reader that takes a second and fails: the preparation is still going when the second click comes.
    let program = d.path().join("slow");
    kagent_core::testkit::write_program(&program, "#!/bin/sh\nsleep 1\nexit 9\n");
    let (ds, jobs) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    wait_ds(&ds, &key, ItemState::Failed).await;
    jobs.lock().unwrap().clear();
    let first = ds.prepare(&key).await;
    assert_eq!(ds.item(&key).unwrap().state, ItemState::Preparing, "the state is the lock, taken before any work");
    let second = ds.prepare(&key).await;
    assert_eq!(first, Ok(()));
    assert_eq!(second, Err(Error::Conflict("the rows are made only after every file is downloaded".into())));
    assert!(matches!(ds.remove(&key), Err(Error::Conflict(_))), "Remove meets the lock too");
    wait_ds(&ds, &key, ItemState::Failed).await;
    assert_eq!(jobs.lock().unwrap().len(), 1, "one preparation ran");
}
