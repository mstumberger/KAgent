//! A split model downloads as all of its shards, and a shard already checked on disk is hard linked (local-models.md section 13B.3),
//! against the fake Hub on loopback (no network).

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::download::DlState;
use super::hub::fake::FakeHub;
use super::hub::Hub;
use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};
use super::LocalModels;

const REPO: &str = "acme/Big-GGUF";
const IQ1: &str = "IQ4/Big-IQ4-00001-of-00002.gguf";
const IQ2: &str = "IQ4/Big-IQ4-00002-of-00002.gguf";
const XL1: &str = "XL/Big-XL-00001-of-00002.gguf";
const XL2: &str = "XL/Big-XL-00002-of-00002.gguf";
const MB: usize = 1024 * 1024;

fn bytes(n: usize, seed: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + seed * 7 + i / 7) % 251) as u8).collect()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

struct Setup {
    r: Rig,
    hub: FakeHub,
    iq1: Vec<u8>,
    shared: Vec<u8>,
    xl1: Vec<u8>,
}

/// Two sets in one repository that share their second shard (as Qwen4's IQ4_XS and UD-Q4_K_XL do, measured). `free_mb`: the disk.
async fn setup(free_mb: u64, sums: &[(&str, Option<&str>)]) -> Setup {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let hub = FakeHub::start().await;
    let (iq1, shared, xl1) = (bytes(3 * MB / 2, 1), bytes(3 * MB / 2, 2), bytes(3 * MB / 2, 3));
    let files: Vec<(&str, &Vec<u8>)> = vec![(IQ1, &iq1), (IQ2, &shared), (XL1, &xl1), (XL2, &shared)];
    let siblings: Vec<Value> = files
        .iter()
        .map(|(n, b)| {
            let sum = sums.iter().find(|(f, _)| f == n).map(|(_, s)| s.map(String::from)).unwrap_or_else(|| Some(sha(b)));
            json!({"rfilename": n, "size": b.len(), "lfs": {"sha256": sum, "size": b.len()}})
        })
        .collect();
    hub.json(&format!("/api/models/{REPO}"), 200, json!({"id": REPO, "author": "acme", "gated": false, "siblings": siblings}));
    for (n, b) in &files {
        hub.file(&format!("/{REPO}/resolve/main/{n}"), (*b).clone());
    }
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.hub = Hub::for_test(hub.base(), m.dirs.config.join("hf.secret"));
        m.disk = super::Disk::Fixed(Some(free_mb));
    }
    Setup { r, hub, iq1, shared, xl1 }
}

fn dest(lm: &LocalModels, file: &str) -> PathBuf {
    lm.models_dir().join("kagent/hf").join(REPO).join(file.rsplit('/').next().unwrap())
}

async fn settle(lm: &Arc<LocalModels>, what: &str, done: impl Fn(&LocalModels) -> bool) {
    for _ in 0..1000 {
        if done(lm) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout: {what}: {:?}", lm.download_rows());
}

async fn install(s: &Setup, file: &str) -> Value {
    let v = s.r.lm.start_install(REPO, file).await.unwrap();
    settle(&s.r.lm, "the rows leave the list", |lm| lm.download_rows().iter().all(|r| r.state == DlState::Failed)).await;
    v
}

#[tokio::test]
async fn a_split_set_downloads_as_one_row_per_shard_each_checked_and_recorded() {
    let s = setup(500_000, &[]).await;
    let repo = s.r.lm.hub.repo(REPO).await.unwrap();
    let (files, _) = s.r.lm.file_rows(&repo, &s.r.lm.machine().await, false);
    let set = files.iter().find(|f| f["file"] == IQ1).unwrap().clone();
    assert_eq!((set["parts"].clone(), set["downloadable"].clone(), set["reason"].clone()), (json!(2), json!(true), Value::Null), "a split set can be downloaded now");
    let v = s.r.lm.start_install(REPO, IQ1).await.unwrap();
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| r["file"].as_str().unwrap()).collect::<Vec<_>>(), vec![IQ1, IQ2], "one row per shard, in order");
    assert_eq!(rows[1]["sha256"], json!(sha(&s.shared)), "each shard with its own hash");
    settle(&s.r.lm, "both shards", |lm| lm.download_rows().is_empty()).await;
    assert_eq!(std::fs::read(dest(&s.r.lm, IQ1)).unwrap(), s.iq1);
    assert_eq!(std::fs::read(dest(&s.r.lm, IQ2)).unwrap(), s.shared);
    let known = s.r.lm.known_files();
    assert!(known.iter().any(|k| k.path == dest(&s.r.lm, IQ2) && k.sha256 == sha(&s.shared)), "{known:?}");
    let file = s.r.lm.dirs.data.join("models/shards.json");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "the lookup is private");
    let again = s.r.lm.start_install(REPO, IQ1).await.unwrap_err();
    assert!(matches!(&again, Refusal::Conflict(m) if m.contains("already in the library")), "{again:?}");
}

