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

pub(crate) const TINY: &str = "/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin";
const ARTUR: &str = "/rhasspy/piper-voices/resolve/main/sl/sl_SI/artur/medium/";

pub(crate) struct Setup {
    /// Holds the temporary folder and the downloads.
    pub _r: Rig,
    pub hub: FakeHub,
    pub local: Arc<LocalSpeech>,
    pub root: std::path::PathBuf,
    /// `<models>/kagent/speech`: where the model files are.
    pub models: std::path::PathBuf,
}

pub(crate) fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The catalog moved to the fake, changed by `edit` (a cap, a pinned hash).
pub(crate) async fn setup(edit: impl Fn(&mut Catalog)) -> Setup {
    let mut r = rig(None, 8000).await;
    let hub = FakeHub::start().await;
    let mut catalog = Catalog::shipped().on_host(&hub.base());
    edit(&mut catalog);
    Arc::get_mut(&mut r.lm).unwrap().speech_files = Hub::speech_for_test(catalog.clone());
    let root = r._dir.path().join("data/speech");
    let local = LocalSpeech::with(catalog, root.clone(), r.settings.clone());
    local.connect(r.lm.clone());
    let models = r.lm.models_dir().join("kagent/speech");
    Setup { _r: r, hub, local, root, models }
}

pub(crate) async fn wait(local: &LocalSpeech, engine: &str, choice: &str, want: &str) -> serde_json::Value {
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
pub(crate) fn files(root: &std::path::Path) -> Vec<String> {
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
    assert_eq!(files(&s.models), ["piper/sl_SI-artur-medium/MODEL_CARD", "piper/sl_SI-artur-medium/sl_SI-artur-medium.onnx", "piper/sl_SI-artur-medium/sl_SI-artur-medium.onnx.json"]);
    let url = format!("{}{ARTUR}sl_SI-artur-medium.onnx", s.hub.base());
    assert_eq!(s.local.store.known(&url).unwrap().unwrap().sha256, sha(&onnx), "the first download's hash is recorded");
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
    assert!(files(&s.models).is_empty(), "nothing left on disk: {:?}", files(&s.models));
}

#[tokio::test]
async fn a_file_over_its_cap_or_without_a_size_is_refused_and_nothing_is_left() {
    let s = setup(|c| c.engines[0].choices.iter_mut().find(|x| x.id == "tiny").unwrap().files[0].max_bytes = 8).await;
    s.hub.file(TINY, b"0123456789".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("larger than its limit"), "{v}");
    assert!(files(&s.models).is_empty(), "{:?}", files(&s.models));
    // A server that gives no size: refused, the cap would be the only bound and a cut stream would be taken for the file.
    s.hub.file(TINY, b"0123".to_vec());
    s.hub.no_length(true);
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("gave no size"), "{v}");
    assert!(files(&s.models).is_empty());
    assert!(s.local.store.known(&format!("{}{TINY}", s.hub.base())).unwrap().is_none(), "nothing recorded");
}

