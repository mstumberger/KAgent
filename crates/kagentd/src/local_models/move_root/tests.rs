//! The Move against temporary folders (models-folder.md section 8.1). "Another file system" is the `exdev` seam: every source counts as
//! on another disk and `link(2)` fails as it does there; a real second file system is not used.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::http::test_click;
use super::super::pull::Refusal;
use super::super::tests::{rig, Rig};
use super::super::tests_router::wait_for;

pub(super) struct M {
    pub r: Rig,
    pub root: PathBuf,
}

/// A rig whose models folder is `<tmp>/disk/models`, pinned.
pub(super) async fn mrig() -> M {
    let r = rig(None, 64000).await;
    let root = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&root).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": root}));
    r.lm.models_root().unwrap();
    M { r, root }
}

pub(super) fn put(p: &Path, bytes: &[u8]) -> PathBuf {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
    p.to_path_buf()
}

pub(super) fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// An old-layout download of KAgent's: the file and its `shards.json` row with its real hash.
pub(super) fn old_download(m: &M, rel: &str, bytes: &[u8]) -> PathBuf {
    let p = put(&m.root.join(rel), bytes);
    m.r.lm.record_checked(&p, &sha(bytes));
    p
}

pub(super) async fn plan(m: &M) -> Value {
    Arc::clone(&m.r.lm).move_view(None).await
}

/// Start the Move of the plan shown now and wait for its end: the run as the page reads it.
pub(super) async fn run_move(m: &M) -> Value {
    let id = plan(m).await["planId"].as_str().unwrap().to_string();
    Arc::clone(&m.r.lm).move_start(test_click(), &id).await.unwrap();
    wait_for("the Move to end", || m.r.lm.moves.active.lock().unwrap().is_none()).await;
    m.r.lm.move_status()["run"].clone()
}

pub(super) fn state_of(run: &Value, from: &Path) -> String {
    run["files"].as_array().unwrap().iter().find(|f| f["from"] == json!(from)).map(|f| f["state"].as_str().unwrap().to_string()).unwrap_or_default()
}

pub(super) fn shards_paths(m: &M) -> Vec<PathBuf> {
    m.r.lm.known_files().into_iter().map(|k| k.path).collect()
}

