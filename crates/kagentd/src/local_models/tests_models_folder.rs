//! The models folder at the call sites (`models-folder.md` sections 2 and 3), against temporary folders: the router, the library, Add
//! from disk and the downloads ask the guard, and a folder that is not ready loads nothing, downloads nothing and makes nothing.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use super::download::{DlState, DownloadRow, WAITING};
use super::pull::Refusal;
use super::router::RState;
use super::tests::{rig, Rig};
use super::tests_router::{put_model, router_rig, state_of, STAYS};

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

/// The models folder set to `<tmp>/disk/models`, which does not exist (the disk is not mounted).
fn unmounted(r: &Rig) -> PathBuf {
    let dir = r._dir.path().join("disk/models");
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
    dir
}

#[tokio::test]
async fn the_router_does_not_start_when_the_folder_is_missing() {
    let (r, _fake, log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    let dir = unmounted(&r);
    let why = r.lm.ensure_router().await.unwrap_err();
    assert!(why.contains("is not available") && why.contains("is its disk mounted?"), "{why}");
    assert_eq!(state_of(&r), RState::Failed);
    assert!(super::tests_router::logged(&log).is_empty(), "no llama-server was started");
    assert!(!dir.exists() && !r.lm.presets_file().exists(), "nothing was made, no presets were written");
}

#[tokio::test]
async fn an_added_folder_outside_never_reaches_presets_ini() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let outside = r._dir.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("stranger.gguf"), TINY).unwrap();
    let why = r.lm.add_from_disk(&outside.to_string_lossy()).unwrap_err();
    assert!(why.contains("only files inside the models folder"), "{why}");
    // An older list that holds it (added before this check) offers nothing from it either.
    super::library::AddedFile { schema_version: 1, paths: vec![outside.to_string_lossy().into_owned()] }.save(&r.lm.dirs.data.join("models/library.json")).unwrap();
    assert!(r.lm.found().iter().all(|f| !f.path.starts_with(&outside)));
    let view = r.lm.library_view(false).await;
    assert_eq!(view["outside"], json!([outside]), "the page is told it is not used");
    r.lm.ensure_router().await.unwrap();
    let ini = std::fs::read_to_string(r.lm.presets_file()).unwrap();
    assert!(ini.contains("tiny.gguf") && !ini.contains("stranger"), "{ini}");
    // A folder inside the models folder may still be added.
    std::fs::create_dir_all(r.lm.models_dir().join("deeper/a/b")).unwrap();
    std::fs::write(r.lm.models_dir().join("deeper/a/b/inner.gguf"), TINY).unwrap();
    assert_eq!(r.lm.add_from_disk(&r.lm.models_dir().join("deeper/a").to_string_lossy()), Ok(1));
}

#[tokio::test]
async fn a_preset_with_a_path_outside_is_refused_at_router_start() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    // A folder of the models folder that is a link to elsewhere: its file is not offered, and the page is told why.
    let outside = r._dir.path().join("away");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("far.gguf"), TINY).unwrap();
    std::os::unix::fs::symlink(&outside, r.lm.models_dir().join("linked")).unwrap();
    super::library::AddedFile { schema_version: 1, paths: vec![r.lm.models_dir().join("linked").to_string_lossy().into_owned()] }.save(&r.lm.dirs.data.join("models/library.json")).unwrap();
    r.lm.ensure_router().await.unwrap();
    let ini = std::fs::read_to_string(r.lm.presets_file()).unwrap();
    assert!(!ini.contains("far.gguf") && !ini.contains("away"), "{ini}");
    let real = std::fs::canonicalize(r.lm.models_dir().join("x/tiny.gguf")).unwrap();
    assert!(ini.contains(&format!("model = {}", real.display())), "the real path is written: {ini}");
}

#[tokio::test]
async fn a_download_is_refused_when_the_folder_is_missing() {
    let r = rig(None, 64000).await;
    let dir = unmounted(&r);
    let Err(Refusal::Conflict(why)) = r.lm.start_download("a/b", "m.gguf").await else { panic!("refused") };
    assert!(why.contains("is not available") && why.contains("nothing is downloaded"), "{why}");
    assert!(r.lm.download_rows().is_empty());
    assert!(!dir.exists(), "the folder was not made");
}

#[tokio::test]
async fn a_queued_download_waits_and_resumes_when_the_folder_is_back() {
    let r = rig(None, 64000).await;
    let dir = unmounted(&r);
    let dest = dir.join("a/b/m.gguf");
    let row = DownloadRow { id: "dl-0000000001".into(), repo: "a/b".into(), file: "m.gguf".into(), dest: dest.to_string_lossy().into_owned(), size_bytes: 10, sha256: "0".repeat(64), done_bytes: 0, state: DlState::Queued, error: None, url: None, capped: false, transfer: String::new(), blob: None };
    r.lm.downloads.lock().unwrap().rows.push(row);
    r.lm.pump();
    let now = r.lm.download_rows();
    assert_eq!((now[0].state, now[0].error.as_deref()), (DlState::Queued, Some(WAITING)));
    assert!(!dir.exists());
    // The disk is back: the next pump starts it (the fake Hub is not there, so the transfer itself fails; it did leave the queue).
    std::fs::create_dir_all(&dir).unwrap();
    r.lm.pump();
    let row = r.lm.download_rows().into_iter().next().unwrap();
    assert_ne!(row.state, DlState::Queued, "{row:?}");
    assert_ne!(row.error.as_deref(), Some(WAITING));
}

#[tokio::test]
async fn a_transfer_never_writes_outside_the_folder() {
    let r = rig(None, 64000).await;
    let dir = unmounted(&r);
    std::fs::create_dir_all(&dir).unwrap();
    // A row whose destination is outside (a damaged downloads.json): the transfer refuses before a byte or a folder is written.
    let outside = r._dir.path().join("elsewhere/a/b/m.gguf");
    let row = DownloadRow { id: "dl-0000000002".into(), repo: "a/b".into(), file: "m.gguf".into(), dest: outside.to_string_lossy().into_owned(), size_bytes: 10, sha256: "0".repeat(64), done_bytes: 0, state: DlState::Queued, error: None, url: None, capped: false, transfer: String::new(), blob: None };
    r.lm.downloads.lock().unwrap().rows.push(row);
    r.lm.pump();
    for _ in 0..200 {
        if r.lm.download_rows()[0].state == DlState::Failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let row = r.lm.download_rows().into_iter().next().unwrap();
    assert_eq!(row.state, DlState::Failed);
    assert!(row.error.as_deref().is_some_and(|e| e.contains("only files inside the models folder")), "{row:?}");
    assert!(!r._dir.path().join("elsewhere").exists(), "no folder was made outside");
}