#[tokio::test]
async fn a_wrong_pinned_hash_and_a_changed_file_later_are_refused_and_deleted() {
    let s = setup(|c| c.engines[0].choices.iter_mut().find(|x| x.id == "small").unwrap().files[0].sha256 = Some("0".repeat(64))).await;
    s.hub.file("/ggerganov/whisper.cpp/resolve/main/ggml-small.bin", b"small model".to_vec());
    s.local.install("whisper", "small", true).await.unwrap();
    let v = wait(&s.local, "whisper", "small", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("differs from its checksum"), "{v}");
    assert!(files(&s.models).is_empty());
    // Trust on first use: the first tiny is recorded; after a Remove the host serves another file, and it is refused.
    s.hub.file(TINY, b"first tiny".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    s.local.remove("whisper", "tiny", false).unwrap();
    s.hub.file(TINY, b"other tiny".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    assert!(v["error"].as_str().unwrap().contains("differs from its checksum"), "{v}");
    assert!(files(&s.models).is_empty(), "{:?}", files(&s.models));
    let url = format!("{}{TINY}", s.hub.base());
    assert_eq!(s.local.store.known(&url).unwrap().unwrap().sha256, sha(b"first tiny"), "the first hash stays");
    // A genuine new version upstream: only the owner's tick at Remove forgets the fingerprint, then the new file is taken.
    s.local.remove("whisper", "tiny", true).unwrap();
    assert!(s.local.store.known(&url).unwrap().is_none());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    assert_eq!(s.local.store.known(&url).unwrap().unwrap().sha256, sha(b"other tiny"));
}

/// NIT 13 of the first security review: a stream shorter than its Content-Length fails, keeps nothing and promises no Resume; a pause
/// of a speech row keeps nothing either.
#[tokio::test]
async fn a_stream_shorter_than_its_size_fails_and_keeps_nothing() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, vec![7u8; 640_000]);
    // Slow: the answer's head goes out before the break (else the break comes before any answer, a different failure).
    s.hub.slow(true);
    s.hub.break_next_after(200_000);
    s.local.install("whisper", "tiny", true).await.unwrap();
    let v = wait(&s.local, "whisper", "tiny", "failed").await;
    let e = v["error"].as_str().unwrap();
    assert!(e.contains("broke off") && e.contains("nothing of it was kept") && !e.contains("Resume"), "{e}");
    assert!(files(&s.models).is_empty(), "{:?}", files(&s.models));
    // A speech row is never paused (review 2, N4): the pause is refused and the row goes on; Cancel stops it and keeps nothing.
    s.local.install("whisper", "tiny", true).await.unwrap();
    let row = loop {
        let r = s._r.lm.download_rows().into_iter().find(|r| r.repo == super::install::GROUP && r.done_bytes > 0);
        if let Some(r) = r {
            break r;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let e = s._r.lm.pause_download(&row.id).unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("cannot be paused")), "{e:?}");
    assert_eq!(s.local.choice_state("whisper", "tiny")["state"], "downloading");
    s._r.lm.cancel_download(&row.id).unwrap();
    for _ in 0..400 {
        if s._r.lm.download_rows().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(files(&s.models).is_empty(), "a cancelled speech row keeps nothing: {:?}", files(&s.models));
}

/// NIT 14: a row that finishes after its choice was removed deletes its file and records nothing.
#[tokio::test]
async fn a_download_that_finishes_after_remove_records_nothing() {
    let s = setup(|_| {}).await;
    s.hub.slow(true);
    s.hub.file(TINY, vec![1u8; 300_000]);
    s.local.install("whisper", "tiny", true).await.unwrap();
    let row = loop {
        if let Some(r) = s._r.lm.download_rows().into_iter().find(|r| r.repo == super::install::GROUP) {
            break r;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    s.local.remove("whisper", "tiny", false).unwrap();
    // The transfer had already renamed its file into place when Remove came: the finish hook runs anyway.
    s.local.store.make_choice_dir("whisper", "tiny").unwrap();
    std::fs::write(&row.dest, vec![1u8; 300_000]).unwrap();
    let mut done = row.clone();
    done.sha256 = sha(&[1u8; 300_000]);
    s.local.finished(&done);
    assert!(!std::path::Path::new(&row.dest).exists() && !s.local.installed("whisper", "tiny"), "the file went, nothing is installed");
    assert!(s.local.store.known(&format!("{}{TINY}", s.hub.base())).unwrap().is_none(), "no fingerprint recorded");
}

/// NIT 14: a file at the catalog's path that installed.json does not list (a stop between the rename and the record).
#[tokio::test]
async fn a_file_left_unrecorded_is_taken_when_its_hash_is_the_recorded_one_and_refused_when_not() {
    let s = setup(|_| {}).await;
    let url = format!("{}{TINY}", s.hub.base());
    s.local.store.remember(&url, super::store::Known { sha256: sha(b"tiny model"), size: 10 }).unwrap();
    let dir = s.local.store.make_choice_dir("whisper", "tiny").unwrap();
    std::fs::write(dir.join("ggml-tiny.bin"), b"tiny model").unwrap();
    s.local.install("whisper", "tiny", true).await.unwrap();
    assert!(s.local.installed("whisper", "tiny") && s.hub.seen().is_empty(), "taken as installed, nothing fetched");
    s.local.remove("whisper", "tiny", false).unwrap();
    s.local.store.make_choice_dir("whisper", "tiny").unwrap();
    std::fs::write(dir.join("ggml-tiny.bin"), b"something else").unwrap();
    let e = s.local.install("whisper", "tiny", true).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("differs from the file KAgent downloaded before")), "{e:?}");
    assert_eq!(std::fs::read(dir.join("ggml-tiny.bin")).unwrap(), b"something else", "left as it is");
}

/// NIT 11: the client of the speech files has no token at all.
#[tokio::test]
async fn the_speech_client_never_holds_a_token() {
    let h = Hub::speech();
    assert!(h.token().await.is_none());
    assert!(h.set_token("hf_x").await.is_err(), "nothing can be stored for it");
    assert!(h.token().await.is_none());
}

#[tokio::test]
async fn remove_deletes_only_what_install_put_there() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, b"tiny model".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    let dir = s.models.join("whisper");
    std::fs::write(dir.join("notes.txt"), b"the owner's").unwrap();
    std::fs::write(dir.join("ggml-base.bin"), b"the owner's own copy").unwrap();
    assert_eq!(s.local.remove("whisper", "tiny", false).unwrap(), 10);
    assert_eq!(files(&s.models), ["whisper/ggml-base.bin", "whisper/notes.txt"], "the planted neighbours survive");
    assert!(!s.local.installed("whisper", "tiny"));
    // A file at a catalog path with no fingerprint recorded is downloaded over (local-speech.md section 5); a link there is refused.
    s.hub.file("/ggerganov/whisper.cpp/resolve/main/ggml-base.bin", b"base model".to_vec());
    s.local.install("whisper", "base", true).await.unwrap();
    wait(&s.local, "whisper", "base", "installed").await;
    assert_eq!(std::fs::read(dir.join("ggml-base.bin")).unwrap(), b"base model");
    assert_eq!(std::fs::read(dir.join("notes.txt")).unwrap(), b"the owner's");
    std::os::unix::fs::symlink("/etc/hostname", dir.join("ggml-small.bin")).unwrap();
    assert!(matches!(s.local.install("whisper", "small", true).await.unwrap_err(), Refusal::Conflict(m) if m.contains("not a plain file")));
}