#[tokio::test]
async fn same_file_system_is_a_rename() {
    let m = mrig().await;
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF one");
    let ino = std::fs::metadata(&old).unwrap().ino();
    let p = plan(&m).await;
    let to = m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    assert_eq!(p["files"], json!([{"from": old, "to": to, "sizeBytes": 8, "how": "rename", "kind": "hf", "base": "folder"}]), "{p}");
    assert_eq!((p["copyBytes"].as_u64(), p["neededMb"].as_u64(), p["busy"].clone()), (Some(0), Some(0), Value::Null), "a rename needs no room");
    let run = run_move(&m).await;
    assert_eq!((run["state"].as_str(), state_of(&run, &old).as_str()), (Some("done"), "recorded"), "{run}");
    assert!(!old.exists());
    assert_eq!(std::fs::metadata(&to).unwrap().ino(), ino, "the same file under its new name: no byte copied");
    assert_eq!(shards_paths(&m), vec![to.clone()], "the record follows");
    assert!(m.r.lm.found().iter().any(|f| f.path == to && f.source == super::super::library::Source::Downloaded));
    assert!(m.r.lm.library_view(false).await["notInLayout"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn across_file_systems_copy_verify_then_delete() {
    let m = mrig().await;
    m.r.lm.moves.cfg.exdev.store(true, Ordering::SeqCst);
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF across");
    let mtime = std::fs::metadata(&old).unwrap().modified().unwrap();
    let p = plan(&m).await;
    assert_eq!((p["files"][0]["how"].as_str(), p["copyBytes"].as_u64()), (Some("copy"), Some(11)));
    let run = run_move(&m).await;
    let to = m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    assert_eq!(state_of(&run, &old), "recorded", "{run}");
    assert_eq!(std::fs::read(&to).unwrap(), b"GGUF across");
    assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), mtime, "the time is kept");
    assert!(!old.exists() && !super::journal::temp_of(&to).exists());
    // The record names the copy, with the copy's size and time: it is still KAgent's checked file.
    assert!(m.r.lm.is_checked(&to, &sha(b"GGUF across"), 11));
}

#[tokio::test]
async fn a_wrong_hash_keeps_the_old_file() {
    let m = mrig().await;
    m.r.lm.moves.cfg.exdev.store(true, Ordering::SeqCst);
    // The record's hash is not the content's (the file was damaged after its check, size and time kept).
    let old = put(&m.root.join("au/Repo-GGUF/bad.gguf"), b"GGUF damaged");
    m.r.lm.record_checked(&old, &sha(b"GGUF original"));
    let run = run_move(&m).await;
    assert_eq!(state_of(&run, &old), "failed", "{run}");
    let to = m.root.join("kagent/hf/au/Repo-GGUF/bad.gguf");
    assert_eq!(std::fs::read(&old).unwrap(), b"GGUF damaged", "the source stays");
    assert!(!to.exists() && !super::journal::temp_of(&to).exists(), "nothing of the copy is left");
    // A speech file renamed on one file system: its record holds a hash and no time, so the hash is read before the rename.
    let m = mrig().await;
    let data = m.r.lm.dirs.data.join("speech");
    let model = put(&data.join("whisper/ggml-base.bin"), b"WHISPER changed");
    put(&data.join("installed.json"), json!({"schemaVersion": 1, "choices": [{"engine": "whisper", "choice": "base", "files": [{"name": "ggml-base.bin", "size": 15, "sha256": sha(b"WHISPER origin!")}]}]}).to_string().as_bytes());
    let run = run_move(&m).await;
    assert_eq!(state_of(&run, &model), "skipped", "{run}");
    assert!(model.exists() && !m.root.join("kagent/speech/whisper/ggml-base.bin").exists());
}

#[tokio::test]
async fn preset_ids_keep_their_ids() {
    let m = mrig().await;
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF ids");
    let to = m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    let models = m.r.lm.dirs.data.join("models");
    // An id with a hash (another file has the plain name), a measurement and an Ollama registration name the old path; the router
    // gave the new path an id meanwhile.
    put(&models.join("preset-ids.json"), json!({"q4-abc123": old, "q4": "/elsewhere/q4.gguf", "q4-zzz999": to}).to_string().as_bytes());
    put(&models.join("measured.json"), json!({"schemaVersion": 1, "files": {old.to_string_lossy(): {"tokensPerSecond": 9.5, "memoryMb": 100, "at": "2026-12-01"}}}).to_string().as_bytes());
    put(&models.join("registered.json"), json!({"schemaVersion": 1, "ollama": {old.to_string_lossy(): "kagent/q4"}}).to_string().as_bytes());
    run_move(&m).await;
    let ids: Value = serde_json::from_slice(&std::fs::read(models.join("preset-ids.json")).unwrap()).unwrap();
    assert_eq!(ids, json!({"q4-abc123": to, "q4": "/elsewhere/q4.gguf"}), "the id stays with the file; the id given meanwhile goes");
    assert!(m.r.lm.measured_of(&to.to_string_lossy()).is_some() && m.r.lm.measured_of(&old.to_string_lossy()).is_none());
    assert_eq!(m.r.lm.ollama_name_of(&to.to_string_lossy()).as_deref(), Some("kagent/q4"));
}

#[tokio::test]
async fn no_room_moves_nothing() {
    let mut m = mrig().await;
    Arc::get_mut(&mut m.r.lm).unwrap().disk = super::super::Disk::Fixed(Some(0));
    m.r.lm.moves.cfg.exdev.store(true, Ordering::SeqCst);
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF room");
    let p = plan(&m).await;
    assert_eq!((p["enoughRoom"].as_bool(), p["freeMb"].as_u64()), (Some(false), Some(0)));
    assert!(p["busy"].as_str().unwrap().contains("not enough room"), "{p}");
    let e = Arc::clone(&m.r.lm).move_start(test_click(), p["planId"].as_str().unwrap()).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(t) if t.contains("not enough room")), "{e:?}");
    assert!(old.exists() && !m.root.join("kagent").exists(), "nothing moved, nothing made");
    assert_eq!(m.r.lm.move_status()["run"], Value::Null, "no run was started");
}

