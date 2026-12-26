//! The owner's change of the models folder (models-folder.md section 8): the checks before the save, what a change does, and who may ask.
//! Temporary folders only.

use std::sync::Arc;

use serde_json::json;

use super::download::{DlState, DownloadRow};
use super::pull::Refusal;
use super::router::RState;
use super::tests::rig;

fn row(state: DlState) -> DownloadRow {
    DownloadRow { id: "a/b::m.gguf".into(), repo: "a/b".into(), file: "m.gguf".into(), dest: "/x/m.gguf".into(), size_bytes: 10, sha256: "x".into(), done_bytes: 0, state, error: None, url: None, capped: false, transfer: String::new(), blob: None }
}

#[tokio::test]
async fn a_change_while_a_download_runs_is_409() {
    let r = rig(None, 64000).await;
    let other = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&other).unwrap();
    r.lm.downloads.lock().unwrap().rows.push(row(DlState::Downloading));
    let e = r.lm.check_folder_change(other.to_str().unwrap()).unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("finish or stop the downloads")), "{e:?}");
    // The http error of it is a 409.
    assert_eq!(super::http::http_error(e).0, axum::http::StatusCode::CONFLICT);
    // A failed row waits for nothing: the change is allowed.
    r.lm.downloads.lock().unwrap().rows[0].state = DlState::Failed;
    r.lm.check_folder_change(other.to_str().unwrap()).unwrap();
}

#[tokio::test]
async fn a_folder_that_does_not_exist_is_refused_at_save() {
    let r = rig(None, 64000).await;
    let gone = r._dir.path().join("disk/models");
    let e = r.lm.check_folder_change(gone.to_str().unwrap()).unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(m) if m.contains("choose a folder that exists") && m.contains("is its disk mounted?")), "{e:?}");
    assert!(!gone.exists() && !r._dir.path().join("disk").exists(), "KAgent never makes a folder the owner typed");
    // A refused value is refused with its reason, a file is not a folder.
    assert!(matches!(r.lm.check_folder_change("/usr/share/models").unwrap_err(), Refusal::Invalid(m) if m.contains("system folder")));
    let file = r._dir.path().join("a-file");
    std::fs::write(&file, b"x").unwrap();
    assert!(r.lm.check_folder_change(file.to_str().unwrap()).is_err());
    // The default folder may be missing: it is made at the first write.
    r.lm.check_folder_change("").unwrap();
}

#[tokio::test]
async fn a_change_stops_the_router_and_pins_the_new_folder() {
    let r = rig(None, 64000).await;
    let (old, new) = (r._dir.path().join("old/models"), r._dir.path().join("new/models"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&new).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": old}));
    r.lm.models_root().unwrap();
    // The router "runs": its state says so; a change ends it, and no model of the old folder is used any more.
    r.lm.router.st.lock().unwrap().state = RState::Running;
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": new}));
    Arc::clone(&r.lm).after_folder_change().await;
    assert_eq!(r.lm.router.st.lock().unwrap().state, RState::Stopped);
    let pin = kagent_core::models_folder::Pin::load(&r.lm.pin_file()).unwrap();
    assert_eq!(pin.path, new, "the new folder is the pinned one");
    assert_eq!(r.lm.models_root().unwrap().path(), new);
}

#[tokio::test]
async fn the_folder_that_changed_is_used_only_after_the_owners_repin() {
    let r = rig(None, 64000).await;
    let dir = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&dir).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
    r.lm.models_root().unwrap();
    std::fs::rename(&dir, r._dir.path().join("disk/was")).unwrap();
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(r.lm.folder_view().await["state"], "changed");
    Arc::clone(&r.lm).repin_folder().await.unwrap();
    assert_eq!(r.lm.folder_view().await["state"], "ready");
}

#[test]
fn only_a_change_of_the_folder_is_a_change() {
    use super::folder_http::asked_dir;
    assert_eq!(asked_dir(&json!({"models": {"dir": "/a"}}), ""), Some("/a".into()));
    assert_eq!(asked_dir(&json!({"models": {"dir": "/a"}}), "/a"), None);
    assert_eq!(asked_dir(&json!({"models": {"idleMinutes": 5}}), ""), None);
    assert_eq!(asked_dir(&json!({"startup": {}}), ""), None);
}

/// The routes sit behind the owner's token: an agent token gets 403, and they are registered in the guarded group of `server.rs`.
#[tokio::test]
async fn a_setting_change_by_an_agent_token_is_refused() {
    use axum::routing::{get, post};
    let app = axum::Router::new().nest("/api", crate::server::guard_api(axum::Router::new().route("/local-models/folder", get(|| async { "x" }).post(|| async { "x" })).route("/local-models/folder/repin", post(|| async { "x" })), Arc::new("owner-token-0123456789".to_string())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let c = reqwest::Client::new();
    for (path, token, want) in [("/api/local-models/folder", "at_agenttoken", 403), ("/api/local-models/folder", "wrong", 401), ("/api/local-models/folder/repin", "at_agenttoken", 403), ("/api/local-models/folder", "owner-token-0123456789", 200)] {
        let got = c.post(format!("{base}{path}")).header("authorization", format!("Bearer {token}")).json(&json!({"path": "/x"})).send().await.unwrap().status().as_u16();
        assert_eq!(got, want, "{path} with {token}");
    }
    // The real routes are in the group that `guard_api` wraps.
    let server = include_str!("../server.rs");
    let (route, guard) = (server.find("\"/local-models/folder\"").unwrap(), server.find("guard_api(api_routes").unwrap());
    assert!(route < guard, "the folder routes are registered before the group is guarded");
}
