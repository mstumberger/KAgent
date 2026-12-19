//! Install and Remove (local-speech.md section 5) against the fake file host of the Local models tests, on loopback: the licence tick,
//! the exact addresses, the caps, the hashes (pinned, first use, changed later), and what Remove deletes. No network, no real file.

use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::engines::Catalog;
use super::LocalSpeech;
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::pull::Refusal;
use crate::local_models::tests::{rig, Rig};

const TINY: &str = "/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin";
const ARTUR: &str = "/rhasspy/piper-voices/resolve/main/sl/sl_SI/artur/medium/";

pub(crate) struct Setup {
    /// Holds the temporary folder and the downloads.
    pub _r: Rig,
    pub hub: FakeHub,
    pub local: Arc<LocalSpeech>,
    pub root: std::path::PathBuf,
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The catalog moved to the fake, changed by `edit` (a cap, a pinned hash).
pub(crate) async fn setup(edit: impl Fn(&mut Catalog)) -> Setup {
    let mut r = rig(None, 8000).await;
    let hub = FakeHub::start().await;
    let mut catalog = Catalog::shipped().on_host(&hub.base());
    edit(&mut catalog);
    Arc::get_mut(&mut r.lm).unwrap().speech_files = Hub::speech_for_test(catalog.clone(), r._dir.path().join("config/none.secret"));
    let root = r._dir.path().join("data/speech");
    let local = LocalSpeech::with(catalog, root.clone(), r.settings.clone());
    local.connect(r.lm.clone());
    Setup { _r: r, hub, local, root }
}

async fn wait(local: &LocalSpeech, engine: &str, choice: &str, want: &str) -> serde_json::Value {
    for _ in 0..800 {
        let v = local.choice_state(engine, choice);
        if v["state"] == want {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout waiting for {engine}/{choice} {want}: {}", local.choice_state(engine, choice));
}

/// Every file under the speech folder (names relative to it), records excluded.
fn files(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(d: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                if rel != "installed.json" && rel != "known.json" {
                    out.push(rel);
                }
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

#[tokio::test]
async fn without_the_licence_tick_nothing_is_fetched_or_written() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, b"tiny model".to_vec());
    let e = s.local.install("whisper", "tiny", false).await.unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(m) if m.contains("licenceAccepted")), "{e:?}");
    assert!(s.hub.seen().is_empty(), "the file host saw nothing");
    assert!(!s.root.exists(), "nothing was written");
    assert!(matches!(s.local.install("whisper", "large-v3", true).await.unwrap_err(), Refusal::Missing(_)));
    assert!(matches!(s.local.install("ffmpeg", "x", true).await.unwrap_err(), Refusal::Missing(_)));
    assert!(s.hub.seen().is_empty());
}

#[tokio::test]
async fn the_owners_install_fetches_the_catalogs_files_and_records_their_hash() {
    let s = setup(|_| {}).await;
    let (onnx, json, card) = (b"voice weights".to_vec(), b"{\"audio\":{}}".to_vec(), b"License: CC BY 4.0".to_vec());
    s.hub.file(&format!("{ARTUR}sl_SI-artur-medium.onnx"), onnx.clone());
    s.hub.file(&format!("{ARTUR}sl_SI-artur-medium.onnx.json"), json.clone());
    s.hub.file(&format!("{ARTUR}MODEL_CARD"), card.clone());
    s.local.install("piper", "sl_SI-artur-medium", true).await.unwrap();
    wait(&s.local, "piper", "sl_SI-artur-medium", "installed").await;
    assert!(s.local.installed("piper", "sl_SI-artur-medium"));
    assert_eq!(files(&s.root), ["piper/sl_SI-artur-medium/MODEL_CARD", "piper/sl_SI-artur-medium/sl_SI-artur-medium.onnx", "piper/sl_SI-artur-medium/sl_SI-artur-medium.onnx.json"]);
    let url = format!("{}{ARTUR}sl_SI-artur-medium.onnx", s.hub.base());
    assert_eq!(s.local.store.known(&url).unwrap().sha256, sha(&onnx), "the first download's hash is recorded");
    assert!(s.hub.seen().iter().all(|x| x.path.starts_with(ARTUR) && x.authorization.is_none()), "only the catalog's paths, never a token");
    use std::os::unix::fs::MetadataExt;
    assert_eq!(std::fs::metadata(&s.root).unwrap().mode() & 0o777, 0o700, "a folder only the user can write");
    assert!(matches!(s.local.install("piper", "sl_SI-artur-medium", true).await.unwrap_err(), Refusal::Conflict(_)), "already installed");
}

#[tokio::test]
async fn a_redirect_to_another_host_is_refused_and_nothing_is_left() {
    let s = setup(|_| {}).await;
    s.hub.redirect(TINY, "https://evil.example/elsewhere/ggml-tiny.bin");
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("evil.example") && v["error"].as_str().unwrap().contains("not where local speech files come from"), "{v}");
    // A redirect over http to this very machine is refused too.
    s.hub.redirect(TINY, &format!("http://localhost:{}/elsewhere/ggml-tiny.bin", s.hub.addr.port()));
    s.hub.file("/elsewhere/ggml-tiny.bin", b"evil".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("https only"), "{v}");
    assert!(!s.hub.seen().iter().any(|x| x.path.starts_with("/elsewhere")), "the other address was never asked");
    assert!(files(&s.root).is_empty(), "nothing left on disk: {:?}", files(&s.root));
}