#[tokio::test]
async fn foreign_files_are_never_moved() {
    let m = mrig().await;
    // Another program's files: at an old-layout place with no record, a hash record of the duplicate search, a trained-like folder
    // with no trained.json.
    let plain = put(&m.root.join("unsloth/Repo-GGUF/m.gguf"), b"GGUF theirs");
    let hashed = put(&m.root.join("bench/x/y.gguf"), b"GGUF hashed");
    m.r.lm.record_checked_as(&hashed, &sha(b"GGUF hashed"), super::super::shards::Origin::Foreign);
    let trained = put(&m.root.join("trained/other/model.gguf"), b"GGUF trained by another tool");
    let mine = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF mine");
    let p = plan(&m).await;
    let froms: Vec<&str> = p["files"].as_array().unwrap().iter().map(|f| f["from"].as_str().unwrap()).collect();
    assert_eq!(froms, vec![mine.to_str().unwrap()], "only the file KAgent's record names: {p}");
    run_move(&m).await;
    for f in [&plain, &hashed, &trained] {
        assert!(f.exists(), "{} is left where it is", f.display());
    }
    assert!(!m.root.join("kagent/hf/unsloth").exists() && !m.root.join("kagent/hf/bench").exists());
}

#[tokio::test]
async fn a_destination_that_is_there_is_never_replaced() {
    let m = mrig().await;
    // The same content already at the destination (a second copy): the source is the duplicate and goes.
    let same = old_download(&m, "au/Repo-GGUF/same.gguf", b"GGUF same");
    let to_same = put(&m.root.join("kagent/hf/au/Repo-GGUF/same.gguf"), b"GGUF same");
    // Another content at the destination: both stay.
    let other = old_download(&m, "au/Repo-GGUF/other.gguf", b"GGUF mine!");
    let to_other = put(&m.root.join("kagent/hf/au/Repo-GGUF/other.gguf"), b"GGUF other");
    let run = run_move(&m).await;
    assert_eq!((state_of(&run, &same).as_str(), state_of(&run, &other).as_str()), ("recorded", "skipped"), "{run}");
    assert!(!same.exists() && std::fs::read(&to_same).unwrap() == b"GGUF same");
    assert_eq!(std::fs::read(&other).unwrap(), b"GGUF mine!", "the source stays");
    assert_eq!(std::fs::read(&to_other).unwrap(), b"GGUF other", "the file there is not replaced");
    let why = run["files"].as_array().unwrap().iter().find(|f| f["from"] == json!(other)).unwrap()["why"].as_str().unwrap().to_string();
    assert!(why.contains("another file is at") && why.contains("both are kept"), "{why}");
}

