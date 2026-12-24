//! The download by the owner's click, cancel and remove (datasets.md sections 4, 5 and 9, security work). A fake Hub and a fake viewer on
//! loopback, temporary folders, a fixed free space; the listings are written here from documentation, not recorded (U4, U7).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha1::{Digest as _, Sha1};
use sha2::Sha256;

use super::download::DownloadReq;
use super::items::{HubItem, ItemState, MANIFEST};
use super::types::{Mapping, Source};
use super::{Error, HubDatasets};
use crate::local_models::download::DlState;
use crate::local_models::download_url::DatasetClick;
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::tests::{gpu, rig, Rig};
use crate::local_models::Disk;

pub(super) const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
pub(super) const REPO: &str = "acme/tiny";
pub(super) const PARQUET: &str = "default/train/0000.parquet";
const CONVERTED: &str = "refs%2Fconvert%2Fparquet";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn blob(b: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", b.len()).as_bytes());
    h.update(b);
    hex(&h.finalize())
}

pub(super) fn small(path: &str, b: &[u8]) -> Value {
    json!({"type": "file", "path": path, "size": b.len(), "oid": blob(b)})
}

fn lfs(path: &str, b: &[u8]) -> Value {
    json!({"type": "file", "path": path, "size": b.len(), "oid": blob(b), "lfs": {"sha256": hex(&Sha256::digest(b)), "size": b.len(), "pointerSize": 134}})
}

pub(super) fn rows_jsonl(n: usize) -> Vec<u8> {
    (0..n).map(|i| json!({"instruction": format!("Write fn add_{i}(a: u32) -> u32 that adds {i} to its argument."), "solution": format!("pub fn add_{i}(a: u32) -> u32 {{ a + {i} }}")}).to_string() + "\n").collect::<String>().into_bytes()
}

pub(super) struct Fx {
    pub r: Rig,
    pub t: crate::training::tests::Rig,
    pub hub: FakeHub,
    pub viewer: FakeHub,
    pub ds: Arc<HubDatasets>,
    pub data: Vec<u8>,
    pub parquet: Vec<u8>,
}

impl Fx {
    pub fn resolve(&self, rev: &str, path: &str) -> String {
        format!("/datasets/{REPO}/resolve/{rev}/{path}")
    }

    /// The tree at the commit (with `data` as `data/train.jsonl`) and the converted branch.
    pub fn serve(&self, data: &[u8], parquet: &[u8]) {
        self.serve_with(data, parquet, true);
    }

    /// The same, with or without the `LICENSE` file at the root.
    pub fn serve_with(&self, data: &[u8], parquet: &[u8], with_licence: bool) {
        let readme = b"---\nlicense: mit\n---\n# tiny\n".to_vec();
        let licence = b"MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy".to_vec();
        let mut tree = vec![small(".gitattributes", b"x"), small("README.md", &readme), small("data/train.jsonl", data), small("run.py", b"print(1)")];
        if with_licence {
            tree.push(small("LICENSE", &licence));
        }
        self.hub.json(&format!("/api/datasets/{REPO}/tree/{SHA}"), 200, json!(tree));
        self.hub.json(&format!("/api/datasets/{REPO}/tree/{CONVERTED}"), 200, json!([lfs(PARQUET, parquet)]));
        self.hub.file(&self.resolve(SHA, "data/train.jsonl"), data.to_vec());
        self.hub.file(&self.resolve(SHA, "README.md"), readme.clone());
        self.hub.text(&self.resolve(SHA, "README.md"), "text/plain", std::str::from_utf8(&readme).unwrap());
        self.hub.file(&self.resolve(SHA, "LICENSE"), licence);
        self.hub.file(&self.resolve(CONVERTED, PARQUET), parquet.to_vec());
        self.viewer.json("/parquet", 200, json!({"parquet_files": [{"dataset": REPO, "config": "default", "split": "train", "url": "https://elsewhere.example/x.parquet", "filename": "0000.parquet", "size": parquet.len()}], "partial": false}));
    }

