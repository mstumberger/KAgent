//! The install of ocr.md section 10.3 against a fake file host on loopback: the checksum before the unpacking, an unsafe archive, the
//! pull and the pin check, the licence, the language data and the removal. The `lit` of these tests is a shell script in a tarball.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::locations::Locations;
use super::pins::{Pin, Pins};
use super::*;
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::pull::Refusal;
use crate::local_models::tests::{rig, Rig};

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

const LIT: &str = "#!/bin/sh\ncase \"$1\" in\n--version) echo 'lit 9.9.9';;\nmodels) d=\"$LITEPARSE_MODEL_DIR/ocria-nano\"; mkdir -p \"$d\"; printf aaaa > \"$d/det.onnx\"; printf 'THE LICENCE TEXT' > \"$d/LICENSE\";;\nesac\n";

/// A tarball of the stand-in `lit` made by the system `tar`.
fn tarball(work: &Path, lit: &str, extra: &[&str]) -> Vec<u8> {
    let top = work.join("src/lit-linux-x64");
    std::fs::create_dir_all(&top).unwrap();
    crate::ocr::run::tests::script(&top, "lit", lit.trim_start_matches("#!/bin/sh\n"));
    let out = work.join("lit.tgz");
    let status = std::process::Command::new("tar").current_dir(work).args(["-czf"]).arg(&out).args(extra).args(["-C", "src", "lit-linux-x64"]).status().unwrap();
    assert!(status.success());
    std::fs::read(out).unwrap()
}

struct Setup {
    r: Rig,
    hub: FakeHub,
    ocr: Arc<Ocr>,
    root: std::path::PathBuf,
    /// `<models>/kagent/ocr`: the model package and the language data.
    models: std::path::PathBuf,
}

async fn setup(tar: &[u8], tessdata: &[(&str, &[u8])], model_aaaa: &[u8]) -> Setup {
    let mut r = rig(None, 8000).await;
    let hub = FakeHub::start().await;
    hub.file("/dl/lit.tgz", tar.to_vec());
    for (name, bytes) in tessdata {
        hub.file(&format!("/dl/{name}"), bytes.to_vec());
    }
    Arc::get_mut(&mut r.lm).unwrap().external = Hub::for_test(hub.base(), r._dir.path().join("config/none.secret"));
    let root = r._dir.path().join("data/ocr");
    let mut loc = Locations::under(&root);
    loc.tesseract = None;
    loc.pins = Arc::new(Pins {
        lit_url: format!("{}/dl/lit.tgz", hub.base()),
        lit_version: "9.9.9".into(),
        tarball: Pin::new("lit-linux-x64.tar.gz", tar.len() as u64, &sha(tar)),
        model_files: vec![Pin::new("det.onnx", 4, &sha(model_aaaa)), Pin::new("LICENSE", 16, &sha(b"THE LICENCE TEXT"))],
        tessdata_url: format!("{}/dl/", hub.base()),
        tessdata: tessdata.iter().map(|(n, b)| Pin::new(n, b.len() as u64, &sha(b))).collect(),
        licence_url: format!("{}/licence/LICENSE", hub.base()),
    });
    let settings = Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults()));
    let ocr = Ocr::with_locations(loc, settings);
    ocr.connect(r.lm.clone(), r.lm.events.clone());
    let models = ocr.loc.folder.models_root_to_write().unwrap().path().join("kagent/ocr");
    Setup { r, hub, ocr, root, models }
}

async fn wait_state(ocr: &Ocr, section: &str, want: &str) -> Value {
    for _ in 0..800 {
        let v = ocr.view().await;
        let at = if section == "tessdata" { &v["tesseract"]["tessdata"] } else { &v[section] };
        if at["state"] == want {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout waiting for {section} {want}: {}", ocr.view().await[section]);
}

#[tokio::test]
async fn ocria_is_refused_without_the_licence_and_nothing_is_downloaded() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    let e = s.ocr.install("ocria", false).await.unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(m) if m.contains("licence")), "{e:?}");
    assert!(s.hub.seen().is_empty(), "no request was made");
    assert!(!s.root.exists());
    assert_eq!(s.ocr.view().await["ocria"]["state"], "notInstalled");
    assert!(matches!(s.ocr.install("nope", true).await, Err(Refusal::Invalid(_))));
}