#[tokio::test]
async fn a_file_over_its_cap_or_without_a_size_is_refused_and_nothing_is_left() {
    let s = setup(|c| c.engines[0].choices.iter_mut().find(|x| x.id == "tiny").unwrap().files[0].max_bytes = 8).await;
    s.hub.file(TINY, b"0123456789".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("larger than its limit"), "{v}");
    assert!(files(&s.root).is_empty(), "{:?}", files(&s.root));
    // A server that gives no size: refused, the cap would be the only bound and a cut stream would be taken for the file.
    s.hub.file(TINY, b"0123".to_vec());
    s.hub.no_length(true);
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("gave no size"), "{v}");
    assert!(files(&s.root).is_empty());
    assert!(s.local.store.known(&format!("{}{TINY}", s.hub.base())).is_none(), "nothing recorded");
}

#[tokio::test]
async fn a_wrong_pinned_hash_and_a_changed_file_later_are_refused_and_deleted() {
    let s = setup(|c| c.engines[0].choices.iter_mut().find(|x| x.id == "small").unwrap().files[0].sha256 = Some("0".repeat(64))).await;
    s.hub.file("/ggerganov/whisper.cpp/resolve/main/ggml-small.bin", b"small model".to_vec());
    s.local.install("whisper", "small", true).await.unwrap();
    let v = wait(&s.local, "whisper", "small", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("differs from its checksum"), "{v}");
    assert!(files(&s.root).is_empty());
    // Trust on first use: the first tiny is recorded; after a Remove the host serves another file, and it is refused.
    s.hub.file(TINY, b"first tiny".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    s.local.remove("whisper", "tiny").unwrap();
    s.hub.file(TINY, b"other tiny".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("differs from its checksum"), "{v}");
    assert!(files(&s.root).is_empty(), "{:?}", files(&s.root));
    assert_eq!(s.local.store.known(&format!("{}{TINY}", s.hub.base())).unwrap().sha256, sha(b"first tiny"), "the first hash stays");
}

#[tokio::test]
async fn remove_deletes_only_what_install_put_there() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, b"tiny model".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    let dir = s.root.join("whisper");
    std::fs::write(dir.join("notes.txt"), b"the owner's").unwrap();
    std::fs::write(dir.join("ggml-base.bin"), b"the owner's own copy").unwrap();
    assert_eq!(s.local.remove("whisper", "tiny").unwrap(), 10);
    assert_eq!(files(&s.root), ["whisper/ggml-base.bin", "whisper/notes.txt"], "the planted neighbours survive");
    assert!(!s.local.installed("whisper", "tiny"));
    // A file of a catalog name KAgent did not download is never overwritten.
    let e = s.local.install("whisper", "base", true).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("did not download it")), "{e:?}");
    assert_eq!(std::fs::read(dir.join("ggml-base.bin")).unwrap(), b"the owner's own copy");
}
