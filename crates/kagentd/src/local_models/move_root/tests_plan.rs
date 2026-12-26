//! The Move's plan: the previous folder, the data folder's speech and OCR files, what is skipped, and who may start it.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};

use super::tests::{mrig, old_download, plan, put, run_move, sha, state_of};

fn froms(p: &Value) -> Vec<PathBuf> {
    p["files"].as_array().unwrap().iter().map(|f| PathBuf::from(f["from"].as_str().unwrap())).collect()
}

fn skipped_why(p: &Value, path: &std::path::Path) -> String {
    p["skipped"].as_array().unwrap().iter().find(|s| s["path"] == json!(path)).map(|s| s["why"].as_str().unwrap().to_string()).unwrap_or_default()
}

#[tokio::test]
async fn the_previous_folder_is_recorded_at_a_change_and_its_files_come_over() {
    let m = mrig().await;
    let old_root = m.root.clone();
    let own = put(&old_root.join("kagent/hf/au/Repo-GGUF/q4.gguf"), b"GGUF prev");
    let voice = put(&old_root.join("kagent/speech/piper/lessac/v.onnx"), b"voice");
    let cache = put(&old_root.join("kagent/hf-cache/hub/x"), b"cache");
    let theirs = put(&old_root.join("unsloth/R/m.gguf"), b"GGUF theirs");
    // The owner changes the folder: the old pin is kept as root.json.previous.
    let new_root = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&new_root).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new_root}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    let prev = kagent_core::models_folder::Pin::load(&m.r.lm.previous_pin_file()).unwrap();
    assert_eq!(prev.path, old_root);
    let p = plan(&m).await;
    assert_eq!(p["previous"], json!({"path": old_root, "state": "ready", "message": null}));
    assert_eq!(froms(&p), vec![own.clone(), voice.clone()], "{p}");
    assert_eq!(p["files"][1]["to"], json!(new_root.join("kagent/speech/piper/lessac/v.onnx")));
    assert!(skipped_why(&p, &old_root.join("kagent/hf-cache")).contains("download cache"), "{p}");
    run_move(&m).await;
    assert!(!own.exists() && !voice.exists() && new_root.join("kagent/hf/au/Repo-GGUF/q4.gguf").exists());
    assert!(cache.exists() && theirs.exists(), "the cache and another program's file stay");
}

#[tokio::test]
async fn a_previous_folder_that_is_not_there_is_reported_not_walked() {
    let m = mrig().await;
    let old_root = m.root.clone();
    put(&old_root.join("kagent/hf/au/R/q4.gguf"), b"GGUF");
    let new_root = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&new_root).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new_root}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    // The old disk is not mounted any more; then an empty folder sits at its mount point.
    std::fs::rename(&old_root, m.r._dir.path().join("disk/away")).unwrap();
    let p = plan(&m).await;
    assert_eq!((p["previous"]["state"].as_str(), p["files"].as_array().unwrap().len()), (Some("missing"), 0), "{p}");
    std::fs::create_dir_all(&old_root).unwrap();
    let p = plan(&m).await;
    assert_eq!(p["previous"]["state"], "changed", "an empty folder at the path is not the previous folder");
    assert!(p["previous"]["message"].as_str().unwrap().contains("not available"));
}

#[tokio::test]
async fn speech_and_ocr_files_come_from_the_data_folder_by_their_records() {
    let m = mrig().await;
    let data = m.r.lm.dirs.data.clone();
    let whisper = put(&data.join("speech/whisper/ggml-base.bin"), b"WHISPER");
    let voice = put(&data.join("speech/piper/lessac/v.onnx"), b"VOICE");
    let stray = put(&data.join("speech/whisper/not-recorded.bin"), b"X");
    put(&data.join("speech/installed.json"), json!({"schemaVersion": 1, "choices": [
        {"engine": "whisper", "choice": "base", "files": [{"name": "ggml-base.bin", "size": 7, "sha256": sha(b"WHISPER")}]},
        {"engine": "piper", "choice": "lessac", "files": [{"name": "v.onnx", "size": 5, "sha256": sha(b"VOICE")}, {"name": "../../escape", "size": 1, "sha256": "x"}]},
    ]}).to_string().as_bytes());
    let det = put(&data.join("ocr/models/ocria-nano/runtime/lib.so"), b"LIB");
    let eng = put(&data.join("ocr/tessdata/eng.traineddata"), b"ENG");
    let mut pins = crate::ocr::pins::Pins::real();
    pins.model_files = vec![crate::ocr::pins::Pin::new("runtime/lib.so", 3, &sha(b"LIB"))];
    pins.tessdata = vec![crate::ocr::pins::Pin::new("eng.traineddata", 3, &sha(b"ENG"))];
    *m.r.lm.moves.cfg.ocr_pins.lock().unwrap() = Some(pins);
    put(&data.join("training/cache/hf/hub/x"), b"cache");
    let p = plan(&m).await;
    assert_eq!(froms(&p), vec![whisper.clone(), voice.clone(), det.clone(), eng.clone()], "{p}");
    assert!(p["skipped"].as_array().unwrap().iter().any(|s| s["why"].as_str().unwrap().contains("not a plain name")), "{p}");
    assert!(skipped_why(&p, &data.join("training/cache/hf")).contains("download cache"));
    let run = run_move(&m).await;
    for (from, to) in [(&whisper, "speech/whisper/ggml-base.bin"), (&voice, "speech/piper/lessac/v.onnx"), (&det, "ocr/models/ocria-nano/runtime/lib.so"), (&eng, "ocr/tessdata/eng.traineddata")] {
        assert_eq!(state_of(&run, from), "recorded", "{run}");
        assert!(!from.exists() && m.root.join("kagent").join(to).is_file(), "{to}");
    }
    assert!(stray.exists(), "a file no record names stays");
}