    pub async fn preview(&self) -> String {
        self.ds.preview(REPO).await.unwrap().preview_id.clone()
    }

    pub fn folder(&self, source: &str) -> PathBuf {
        self.r.lm.models_dir().join(format!("kagent/datasets/acme/tiny/0123456789ab-{source}"))
    }

    pub async fn start(&self, req: DownloadReq) -> Result<HubItem, Error> {
        self.ds.start_files(DatasetClick(()), req).await
    }

    pub async fn wait_state(&self, key: &str, want: ItemState) -> HubItem {
        for _ in 0..1000 {
            if let Some(i) = self.ds.item(key).filter(|i| i.state == want) {
                return i;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timeout: {want:?}: {:?} {:?}", self.ds.item(key), self.r.lm.download_rows());
    }
}

pub(super) fn req(preview_id: &str, source: Source, files: &[&str]) -> DownloadReq {
    let mapping = Mapping { instruction: "instruction".into(), solution: "solution".into(), tests: None, explanation: None };
    DownloadReq { preview_id: preview_id.into(), source, files: files.iter().map(|s| s.to_string()).collect(), mapping, licence_read: true, licence: None }
}

pub(super) async fn fx_with(disk: Option<u64>) -> Fx {
    let f = fx_bare(disk).await;
    f.ds.connect();
    f
}

/// The same without the done hook: a test that connects its own datasets part to the downloader.
pub(super) async fn fx_bare(disk: Option<u64>) -> Fx {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let (hub, viewer) = (FakeHub::start().await, FakeHub::start().await);
    hub.json(&format!("/api/datasets/{REPO}"), 200, json!({"id": REPO, "sha": SHA, "private": false, "gated": false, "cardData": {"license": "mit"}}));
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.hub = Hub::for_test(hub.base(), m.dirs.config.join("hf.secret"));
        m.disk = Disk::Fixed(disk);
    }
    viewer.json("/is-valid", 200, json!({"preview": true, "viewer": true}));
    viewer.json("/splits", 200, json!({"splits": [{"dataset": REPO, "config": "default", "split": "train"}]}));
    for path in ["/size", "/info", "/first-rows"] {
        viewer.status(path, 501);
    }
    let t = crate::training::tests::rig();
    let ds = HubDatasets::new(r.lm.clone(), Hub::viewer_for_test(viewer.base()), t.t.clone());
    let (data, parquet) = (rows_jsonl(3), b"PAR1 not really parquet PAR1".to_vec());
    let f = Fx { r, t, hub, viewer, ds, data: data.clone(), parquet: parquet.clone() };
    f.serve(&data, &parquet);
    f
}

pub(super) async fn fx() -> Fx {
    fx_with(Some(500_000)).await
}

fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in walkdir(dir) {
        out.push(e.strip_prefix(dir).unwrap().display().to_string());
    }
    out.sort();
    out
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            out.extend(walkdir(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[tokio::test]
async fn a_download_needs_the_licence_ticked() {
    let f = fx().await;
    let id = f.preview().await;
    let mut r = req(&id, Source::Repo, &["data/train.jsonl"]);
    r.licence_read = false;
    assert_eq!(f.start(r).await.unwrap_err(), Error::Bad("tick that you have read the licence".into()));
    assert!(!f.folder("repo").exists());
    let expired = req("0000000000000000", Source::Repo, &["data/train.jsonl"]);
    assert_eq!(f.start(expired).await.unwrap_err(), Error::Missing("this preview has expired: look at it again".into()));
}

#[tokio::test]
async fn a_file_not_offered_or_not_listed_is_refused_by_name() {
    let f = fx().await;
    let id = f.preview().await;
    let Err(Error::Bad(text)) = f.start(req(&id, Source::Repo, &["run.py"])).await else { panic!("a 400") };
    assert!(text.starts_with("run.py is not offered: "), "{text}");
    let Err(Error::Bad(text)) = f.start(req(&id, Source::Repo, &["../etc/passwd"])).await else { panic!("a 400") };
    assert_eq!(text, "../etc/passwd is not offered: not a name KAgent writes to disk");
    let Err(Error::Bad(text)) = f.start(req(&id, Source::Repo, &["data/train.jsonl", "data/train.jsonl"])).await else { panic!("a 400") };
    assert_eq!(text, "data/train.jsonl is chosen twice");
    assert!(!f.folder("repo").exists(), "nothing is made for a refused body");
}

#[tokio::test]
async fn more_than_64_files_or_20_gb_is_refused() {
    let f = fx().await;
    let names: Vec<String> = (0..65).map(|i| format!("data/f{i}.jsonl")).collect();
    let mut tree: Vec<Value> = names.iter().map(|n| small(n, b"{}\n")).collect();
    let big: Vec<Value> = (0..5).map(|i| json!({"type": "file", "path": format!("big/b{i}.parquet"), "size": 5u64 * 1024 * 1024 * 1024 - 1, "oid": blob(b"x"), "lfs": {"sha256": "a".repeat(64), "size": 5u64 * 1024 * 1024 * 1024 - 1}})).collect();
    tree.extend(big);
    f.hub.json(&format!("/api/datasets/{REPO}/tree/{SHA}"), 200, json!(tree));
    let id = f.preview().await;
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(f.start(req(&id, Source::Repo, &refs)).await.unwrap_err(), Error::Bad("choose 1 to 64 files".into()));
    assert_eq!(f.start(req(&id, Source::Repo, &[])).await.unwrap_err(), Error::Bad("choose 1 to 64 files".into()));
    let big: Vec<String> = (0..5).map(|i| format!("big/b{i}.parquet")).collect();
    let refs: Vec<&str> = big.iter().map(String::as_str).collect();
    let Err(Error::Bad(text)) = f.start(req(&id, Source::Repo, &refs)).await else { panic!("a 400") };
    assert!(text.ends_with("KAgent takes at most 20 GB for one dataset"), "{text}");
}

#[tokio::test]
async fn not_enough_disk_is_409_with_both_numbers() {
    let f = fx_with(Some(100)).await;
    let id = f.preview().await;
    let Err(Error::Conflict(text)) = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await else { panic!("a 409") };
    assert!(text.starts_with("not enough disk space: 100 MB are free in ") && text.ends_with(" MB are needed"), "{text}");
    assert!(text.contains(&f.r.lm.models_dir().display().to_string()));
    assert!(!f.folder("repo").exists());
}

#[tokio::test]
async fn a_listing_that_changes_between_preview_and_download_is_refused() {
    let f = fx().await;
    let id = f.preview().await;
    f.serve(&rows_jsonl(4), &f.parquet);
    let changed = Error::Conflict("the dataset changed on the Hub since you looked at it (data/train.jsonl): look at it again".into());
    assert_eq!(f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap_err(), changed);
    let f = fx().await;
    let id = f.preview().await;
    f.serve(&f.data, b"PAR1 other bytes PAR1");
    let Err(Error::Conflict(text)) = f.start(req(&id, Source::Parquet, &[PARQUET])).await else { panic!("a 409") };
    assert!(text.contains(PARQUET), "{text}");
    assert!(!f.folder("repo").exists() && f.r.lm.download_rows().is_empty());
}

#[tokio::test]
async fn a_file_changed_on_the_hub_after_start_fails_its_row() {
    let f = fx().await;
    let id = f.preview().await;
    let mut swapped = f.parquet.clone();
    swapped[5] ^= 1;
    f.hub.file(&f.resolve(CONVERTED, PARQUET), swapped);
    let item = f.start(req(&id, Source::Parquet, &[PARQUET])).await.unwrap();
    for _ in 0..1000 {
        if f.r.lm.download_rows().iter().any(|r| r.state == DlState::Failed) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let v = HubDatasets::item_view(&f.ds.item(&item.key).unwrap(), &f.r.lm.download_rows());
    assert_eq!(v["state"], "failed");
    assert!(v["error"].as_str().unwrap().contains("the file changed on the Hub since you looked at it"), "{v}");
    assert!(!item.folder.is_empty() && !Path::new(&item.folder).join("raw").join(PARQUET).exists(), "a file that fails its check is never in place");
}

#[tokio::test]
async fn a_protected_models_folder_is_refused() {
    let f = fx().await;
    let mut ds = HubDatasets::new(f.r.lm.clone(), Hub::viewer_for_test(f.viewer.base()), f.t.t.clone());
    Arc::get_mut(&mut ds).unwrap().protected = |_| true;
    let id = ds.preview(REPO).await.unwrap().preview_id.clone();
    let Err(Error::Conflict(text)) = ds.start_files(DatasetClick(()), req(&id, Source::Repo, &["data/train.jsonl"])).await else { panic!("a 409") };
    assert!(text.ends_with("is a protected place: datasets are not put there"), "{text}");
    assert!(!f.r.lm.models_dir().join("kagent/datasets").exists());
}

#[tokio::test]
async fn a_link_on_the_way_to_the_folder_writes_nothing() {
    let f = fx().await;
    let outside = tempfile::tempdir().unwrap();
    let own = f.r.lm.models_dir().join("kagent");
    std::fs::create_dir_all(&own).unwrap();
    std::os::unix::fs::symlink(outside.path(), own.join("datasets")).unwrap();
    let id = f.preview().await;
    let Err(Error::Conflict(text)) = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await else { panic!("a 409") };
    assert!(text.ends_with(": nothing is written there"), "{text}");
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none(), "nothing went through the link");
    assert!(f.ds.items().is_empty() && f.r.lm.download_rows().is_empty());
}

#[tokio::test]
async fn the_files_land_under_raw_with_their_paths_and_the_card_and_licence_beside() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    assert_eq!((item.state, item.folder.clone()), (ItemState::Downloading, f.folder("repo").display().to_string()));
    let done = f.wait_state(&item.key, ItemState::Ready).await;
    assert!(done.files.iter().all(|x| x.done));
    assert_eq!(files_under(&f.folder("repo")), vec![MANIFEST.to_string(), "raw/data/train.jsonl".into(), "rows/LICENSE".into(), "rows/README.md".into(), "rows/data__train.jsonl".into()]);
    assert_eq!(std::fs::read(f.folder("repo").join("raw/data/train.jsonl")).unwrap(), f.data);
    assert!(f.r.lm.download_rows().is_empty(), "every row ended");
}

#[tokio::test]
async fn the_commit_is_in_every_url_of_a_repo_download() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.wait_state(&item.key, ItemState::Ready).await;
    let files: Vec<String> = f.hub.seen().into_iter().map(|s| s.path).filter(|p| p.contains("/resolve/")).collect();
    assert!(files.len() >= 3 && files.iter().all(|p| p.starts_with(&format!("/datasets/{REPO}/resolve/{SHA}/"))), "{files:?}");
}

#[tokio::test]
async fn cancel_stops_every_row_and_leaves_no_part_file() {
    let f = fx().await;
    let big = rows_jsonl(60_000);
    f.serve(&big, &f.parquet);
    f.hub.slow(true);
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    f.ds.cancel(&item.key).unwrap();
    for _ in 0..1000 {
        if f.r.lm.download_rows().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(f.r.lm.download_rows().is_empty(), "{:?}", f.r.lm.download_rows());
    assert_eq!(f.ds.item(&item.key).unwrap().state, ItemState::Cancelled);
    assert!(files_under(&f.folder("repo")).iter().all(|p| !p.ends_with(".part")), "{:?}", files_under(&f.folder("repo")));
    assert_eq!(f.ds.cancel("hd-nope").unwrap_err(), Error::Missing("no downloaded dataset hd-nope".into()));
}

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
