//! The downloader takes pinned dataset files (datasets.md sections 3 and 5, security work): the git blob id of a small file, the SHA-256 of
//! an LFS file, never more bytes than listed, never a file without a checksum, redirects only to the Hub's hosts over https, and the owner's
//! token only to the Hub's own authority. A fake Hub on loopback, temporary folders, no network; the token is made up at run time.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::blob::git_blob_id;
use super::download::{part_path, DlState, DownloadRow, NO_CHECKSUM};
use super::download_url::{DatasetClick, PinnedFile, BLOB_MISMATCH, DATASET_CHANGED, DATASET_GROUP};
use super::hub::fake::FakeHub;
use super::hub::Hub;
use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};
use super::LocalModels;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const PATH: &str = "data/train.jsonl";

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| b"{\"instruction\": \"x\"}\n"[i % 21]).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

/// The git blob id as git computes it, written out here on its own (not through `blob.rs`).
fn git_sha1(b: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", b.len()).as_bytes());
    h.update(b);
    hex(&h.finalize())
}

/// A token-shaped string made at run time (never one literal in a real token's shape).
fn made_up_token() -> String {
    format!("{}_{}", "hf", "madeup".repeat(4))
}

fn resolve(path: &str) -> String {
    format!("/datasets/acme/tiny/resolve/{COMMIT}/{path}")
}

struct Setup {
    r: Rig,
    hub: FakeHub,
    data: Vec<u8>,
}

async fn setup(len: usize) -> Setup {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let hub = FakeHub::start().await;
    let data = bytes(len);
    hub.file(&resolve(PATH), data.clone());
    let token = r.lm.dirs.config.join("hf.secret");
    Arc::get_mut(&mut r.lm).unwrap().hub = Hub::for_test(hub.base(), token);
    Setup { r, hub, data }
}

fn dest(lm: &LocalModels) -> PathBuf {
    lm.models_dir().join("kagent/datasets/acme/tiny/0123456789ab-repo/raw").join(PATH)
}

fn file_id() -> String {
    format!("acme/tiny@0123456789ab/{PATH}")
}

async fn start(s: &Setup, size: u64, sha256: Option<&str>, blob: Option<&str>) -> Result<DownloadRow, Refusal> {
    let url = format!("{}{}", s.hub.base(), resolve(PATH));
    let id = file_id();
    s.r.lm.start_dataset_download(&DatasetClick(()), PinnedFile { file: &id, url: &url, dest: dest(&s.r.lm), size, sha256, blob }).await
}