#[tokio::test]
async fn a_shard_with_a_wrong_hash_is_deleted_and_the_other_stays() {
    let bad = "0".repeat(64);
    let s = setup(500_000, &[(IQ2, Some(bad.as_str()))]).await;
    install(&s, IQ1).await;
    let rows = s.r.lm.download_rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].file == IQ2 && rows[0].error.as_deref().unwrap().contains("did not match its checksum"), "{rows:?}");
    assert!(dest(&s.r.lm, IQ1).exists() && !dest(&s.r.lm, IQ2).exists());
    assert!(!super::download::part_path(&rows[0].dest).exists(), "the bad file is deleted");
    assert!(!s.r.lm.known_files().iter().any(|k| k.path == dest(&s.r.lm, IQ2)), "a file that failed is never recorded");
}

#[tokio::test]
async fn a_shard_another_set_has_is_hard_linked_and_not_downloaded() {
    let s = setup(500_000, &[]).await;
    install(&s, IQ1).await;
    let asked = s.hub.file_requests();
    let v = install(&s, XL1).await;
    assert_eq!(v["rows"].as_array().unwrap().len(), 1, "only the first shard of the second set comes down: {v}");
    assert_eq!(v["linked"], json!([dest(&s.r.lm, XL2)]));
    assert_eq!(s.hub.file_requests(), asked + 1);
    assert!(!s.hub.seen().iter().any(|x| x.path.ends_with(XL2)), "the shared shard is never asked for");
    let (a, b) = (std::fs::metadata(dest(&s.r.lm, IQ2)).unwrap(), std::fs::symlink_metadata(dest(&s.r.lm, XL2)).unwrap());
    assert!(b.file_type().is_file() && a.ino() == b.ino(), "a hard link: one file with two names");
    assert_eq!(std::fs::read(dest(&s.r.lm, XL1)).unwrap(), s.xl1);
    assert!(s.r.lm.known_files().iter().any(|k| k.path == dest(&s.r.lm, XL2)), "the link is recorded");
}

#[tokio::test]
async fn a_checked_file_that_changed_is_a_symlink_or_lies_outside_is_not_linked() {
    let s = setup(500_000, &[]).await;
    install(&s, IQ1).await;
    // Changed since its check: its time differs.
    let f = std::fs::OpenOptions::new().write(true).open(dest(&s.r.lm, IQ2)).unwrap();
    f.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000)).unwrap();
    drop(f);
    // Its record is not trusted any more (the time differs), but its bytes are read again (models-folder.md section 7): they still
    // have the shard's SHA-256, so it is linked, and it is never linked on the record alone.
    let v = install(&s, XL1).await;
    assert_eq!(v["linked"], json!([dest(&s.r.lm, XL2)]), "{v}");
    assert_eq!(v["rows"].as_array().unwrap().len(), 1);
    assert!(!s.r.lm.recorded_files().contains(&dest(&s.r.lm, IQ2)), "a file that changed is not KAgent's by its old record");
    let ino = |p: &Path| std::fs::metadata(p).unwrap().ino();
    assert_eq!(ino(&dest(&s.r.lm, IQ2)), ino(&dest(&s.r.lm, XL2)));
}

#[tokio::test]
async fn a_lookup_entry_outside_the_models_folder_or_through_a_link_is_not_used() {
    let s = setup(500_000, &[]).await;
    let away = tempfile::tempdir().unwrap();
    let outside = away.path().join("shared.gguf");
    std::fs::write(&outside, &s.shared).unwrap();
    s.r.lm.record_checked(&outside, &sha(&s.shared));
    // A folder of the models folder that is a link to the outside one: the path looks inside, its real path is not.
    let dir = s.r.lm.models_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(away.path(), dir.join("sneaky")).unwrap();
    s.r.lm.record_checked(&dir.join("sneaky/shared.gguf"), &sha(&s.shared));
    let v = install(&s, IQ1).await;
    assert_eq!(v["linked"], json!([]), "{v}");
    assert_ne!(std::fs::metadata(dest(&s.r.lm, IQ2)).unwrap().ino(), std::fs::metadata(&outside).unwrap().ino());
    assert_eq!(std::fs::read(dest(&s.r.lm, IQ2)).unwrap(), s.shared, "downloaded instead");
}

#[tokio::test]
async fn a_set_with_a_shard_without_a_hash_or_not_all_listed_is_refused_and_nothing_is_written() {
    let s = setup(500_000, &[(IQ2, None)]).await;
    let e = s.r.lm.start_install(REPO, IQ1).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("no checksum") && m.contains("Big-IQ4-00002")), "{e:?}");
    let e = s.r.lm.start_install(REPO, "IQ4/Big-IQ4-00001-of-00003.gguf").await.unwrap_err();
    assert!(matches!(e, Refusal::Missing(_) | Refusal::Conflict(_)), "{e:?}");
    let e = s.r.lm.start_install("../x", IQ1).await.unwrap_err();
    assert!(matches!(e, Refusal::Invalid(_)), "{e:?}");
    assert!(s.r.lm.download_rows().is_empty() && s.hub.file_requests() == 0 && !s.r.lm.models_dir().exists());
}