#[tokio::test]
async fn whisper_gets_a_model_inside_the_folder() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, b"tiny model".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    let root = s._r.lm.models_root().unwrap();
    let real = root.real().join("kagent/speech/whisper/ggml-tiny.bin");
    assert!(real.is_file(), "the model is under <models>/kagent/speech");
    assert!(!s.root.join("whisper").exists(), "nothing of it is under the data folder");
    assert_eq!(s.local.store.root, s.root, "the records stay in the data folder");
    s.local.settings.write().unwrap().patch(serde_json::json!({"voice": {"whisperProgram": "/usr/bin/whisper-cli"}})).unwrap();
    let ready = s.local.ready("local-whisper", "tiny").unwrap();
    assert_eq!((ready.model, ready.dir), (real.clone(), real.parent().unwrap().to_path_buf()), "the program gets the admitted real paths");
    // A link out of the folder in the model's place is not run.
    std::fs::remove_file(&real).unwrap();
    let outside = s._r._dir.path().join("elsewhere.bin");
    std::fs::write(&outside, b"tiny model").unwrap();
    std::os::unix::fs::symlink(&outside, &real).unwrap();
    assert!(!s.local.installed("whisper", "tiny") || s.local.ready("local-whisper", "tiny").is_err(), "a link out of the folder is never handed to the program");
}