async fn wait(lm: &Arc<LocalModels>, what: &str, ok: impl Fn(&[DownloadRow]) -> bool) -> Vec<DownloadRow> {
    for _ in 0..600 {
        let rows = lm.download_rows();
        if ok(&rows) {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout: {what}: {:?}", lm.download_rows());
}

async fn failed(lm: &Arc<LocalModels>) -> String {
    let rows = wait(lm, "the row fails", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    rows[0].error.clone().unwrap_or_default()
}

async fn done(lm: &Arc<LocalModels>, dest: &std::path::Path) {
    for _ in 0..600 {
        if lm.download_rows().is_empty() && dest.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout: the file is not in place: {:?}", lm.download_rows());
}

fn nothing_written(lm: &LocalModels) {
    let d = dest(lm);
    assert!(!d.exists(), "no file is put in place");
    assert!(!part_path(&d.to_string_lossy()).exists(), "no part file is left");
}

#[test]
fn git_blob_id_matches_git_for_hello() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("hello");
    std::fs::write(&f, b"hello\n").unwrap();
    // `printf 'hello\n' | git hash-object --stdin`
    assert_eq!(git_blob_id(&f, 40).unwrap(), "ce013625030ba8dba906f756967f9e9ca394464a");
    assert_eq!(git_blob_id(&f, 64).unwrap(), sha(b"blob 6\0hello\n"), "the 64-hex form is the same object hashed with SHA-256");
    assert!(git_blob_id(&f, 32).is_err(), "a git id has 40 or 64 hex characters");
    std::fs::write(&f, b"").unwrap();
    assert_eq!(git_blob_id(&f, 40).unwrap(), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391", "the empty blob");
}

#[tokio::test]
async fn a_small_file_with_its_blob_id_is_put_in_place() {
    let s = setup(5000).await;
    let blob = git_sha1(&s.data);
    let row = start(&s, 5000, None, Some(&blob)).await.unwrap();
    assert_eq!((row.repo.as_str(), row.sha256.as_str(), row.blob.as_deref()), (DATASET_GROUP, "", Some(blob.as_str())));
    let d = dest(&s.r.lm);
    done(&s.r.lm, &d).await;
    assert_eq!(std::fs::read(&d).unwrap(), s.data);
    assert!(!part_path(&d.to_string_lossy()).exists());
}

#[tokio::test]
async fn a_wrong_blob_id_deletes_the_file_and_fails_the_row() {
    let s = setup(5000).await;
    let wrong = git_sha1(b"another file");
    start(&s, 5000, None, Some(&wrong)).await.unwrap();
    assert_eq!(failed(&s.r.lm).await, BLOB_MISMATCH);
    nothing_written(&s.r.lm);
}

#[tokio::test]
async fn a_wrong_sha256_deletes_the_file_and_fails_the_row() {
    let s = setup(5000).await;
    let wrong = sha(b"another file");
    start(&s, 5000, Some(&wrong), None).await.unwrap();
    assert_eq!(failed(&s.r.lm).await, DATASET_CHANGED);
    nothing_written(&s.r.lm);
}

#[tokio::test]
async fn more_bytes_than_listed_fail_and_nothing_is_put_in_place() {
    let s = setup(5000).await;
    // The listing says 4000 bytes; the server sends 5000.
    start(&s, 4000, Some(&sha(&s.data)), None).await.unwrap();
    let why = failed(&s.r.lm).await;
    assert!(why.contains("more bytes than the file has"), "{why}");
    assert!(!dest(&s.r.lm).exists(), "nothing is put in place");
    let part = part_path(&dest(&s.r.lm).to_string_lossy());
    assert!(std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) <= 4000, "never more than the listed size on disk");
}

#[tokio::test]
async fn a_redirect_off_the_hub_is_refused_and_nothing_is_written() {
    let s = setup(5000).await;
    s.hub.redirect(&resolve(PATH), "https://evil.example/x");
    start(&s, 5000, Some(&sha(&s.data)), None).await.unwrap();
    let why = failed(&s.r.lm).await;
    assert!(why.contains("evil.example") && why.contains("huggingface.co and hf.co"), "{why}");
    nothing_written(&s.r.lm);
}

#[tokio::test]
async fn a_redirect_to_http_is_refused() {
    let s = setup(5000).await;
    s.hub.redirect(&resolve(PATH), "http://cdn-lfs.hf.co/x");
    start(&s, 5000, Some(&sha(&s.data)), None).await.unwrap();
    let why = failed(&s.r.lm).await;
    assert!(why.contains("https only"), "{why}");
    nothing_written(&s.r.lm);
}

#[tokio::test]
async fn the_token_goes_to_the_hub_and_not_to_the_file_host() {
    let s = setup(5000).await;
    let token = made_up_token();
    s.r.lm.hub.set_token(&token).await.unwrap();
    // The file host: another authority (another port of loopback), as a CDN is another host than huggingface.co.
    let files = FakeHub::start().await;
    files.file("/blobs/x", s.data.clone());
    s.hub.redirect(&resolve(PATH), &format!("{}/blobs/x", files.base()));
    start(&s, 5000, Some(&sha(&s.data)), None).await.unwrap();
    done(&s.r.lm, &dest(&s.r.lm)).await;
    let to_hub: Vec<_> = s.hub.seen().into_iter().filter(|x| x.path == resolve(PATH)).collect();
    assert_eq!(to_hub.len(), 1);
    assert_eq!(to_hub[0].authorization.as_deref(), Some(format!("Bearer {token}").as_str()), "the Hub's own authority gets the token");
    let to_files = files.seen();
    assert_eq!(to_files.len(), 1);
    assert_eq!(to_files[0].authorization, None, "the file host never gets the token");
    for r in s.r.lm.download_rows() {
        assert!(!format!("{r:?}").contains(&token));
    }
}

#[tokio::test]
async fn a_ranged_request_answered_200_starts_over_and_still_verifies() {
    let s = setup(300_000).await;
    s.hub.ignore_range(true);
    // A part file from an earlier try holds bytes that are NOT the file's: appending to it would fail the checksum.
    let d = dest(&s.r.lm);
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    std::fs::write(part_path(&d.to_string_lossy()), vec![0xAA; 1000]).unwrap();
    let row = start(&s, 300_000, Some(&sha(&s.data)), None).await.unwrap();
    assert_eq!(row.done_bytes, 1000, "the part file is resumed from");
    done(&s.r.lm, &d).await;
    assert_eq!(std::fs::read(&d).unwrap(), s.data, "the answer 200 started the file again and the whole file was hashed");
    assert!(s.hub.seen().iter().any(|x| x.range.as_deref() == Some("bytes=1000-")), "the range was asked for");
}

#[tokio::test]
async fn a_dataset_row_without_any_checksum_is_refused() {
    let s = setup(5000).await;
    let invalid = |r: Result<DownloadRow, Refusal>| matches!(r, Err(Refusal::Invalid(ref m)) if m == NO_CHECKSUM);
    assert!(invalid(start(&s, 5000, None, None).await), "neither hash");
    let (good_sha, good_blob) = (sha(&s.data), git_sha1(&s.data));
    assert!(invalid(start(&s, 5000, Some(&good_sha), Some(&good_blob)).await), "both: one pin only");
    assert!(invalid(start(&s, 5000, Some("abc"), None).await), "not 64 hex");
    assert!(invalid(start(&s, 5000, Some(&good_sha.to_uppercase()), None).await), "lower-case hex only");
    assert!(invalid(start(&s, 5000, None, Some(&"g".repeat(40))).await), "not hex");
    assert!(s.r.lm.download_rows().is_empty() && s.hub.file_requests() == 0, "nothing was queued or fetched");
    // A row that reached the list without a checksum anyway (a hand-edited downloads file) is never put in place.
    let row = DownloadRow {
        id: "dl-handmade01".into(),
        repo: DATASET_GROUP.into(),
        file: file_id(),
        dest: dest(&s.r.lm).to_string_lossy().into_owned(),
        size_bytes: 5000,
        sha256: String::new(),
        done_bytes: 0,
        state: DlState::Queued,
        error: None,
        url: Some(format!("{}{}", s.hub.base(), resolve(PATH))),
        capped: false,
        transfer: String::new(),
        blob: None,
    };
    s.r.lm.downloads.lock().unwrap().rows.push(row);
    s.r.lm.pump();
    assert_eq!(failed(&s.r.lm).await, NO_CHECKSUM);
    nothing_written(&s.r.lm);
}

#[tokio::test]
async fn old_rows_without_blob_still_load() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let file = r.lm.dirs.data.join("models").join("downloads.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // A saved downloads file of the shape before the field (written by hand here).
    let saved = serde_json::json!({"schemaVersion": 1, "rows": [
        {"id": "dl-0011223344", "repo": "acme/Tiny-GGUF", "file": "Tiny-Q4_K_M.gguf", "dest": "/x/Tiny-Q4_K_M.gguf", "sizeBytes": 10, "sha256": "0".repeat(64), "doneBytes": 0, "state": "paused"},
        {"id": "dl-5566778899", "repo": "ocr", "file": "eng.traineddata", "dest": "/x/eng.traineddata", "sizeBytes": 10, "sha256": "1".repeat(64), "doneBytes": 0, "state": "failed", "error": "x", "url": "https://github.com/x"}
    ]});
    std::fs::write(&file, saved.to_string()).unwrap();
    r.lm.restore();
    let rows = r.lm.download_rows();
    assert_eq!(rows.len(), 2, "both rows load");
    assert!(rows.iter().all(|x| x.blob.is_none()));
    let text = serde_json::to_string(&rows[0]).unwrap();
    assert!(!text.contains("blob"), "a row without a blob id writes no field: {text}");
}