#[tokio::test]
async fn a_link_a_changed_file_and_an_unfinished_one_are_skipped() {
    let m = mrig().await;
    let target = put(&m.r._dir.path().join("outside/secret.gguf"), b"GGUF outside");
    // A record that names a link out of the folder (the file was replaced by a link after its check).
    let link = m.root.join("au/R/link.gguf");
    old_download(&m, "au/R/link.gguf", b"GGUF outside");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // A file that changed since its record.
    let changed = old_download(&m, "au/R/changed.gguf", b"GGUF one");
    std::fs::write(&changed, b"GGUF two, longer").unwrap();
    // A link and an unfinished download in the previous folder's kagent/.
    let prev_root = m.root.clone();
    let partial = put(&prev_root.join("kagent/hf/au/R/big.gguf.part"), b"half");
    std::os::unix::fs::symlink(&target, prev_root.join("kagent/hf/au/R/out.gguf")).unwrap();
    let new_root = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&new_root).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new_root}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    let p = plan(&m).await;
    assert_eq!(froms(&p), Vec::<PathBuf>::new(), "{p}");
    assert!(skipped_why(&p, &changed).contains("changed since KAgent recorded it"), "{p}");
    assert!(skipped_why(&p, &link).contains("changed since KAgent recorded it") || skipped_why(&p, &link).contains("link"), "{p}");
    assert!(skipped_why(&p, &partial).contains("unfinished"), "{p}");
    assert!(skipped_why(&p, &prev_root.join("kagent/hf/au/R/out.gguf")).contains("a link"), "{p}");
    assert_eq!(std::fs::read(&target).unwrap(), b"GGUF outside");
}

/// The routes sit behind the owner's token: an agent token gets 403; they are registered in the guarded group; and only `http.rs`
/// makes the click a start needs (no tool, agent route or workflow can).
#[tokio::test]
async fn only_the_owners_click_starts_a_move() {
    use axum::routing::{get, post};
    let ok = || async { "x" };
    let routes = axum::Router::new().route("/local-models/folder/move", get(ok).post(ok)).route("/local-models/folder/move/status", get(ok)).route("/local-models/folder/move/cancel", post(ok));
    let app = axum::Router::new().nest("/api", crate::server::guard_api(routes, Arc::new("owner-token-0123456789".to_string())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let c = reqwest::Client::new();
    for (path, token, want) in [("/api/local-models/folder/move", "at_agenttoken", 403), ("/api/local-models/folder/move/cancel", "at_agenttoken", 403), ("/api/local-models/folder/move", "wrong", 401), ("/api/local-models/folder/move", "owner-token-0123456789", 200)] {
        let got = c.post(format!("{base}{path}")).header("authorization", format!("Bearer {token}")).json(&json!({"planId": "x"})).send().await.unwrap().status().as_u16();
        assert_eq!(got, want, "{path} with {token}");
    }
    let server = include_str!("../../server.rs");
    let (route, guard) = (server.find("\"/local-models/folder/move\"").unwrap(), server.find("guard_api(api_routes").unwrap());
    assert!(route < guard, "the Move's routes are registered before the group is guarded");
    // `MoveClick(())` is made only in move_root/http.rs, and a start needs one.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for f in crate::local_models::tests_reach::src::production_files(&root.join("src/main.rs")) {
        let code = crate::local_models::tests_reach::src::strip_test(&crate::local_models::tests_reach::src::mask(&std::fs::read_to_string(&f).unwrap()));
        if code.contains("MoveClick(())") {
            assert!(f.ends_with("local_models/move_root/http.rs"), "{} makes the owner's click", f.display());
        }
    }
}

#[tokio::test]
async fn the_previous_folders_mark_stays_with_it() {
    let m = mrig().await;
    let own = put(&m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf"), b"GGUF prev");
    let mark = put(&m.root.join("kagent").join(kagent_core::models_folder::marker::MARKER), b"0123456789abcdef0123456789abcdef\n");
    let new_root = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&new_root).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new_root}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    let p = plan(&m).await;
    assert_eq!(froms(&p), vec![own], "{p}");
    assert!(skipped_why(&p, &mark).is_empty(), "the mark is not even listed as skipped: {p}");
}