/// Piper opens the voice's `.onnx.json` by name beside the model: a link out of the folder there is refused like one in the model's place
/// (models-folder.md section 6, fix round S4).
#[tokio::test]
async fn every_file_a_voice_program_opens_is_asked_of_the_guard() {
    let s = setup(|_| {}).await;
    let json = b"{\"audio\":{}}".to_vec();
    s.hub.file(&format!("{ARTUR}sl_SI-artur-medium.onnx"), b"voice weights".to_vec());
    s.hub.file(&format!("{ARTUR}sl_SI-artur-medium.onnx.json"), json.clone());
    s.hub.file(&format!("{ARTUR}MODEL_CARD"), b"License: CC BY 4.0".to_vec());
    s.local.install("piper", "sl_SI-artur-medium", true).await.unwrap();
    wait(&s.local, "piper", "sl_SI-artur-medium", "installed").await;
    s.local.settings.write().unwrap().patch(serde_json::json!({"voice": {"piperProgram": "/usr/bin/python3"}})).unwrap();
    assert!(s.local.ready("local-piper", "sl_SI-artur-medium").is_ok());
    let side = s._r.lm.models_root().unwrap().real().join("kagent/speech/piper/sl_SI-artur-medium/sl_SI-artur-medium.onnx.json");
    std::fs::remove_file(&side).unwrap();
    let outside = s._r._dir.path().join("elsewhere.onnx.json");
    std::fs::write(&outside, &json).unwrap();
    std::os::unix::fs::symlink(&outside, &side).unwrap();
    assert!(s.local.ready("local-piper", "sl_SI-artur-medium").is_err(), "the voice's settings file through a link out of the folder is not handed over");
}

#[tokio::test]
async fn speech_is_refused_when_the_folder_is_missing() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, b"tiny model".to_vec());
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    let gone = s._r._dir.path().join("disk/models");
    s._r.settings.write().unwrap().extra.insert("models".into(), serde_json::json!({"dir": gone}));
    s.local.settings.write().unwrap().patch(serde_json::json!({"voice": {"whisperProgram": "/usr/bin/whisper-cli"}})).unwrap();
    assert!(!s.local.installed("whisper", "tiny"), "nothing is found when the folder is not there");
    let why = s.local.ready("local-whisper", "tiny").unwrap_err();
    assert!(why.contains("is not available") || why.contains("not installed"), "{why}");
    let e = s.local.install("whisper", "base", true).await.unwrap_err();
    assert!(format!("{e:?}").contains("is not available"), "{e:?}");
    assert!(!gone.exists(), "nothing was made where the disk should be");
}

#[tokio::test]
async fn a_model_in_the_old_folder_is_shown_as_the_moves_and_its_install_is_refused() {
    use crate::local_models::move_root::waiting::IN_OLD_FOLDER;
    let s = setup(|_| {}).await;
    // whisper tiny where KAgent kept speech files before the models folder (`<data>/speech`, named by installed.json).
    let old = s.root.join("whisper/ggml-tiny.bin");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, b"OLD TINY").unwrap();
    let record = serde_json::json!({"schemaVersion": 1, "choices": [{"engine": "whisper", "choice": "tiny", "files": [{"name": "ggml-tiny.bin", "size": 8, "sha256": sha(b"OLD TINY")}]}]});
    std::fs::write(s.root.join("installed.json"), record.to_string()).unwrap();
    s._r.lm.models_root_to_write().unwrap();
    let v = s.local.view();
    let tiny = v["engines"][0]["choices"].as_array().unwrap().iter().find(|c| c["id"] == "tiny").unwrap().clone();
    assert_eq!((tiny["installed"].as_bool(), tiny["inOldFolder"].as_str()), (Some(false), old.to_str()), "{tiny}");
    let e = s.local.install("whisper", "tiny", true).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains(IN_OLD_FOLDER)), "{e:?}");
    assert_eq!(s.hub.file_requests(), 0, "nothing was downloaded");
    assert!(!s.models.join("whisper/ggml-tiny.bin").exists() && old.exists());
    // Another choice is offered as before.
    let base = v["engines"][0]["choices"].as_array().unwrap().iter().find(|c| c["id"] == "base").unwrap().clone();
    assert!(base["inOldFolder"].is_null(), "{base}");
}