#[tokio::test]
async fn a_checked_tarball_is_unpacked_the_model_pulled_and_every_file_checked() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    let before = s.ocr.view().await;
    assert_eq!((before["ocria"]["installed"].clone(), before["ocria"]["licence"].clone()), (false.into(), Value::Null), "no licence text before the model is on disk");
    assert!(before["ocria"]["licenceSummary"].as_str().unwrap().contains("not open source") && before["ocria"]["licenceUrl"].as_str().unwrap().contains("OCRia-nano-1"));
    s.ocr.install("ocria", true).await.unwrap();
    let v = wait_state(&s.ocr, "ocria", "installed").await;
    assert_eq!(v["ocria"]["licence"], "THE LICENCE TEXT", "read from the downloaded LICENSE file");
    assert!(s.ocr.ocria_installed() && s.root.join("lit/lit").is_file() && s.models.join("models/ocria-nano/det.onnx").is_file());
    assert!(!s.root.join("lit/lit-linux-x64.tar.gz").exists(), "the tarball is removed after the unpacking");
    assert!(s.r.lm.download_rows().is_empty(), "the finished download left the list");
    assert!(matches!(s.ocr.install("ocria", true).await, Err(Refusal::Conflict(_))), "twice is a conflict");
    // Remove deletes the helper and the model.
    s.ocr.remove("ocria").await.unwrap();
    assert!(!s.root.join("lit").exists() && !s.models.join("models").exists() && !s.ocr.ocria_installed());
}

#[tokio::test]
async fn a_checksum_mismatch_deletes_the_file_and_nothing_is_unpacked() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    // The host serves other bytes of the same length.
    let mut bad = tar.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0xff;
    s.hub.file("/dl/lit.tgz", bad);
    s.ocr.install("ocria", true).await.unwrap();
    let v = wait_state(&s.ocr, "ocria", "failed").await;
    assert!(v["ocria"]["error"].as_str().unwrap().contains("checksum"), "{}", v["ocria"]);
    let lit_dir = s.root.join("lit");
    let left: Vec<_> = std::fs::read_dir(&lit_dir).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "the file was deleted and nothing was unpacked: {left:?}");
    assert!(!s.ocr.ocria_installed());
}

#[tokio::test]
async fn an_archive_with_an_unsafe_entry_is_refused_after_its_checksum_matched() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &["--transform", "s,^lit-linux-x64/lit,lit-linux-x64/../evil,"]);
    let s = setup(&tar, &[], b"aaaa").await;
    s.ocr.install("ocria", true).await.unwrap();
    let v = wait_state(&s.ocr, "ocria", "failed").await;
    assert!(v["ocria"]["error"].as_str().unwrap().contains("unsafe path"), "{}", v["ocria"]);
    assert!(!s.root.join("lit/lit").exists() && !s.root.join("evil").exists() && !s.root.join("lit/evil").exists());
}

#[tokio::test]
async fn a_model_file_that_does_not_match_its_pin_fails_the_install_and_removes_the_package() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    // The pin says another content for det.onnx than the pull writes.
    let s = setup(&tar, &[], b"bbbb").await;
    s.ocr.install("ocria", true).await.unwrap();
    let v = wait_state(&s.ocr, "ocria", "failed").await;
    assert!(v["ocria"]["error"].as_str().unwrap().contains("det.onnx did not match its checksum"), "{}", v["ocria"]);
    assert!(!s.models.join("models/ocria-nano").exists() && !s.ocr.ocria_installed());
}

#[tokio::test]
async fn a_helper_of_another_version_is_refused() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), &LIT.replace("9.9.9", "1.0.0"), &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    s.ocr.install("ocria", true).await.unwrap();
    let v = wait_state(&s.ocr, "ocria", "failed").await;
    assert!(v["ocria"]["error"].as_str().unwrap().contains("not the version"), "{}", v["ocria"]);
}

#[tokio::test]
async fn the_language_data_is_two_checked_downloads_and_removable() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let (eng, slv): (Vec<u8>, Vec<u8>) = ((0..50_000).map(|i| (i % 251) as u8).collect(), (0..30_000).map(|i| (i % 241) as u8).collect());
    let s = setup(&tar, &[("eng.traineddata", &eng), ("slv.traineddata", &slv)], b"aaaa").await;
    assert_eq!(s.ocr.view().await["tesseract"]["tessdata"]["state"], "notInstalled");
    s.ocr.install("tessdata", false).await.unwrap();
    let v = wait_state(&s.ocr, "tessdata", "installed").await;
    let _ = v;
    assert_eq!(std::fs::read(s.models.join("tessdata/slv.traineddata")).unwrap(), slv);
    assert!(s.ocr.loc.own_tessdata());
    assert_eq!(s.ocr.view().await["tesseract"]["tessdata"]["installed"], true);
    s.ocr.remove("tessdata").await.unwrap();
    assert!(!s.ocr.loc.own_tessdata() && !s.models.join("tessdata").exists());
}

