//! An item left preparing or downloading when the daemon stopped is usable after a restart (datasets.md section 9, security work); nothing
//! outside the item's folder is touched but the reader's own `ds-*` work folders.

use std::path::PathBuf;

use super::items::{FileKind, ItemFile, ItemState};
use super::restart::{ALL_THERE, INTERRUPTED, ROW_GONE};
use super::tests_download::{fx, req};
use super::types::Source;
use super::HubDatasets;
use crate::local_models::hub::Hub;

#[tokio::test]
async fn stuck_items_are_usable_after_a_restart_and_nothing_outside_is_touched() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let ready = f.wait_state(&item.key, ItemState::Ready).await;
    let folder = PathBuf::from(&ready.folder);
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.jsonl");
    std::fs::write(&secret, "keep").unwrap();
    // A preparation cut off: its partial rows file; another whose partial is a link to a file outside.
    std::fs::write(folder.join("rows/data__train.jsonl.part"), "half").unwrap();
    std::os::unix::fs::symlink(&secret, folder.join("rows/other.jsonl.part")).unwrap();
    let data = |path: &str, done: bool, download_id: &str| ItemFile { path: path.into(), rel: format!("raw/{path}"), kind: FileKind::Data, size: 1, sha256: None, blob: None, download_id: download_id.into(), done };
    f.ds.change(|items| {
        let base = items[0].clone();
        items[0].state = ItemState::Preparing;
        let mut linked = base.clone();
        (linked.key, linked.state, linked.files) = ("hd-0000000a".into(), ItemState::Preparing, vec![data("other.jsonl", true, "x")]);
        let mut all = base.clone();
        (all.key, all.state) = ("hd-0000000b".into(), ItemState::Downloading);
        let mut lost = base.clone();
        (lost.key, lost.state, lost.files) = ("hd-0000000c".into(), ItemState::Downloading, vec![data("data/train.jsonl", false, "dl-gone")]);
        items.extend([linked, all, lost]);
    })
    .unwrap();
    // The reader's work folders an earlier run left, beside what is not the reader's.
    let work = f.t.t.store.root.join("work");
    std::fs::create_dir_all(work.join("ds-0123456789abcdef")).unwrap(); // not a program
    std::fs::write(work.join("ds-0123456789abcdef/out.jsonl"), "x").unwrap();
    std::fs::create_dir_all(work.join("c-keep")).unwrap(); // not a program
    std::os::unix::fs::symlink(outside.path(), work.join("ds-link")).unwrap();

    let again = HubDatasets::new(f.r.lm.clone(), Hub::viewer_for_test(f.viewer.base()), f.t.t.clone());
    again.connect();
    let state = |k: &str| again.item(k).map(|i| (i.state, i.error));
    assert_eq!(state(&item.key), Some((ItemState::NeedsPrepare, Some(INTERRUPTED.into()))));
    assert_eq!(state("hd-0000000a"), Some((ItemState::NeedsPrepare, Some(INTERRUPTED.into()))));
    assert_eq!(state("hd-0000000b"), Some((ItemState::NeedsPrepare, Some(ALL_THERE.into()))));
    assert_eq!(state("hd-0000000c"), Some((ItemState::Failed, Some(ROW_GONE.into()))));
    assert!(!folder.join("rows/data__train.jsonl.part").exists(), "the partial rows file went");
    assert!(std::fs::symlink_metadata(folder.join("rows/other.jsonl.part")).is_err(), "the link went as a link");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "keep", "its target was not touched");
    assert!(folder.join("rows/data__train.jsonl").is_file() && folder.join("raw/data/train.jsonl").is_file(), "finished files stay");
    assert!(!work.join("ds-0123456789abcdef").exists() && work.join("c-keep").is_dir());
    assert!(std::fs::symlink_metadata(work.join("ds-link")).is_ok() && secret.is_file(), "a link in the work folder is left alone");
    // Usable again: Prepare and Remove are accepted.
    again.prepare(&item.key).await.unwrap();
    for _ in 0..1000 {
        if again.item(&item.key).is_some_and(|i| i.state == ItemState::Ready) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(again.item(&item.key).unwrap().state, ItemState::Ready);
    again.remove("hd-0000000c").unwrap();
    assert!(again.item("hd-0000000c").is_none());
}