#[tokio::test]
async fn refused_while_busy_or_not_ready() {
    use super::super::download::{DlState, DownloadRow};
    let m = mrig().await;
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF busy");
    let id = plan(&m).await["planId"].as_str().unwrap().to_string();
    let refused = |r: Result<String, Refusal>, what: &str| assert!(matches!(&r, Err(Refusal::Conflict(t)) if t.contains(what)), "{what}: {r:?}");
    // A download that is going.
    let row = DownloadRow { id: "a/b::m.gguf".into(), repo: "a/b".into(), file: "m.gguf".into(), dest: "/x/m.gguf".into(), size_bytes: 10, sha256: "x".into(), done_bytes: 0, state: DlState::Downloading, error: None, url: None, capped: false, transfer: String::new(), blob: None };
    m.r.lm.downloads.lock().unwrap().rows.push(row);
    refused(Arc::clone(&m.r.lm).move_start(test_click(), &id).await, "finish or stop the downloads");
    m.r.lm.downloads.lock().unwrap().rows.clear();
    // Another Move of this daemon.
    *m.r.lm.moves.active.lock().unwrap() = Some(Arc::new(super::run::Active { id: "move-x".into(), cancel: Default::default(), current: Default::default() }));
    refused(Arc::clone(&m.r.lm).move_start(test_click(), &id).await, "Move of the models is going");
    // ...and a change of the folder is refused while it runs.
    assert!(matches!(m.r.lm.check_folder_change(m.root.to_str().unwrap()), Err(Refusal::Conflict(_))));
    *m.r.lm.moves.active.lock().unwrap() = None;
    // A migration or a Move of another daemon on this data folder holds the lock.
    let lock = super::super::migrate::journal::root(&m.r.lm.dirs.data).join(super::super::migrate::journal::LOCK);
    let parent = std::os::unix::process::parent_id();
    put(&lock, json!({"pid": parent, "start": super::super::migrate::journal::start_time(parent), "run": "other"}).to_string().as_bytes());
    refused(Arc::clone(&m.r.lm).move_start(test_click(), &id).await, "another KAgent");
    std::fs::remove_file(&lock).unwrap();
    // A plan that changed since it was shown.
    refused(Arc::clone(&m.r.lm).move_start(test_click(), "not-the-plan").await, "look again");
    // The folder is not ready (its disk is not mounted).
    std::fs::rename(&m.root, m.r._dir.path().join("disk/away")).unwrap();
    refused(Arc::clone(&m.r.lm).move_start(test_click(), &id).await, "is its disk mounted?");
    assert_eq!(plan(&m).await["files"], json!([]));
    std::fs::rename(m.r._dir.path().join("disk/away"), &m.root).unwrap();
    assert!(old.exists(), "nothing moved by any refused start");
    assert_eq!(run_move(&m).await["state"], "done", "with nothing busy it runs");
}

#[tokio::test]
async fn cancel_stops_between_files_and_leaves_everything_consistent() {
    let m = mrig().await;
    let a = old_download(&m, "au/Repo-GGUF/a.gguf", b"GGUF a");
    let b = old_download(&m, "au/Repo-GGUF/b.gguf", b"GGUF b");
    let id = plan(&m).await["planId"].as_str().unwrap().to_string();
    Arc::clone(&m.r.lm).move_start(test_click(), &id).await.unwrap();
    // Before the work reaches its first file (it runs on another thread once this task yields).
    m.r.lm.move_cancel().unwrap();
    wait_for("the Move to end", || m.r.lm.moves.active.lock().unwrap().is_none()).await;
    let run = m.r.lm.move_status()["run"].clone();
    assert_eq!(run["state"], "cancelled", "{run}");
    for f in [&a, &b] {
        assert!(f.exists() && state_of(&run, f) == "planned", "{run}");
    }
    assert!(matches!(m.r.lm.move_cancel(), Err(Refusal::Conflict(_))), "nothing runs now");
    // A new Move lists them again and moves them.
    assert_eq!(run_move(&m).await["state"], "done");
    assert!(!a.exists() && !b.exists());
    assert_eq!(state_of(&m.r.lm.move_status()["run"], &a), "recorded");
}

#[tokio::test]
async fn an_old_layout_file_not_moved_is_not_loaded() {
    let m = mrig().await;
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF old");
    assert!(m.r.lm.found().iter().all(|f| f.path != old), "never offered to the router");
    assert_eq!(m.r.lm.library_view(false).await["notInLayout"], json!([old]));
    // The catalog and the Hub look only at kagent/hf: an old-layout file is not "installed".
    let place = m.r.lm.hub_place(&m.root, "au/Repo-GGUF", "q4.gguf").unwrap();
    assert_eq!(place, m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf"));
    assert!(!place.exists());
    // Skipped by a Move (another file is at its place): still KAgent's, still not in the layout, still not loaded.
    put(&place, b"GGUF something else");
    let run = run_move(&m).await;
    assert_eq!(state_of(&run, &old), "skipped", "{run}");
    assert!(old.exists() && m.r.lm.found().iter().all(|f| f.path != old));
    assert_eq!(m.r.lm.library_view(false).await["notInLayout"], json!([old]));
}
