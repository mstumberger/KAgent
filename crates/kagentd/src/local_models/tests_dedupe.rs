//! The same file is kept once (models-folder.md section 7): a file with the Hub's size and SHA-256 that is already in the models folder
//! is hard linked and nothing is downloaded; the identity is the SHA-256 of the bytes, never the name or the size alone. Against a fake
//! Hub on loopback that counts its requests; temporary folders only.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sha2::{Digest, Sha256};

use super::download::Started;
use super::hub::fake::FakeHub;
use super::hub::Hub;
use super::tests::{gpu, rig, Rig};

const FILE: &str = "Tiny-Q4_K_M.gguf";

fn bytes(n: usize, seed: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + i / 7 + seed) % 251) as u8).collect()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

struct Setup {
    r: Rig,
    hub: FakeHub,
}

async fn setup() -> Setup {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let hub = FakeHub::start().await;
    let token = r.lm.dirs.config.join("hf.secret");
    Arc::get_mut(&mut r.lm).unwrap().hub = Hub::for_test(hub.base(), token);
    std::fs::create_dir_all(r.lm.models_dir()).unwrap();
    Setup { r, hub }
}

impl Setup {
    /// The Hub serves `data` as `<repo>/<file>`.
    fn serve(&self, repo: &str, data: &[u8]) {
        let sibling = json!({"rfilename": FILE, "size": data.len(), "lfs": {"sha256": sha(data), "size": data.len()}});
        self.hub.json(&format!("/api/models/{repo}"), 200, json!({"id": repo, "author": "acme", "gated": false, "siblings": [sibling], "tags": ["license:apache-2.0"]}));
        self.hub.file(&format!("/{repo}/resolve/main/{FILE}"), data.to_vec());
    }

    fn fetched(&self, repo: &str) -> usize {
        self.hub.seen().iter().filter(|x| x.path == format!("/{repo}/resolve/main/{FILE}")).count()
    }

    async fn done(&self) {
        for _ in 0..600 {
            if self.r.lm.download_rows().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timeout: {:?}", self.r.lm.download_rows());
    }

    fn dest(&self, repo: &str) -> PathBuf {
        self.r.lm.models_dir().join("kagent/hf").join(repo).join(FILE)
    }

    /// A file of another program at `<models>/<tool>/<author>/<file>`.
    fn foreign(&self, data: &[u8]) -> PathBuf {
        let p = self.r.lm.models_dir().join("unsloth/Tiny").join("other.gguf");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (x, y) = (std::fs::metadata(a).unwrap(), std::fs::metadata(b).unwrap());
    (x.dev(), x.ino()) == (y.dev(), y.ino())
}

#[tokio::test]
async fn the_same_file_asked_twice_is_downloaded_once() {
    let s = setup().await;
    let data = bytes(600_000, 0);
    s.serve("acme/One-GGUF", &data);
    s.serve("acme/Two-GGUF", &data);
    assert!(matches!(s.r.lm.start_one("acme/One-GGUF", FILE).await.unwrap(), Started::Queued(_)));
    s.done().await;
    // The same bytes under another repository: linked to the first, not fetched.
    let second = s.r.lm.start_one("acme/Two-GGUF", FILE).await.unwrap();
    assert_eq!(second, Started::Linked(s.dest("acme/Two-GGUF")));
    assert_eq!(s.fetched("acme/One-GGUF"), 1);
    assert_eq!(s.fetched("acme/Two-GGUF"), 0, "no request for the second file's bytes");
    assert!(same_file(&s.dest("acme/One-GGUF"), &s.dest("acme/Two-GGUF")), "one file, two names");
    assert!(s.r.lm.download_rows().is_empty());
    // The same file asked for again is refused: it is already there.
    assert!(s.r.lm.start_one("acme/Two-GGUF", FILE).await.is_err());
}

#[tokio::test]
async fn a_foreign_file_with_the_hubs_hash_is_hard_linked_and_nothing_downloaded() {
    let s = setup().await;
    let data = bytes(600_000, 1);
    let foreign = s.foreign(&data);
    s.serve("acme/Tiny-GGUF", &data);
    let out = s.r.lm.start_one("acme/Tiny-GGUF", FILE).await.unwrap();
    assert_eq!(out, Started::Linked(s.dest("acme/Tiny-GGUF")));
    assert_eq!(s.fetched("acme/Tiny-GGUF"), 0, "nothing was downloaded");
    assert!(same_file(&foreign, &s.dest("acme/Tiny-GGUF")));
    assert_eq!(std::fs::read(&foreign).unwrap(), data, "the other program's file is as it was");
    // The record of its hash does not make it KAgent's: it is not in the files KAgent made, and it cannot be removed.
    assert!(!s.r.lm.recorded_files().contains(&foreign));
    assert!(s.r.lm.recorded_files().contains(&s.dest("acme/Tiny-GGUF")), "the link KAgent made is its own");
}

#[tokio::test]
async fn a_same_size_file_with_another_hash_is_not_linked() {
    let s = setup().await;
    let data = bytes(600_000, 2);
    let foreign = s.foreign(&bytes(600_000, 3));
    s.serve("acme/Tiny-GGUF", &data);
    let out = s.r.lm.start_one("acme/Tiny-GGUF", FILE).await.unwrap();
    assert!(matches!(out, Started::Queued(_)), "{out:?}");
    s.done().await;
    assert_eq!(std::fs::read(s.dest("acme/Tiny-GGUF")).unwrap(), data);
    assert!(!same_file(&foreign, &s.dest("acme/Tiny-GGUF")), "a different file was never linked on its size");
    assert_eq!(s.fetched("acme/Tiny-GGUF"), 1);
}

#[tokio::test]
async fn a_foreign_file_changed_after_hashing_is_hashed_again() {
    let s = setup().await;
    let (a, w) = (bytes(600_000, 4), bytes(600_000, 5));
    let foreign = s.foreign(&a);
    s.serve("acme/One-GGUF", &bytes(600_000, 6));
    // Its hash is read and recorded (it is not the file asked for).
    s.r.lm.start_one("acme/One-GGUF", FILE).await.unwrap();
    s.done().await;
    assert!(s.r.lm.known_files().iter().any(|k| k.path == foreign && k.sha256 == sha(&a)), "read once and recorded");
    // The other program replaces it with the same size and another content, a later time.
    std::fs::write(&foreign, &w).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(30);
    std::fs::File::options().write(true).open(&foreign).unwrap().set_modified(later).unwrap();
    s.serve("acme/Two-GGUF", &w);
    let out = s.r.lm.start_one("acme/Two-GGUF", FILE).await.unwrap();
    assert_eq!(out, Started::Linked(s.dest("acme/Two-GGUF")), "the old hash was not trusted");
    assert!(s.r.lm.known_files().iter().any(|k| k.path == foreign && k.sha256 == sha(&w)));
}

#[tokio::test]
async fn exdev_falls_back_to_download() {
    let s = setup().await;
    let data = bytes(600_000, 7);
    let foreign = s.foreign(&data);
    s.serve("acme/Tiny-GGUF", &data);
    s.r.lm.link_exdev.store(true, Ordering::SeqCst);
    let out = s.r.lm.start_one("acme/Tiny-GGUF", FILE).await.unwrap();
    assert!(matches!(out, Started::Queued(_)), "{out:?}");
    s.done().await;
    assert_eq!(std::fs::read(s.dest("acme/Tiny-GGUF")).unwrap(), data);
    assert!(!same_file(&foreign, &s.dest("acme/Tiny-GGUF")));
    assert_eq!(s.fetched("acme/Tiny-GGUF"), 1);
}