#[tokio::test]
async fn the_full_licence_is_fetched_only_when_asked_and_read_from_the_file_once_the_package_is_there() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    s.hub.file("/licence/LICENSE", b"The publisher's licence, in full.\n<b>not html</b> # not markdown".to_vec());
    // The card and its refreshes never fetch it: only the owner's click does.
    for _ in 0..3 {
        s.ocr.view().await;
    }
    assert!(s.hub.seen().is_empty(), "nothing is requested until the click: {:?}", s.hub.seen());
    let (text, source) = s.ocr.licence().await.unwrap();
    assert_eq!((source, text.as_str()), ("huggingface", "The publisher's licence, in full.\n<b>not html</b> # not markdown"), "plain text as it is");
    assert_eq!(s.hub.seen().iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), vec!["/licence/LICENSE"]);
    assert!(s.hub.seen()[0].authorization.is_none(), "no token goes with it");
    // The package on disk: its own file, no request.
    std::fs::create_dir_all(s.models.join("models/ocria-nano")).unwrap();
    std::fs::write(s.models.join("models/ocria-nano/LICENSE"), "THE LICENCE TEXT").unwrap();
    std::fs::write(s.root.join("lit.marker"), b"").ok();
    let (text, source) = s.ocr.licence().await.unwrap();
    assert_eq!((source, text.as_str()), ("installed", "THE LICENCE TEXT"));
    assert_eq!(s.hub.seen().len(), 1, "the installed file is read without a request");
}

#[tokio::test]
async fn the_fetched_licence_is_cut_at_200_kb_and_a_missing_one_says_where_to_read_it() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    s.hub.file("/licence/LICENSE", "x".repeat(300 * 1024).into_bytes());
    let (text, source) = s.ocr.licence().await.unwrap();
    assert_eq!(source, "huggingface");
    assert!(text.len() > 200 * 1024 && text.len() < 200 * 1024 + 200 && text.ends_with("the rest is on the model page]"), "{}", text.len());
    s.hub.status("/licence/LICENSE", 404);
    let e = s.ocr.licence().await.unwrap_err();
    assert!(e.to_string().contains("model page"), "{e}");
    // A host that cannot be reached is the same answer, not a crash.
    s.hub.status("/licence/LICENSE", 500);
    assert!(s.ocr.licence().await.unwrap_err().to_string().contains("could not be fetched"));
}

#[tokio::test]
async fn ocr_model_dir_is_under_the_folder() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    s.ocr.install("ocria", true).await.unwrap();
    wait_state(&s.ocr, "ocria", "installed").await;
    let root = s.ocr.loc.folder.models_root().unwrap();
    let real = root.real().join("kagent/ocr/models");
    assert_eq!(s.ocr.loc.models_root(super::locations::Dir::Models).unwrap(), real, "what lit is given is the admitted folder");
    assert!(real.join("ocria-nano/det.onnx").is_file());
    assert!(!s.root.join("models").exists(), "no model file under the data folder; only the program is there");
}

#[tokio::test]
async fn ocr_is_refused_when_the_folder_is_missing() {
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[], b"aaaa").await;
    let gone = s.r._dir.path().join("disk/models");
    s.r.settings.write().unwrap().extra.insert("models".into(), serde_json::json!({"dir": gone}));
    let e = s.ocr.install("ocria", true).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("is not available")), "{e:?}");
    assert!(s.hub.seen().is_empty(), "nothing was downloaded");
    assert!(!s.root.join("lit").exists() && !gone.exists(), "nothing was made");
    assert!(!s.ocr.ocria_installed() && !s.ocr.loc.own_tessdata());
    assert!(s.ocr.loc.models_root(super::locations::Dir::Models).is_err());
}

#[tokio::test]
async fn the_ocr_files_in_the_old_folder_are_shown_as_the_moves_and_their_install_is_refused() {
    use crate::local_models::move_root::waiting::IN_OLD_FOLDER;
    let work = tempfile::tempdir().unwrap();
    let tar = tarball(work.path(), LIT, &[]);
    let s = setup(&tar, &[("eng.traineddata", b"ENG"), ("slv.traineddata", b"SLV")], b"aaaa").await;
    // Where KAgent kept them before the models folder: `<data>/ocr/models/ocria-nano` and `<data>/ocr/tessdata`, named by the pins.
    *s.r.lm.moves.cfg.ocr_pins.lock().unwrap() = Some((*s.ocr.loc.pins).clone());
    let det = s.root.join("models/ocria-nano/det.onnx");
    let eng = s.root.join("tessdata/eng.traineddata");
    for (p, b) in [(&det, &b"aaaa"[..]), (&eng, &b"ENG"[..])] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    }
    let v = s.ocr.view().await;
    assert_eq!(v["ocria"]["inOldFolder"].as_str(), det.to_str(), "{v}");
    assert_eq!(v["tesseract"]["tessdata"]["inOldFolder"].as_str(), eng.to_str(), "{v}");
    for what in ["ocria", "tessdata"] {
        let e = s.ocr.install(what, true).await.unwrap_err();
        assert!(matches!(&e, Refusal::Conflict(m) if m.contains(IN_OLD_FOLDER)), "{what}: {e:?}");
    }
    assert_eq!(s.hub.file_requests(), 0, "nothing was downloaded");
    assert!(!s.models.join("tessdata/eng.traineddata").exists());
}