#[tokio::test]
async fn a_shard_at_its_place_that_kagent_did_not_check_is_refused() {
    let s = setup(500_000, &[]).await;
    let d = dest(&s.r.lm, IQ2);
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    std::fs::write(&d, b"someone else's").unwrap();
    let e = s.r.lm.start_install(REPO, IQ1).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("KAgent did not download it")), "{e:?}");
    assert_eq!(std::fs::read(&d).unwrap(), b"someone else's", "never overwritten");
}

#[tokio::test]
async fn free_space_is_counted_for_the_shards_that_come_down_only() {
    // 2 MB free: a set of two 1.5 MB shards needs 3.3 MB, but with its second shard linked only 1.65 MB.
    let s = setup(2, &[]).await;
    let e = s.r.lm.start_install(REPO, IQ1).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("not enough disk space")), "{e:?}");
    assert!(!s.r.lm.models_dir().exists(), "nothing is created");
    let d = dest(&s.r.lm, IQ2);
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    std::fs::write(&d, &s.shared).unwrap();
    s.r.lm.record_checked(&d, &sha(&s.shared));
    let v = install(&s, XL1).await;
    assert_eq!((v["rows"].as_array().unwrap().len(), v["linked"].as_array().unwrap().len()), (1, 1), "{v}");
}

#[tokio::test]
async fn a_checked_file_rewritten_with_its_size_and_time_kept_is_read_again_and_not_linked() {
    let s = setup(500_000, &[]).await;
    install(&s, IQ1).await;
    // Same size, the time put back to the recorded one: only reading the file again shows it changed.
    let p = dest(&s.r.lm, IQ2);
    let was = std::fs::metadata(&p).unwrap().modified().unwrap();
    let mut other = s.shared.clone();
    other[0] ^= 0xff;
    std::fs::write(&p, &other).unwrap();
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(was).unwrap();
    let v = install(&s, XL1).await;
    assert_eq!(v["linked"], json!([]), "a file whose SHA-256 changed is never linked: {v}");
    assert_eq!(std::fs::read(dest(&s.r.lm, XL2)).unwrap(), s.shared, "downloaded instead");
    // The old record is gone: the file was read again and the lookup holds what it is now (a hash only, not KAgent's).
    assert!(!s.r.lm.known_files().iter().any(|k| k.path == p && k.sha256 == sha(&s.shared)), "the old hash left the lookup");
    assert!(!s.r.lm.recorded_files().contains(&p), "a file that changed is not KAgent's any more");
}

#[tokio::test]
async fn a_link_never_creates_a_folder_outside_the_models_folder() {
    let s = setup(500_000, &[]).await;
    install(&s, IQ1).await;
    // The repository's folder is replaced by a link to an empty folder outside: the start must not create anything there.
    let away = tempfile::tempdir().unwrap();
    let repo_dir = s.r.lm.models_dir().join("kagent/hf/acme");
    std::fs::rename(&repo_dir, s.r.lm.models_dir().join("kept")).unwrap();
    std::os::unix::fs::symlink(away.path(), &repo_dir).unwrap();
    s.r.lm.record_checked(&s.r.lm.models_dir().join("kept/Big-GGUF/Big-IQ4-00002-of-00002.gguf"), &sha(&s.shared));
    let linked = s.r.lm.link_checked(&sha(&s.shared), s.shared.len() as u64, &dest(&s.r.lm, XL2));
    assert_eq!(linked, None);
    assert_eq!(std::fs::read_dir(away.path()).unwrap().count(), 0, "no folder was made outside");
}

#[tokio::test]
async fn two_quick_starts_of_the_same_shard_queue_it_once() {
    let s = setup(500_000, &[]).await;
    // Both pass the first look at the list while the Hub is asked; the second is refused when its rows are added.
    let (a, b) = tokio::join!(s.r.lm.start_install(REPO, IQ1), s.r.lm.start_install(REPO, IQ1));
    let ids: Vec<String> = s.r.lm.download_rows().into_iter().map(|r| r.id).collect();
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(ids, unique, "no shard is queued twice");
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(a.is_ok() != b.is_ok(), "one start is refused: {a:?} {b:?}");
    let refused = if a.is_err() { a } else { b };
    assert!(matches!(&refused, Err(Refusal::Conflict(m)) if m.contains("already in the downloads")), "{refused:?}");
    settle(&s.r.lm, "both shards", |lm| lm.download_rows().is_empty()).await;
}
