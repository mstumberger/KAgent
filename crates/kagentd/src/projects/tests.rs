use super::*;
use kagent_core::session::SessionStore;
use serde_json::json;
use tokio::sync::broadcast;

use crate::tickets::{By, Create, Filter, Tickets};

fn folder(work: &tempfile::TempDir, name: &str) -> String {
    let p = work.path().join(name);
    std::fs::create_dir_all(&p).unwrap();
    std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()
}

/// A registry in a folder of its own, and a folder to make projects in; both are removed with their guards.
fn registry() -> (Registry, tempfile::TempDir, tempfile::TempDir) {
    let config = tempfile::tempdir().unwrap();
    (Registry::open(config.path()), tempfile::tempdir().unwrap(), config)
}

#[test]
fn the_file_round_trips_is_0600_and_refuses_unknown_fields() {
    use std::os::unix::fs::PermissionsExt;
    let config = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = Registry::open(config.path());
    let a = folder(&work, "alpha");
    let entry = r.add(&a, None).unwrap();
    assert_eq!((entry.name.as_str(), entry.path.as_str(), entry.hidden), ("alpha", a.as_str(), false));
    assert_eq!((entry.coder_profile.as_str(), entry.note.as_str()), ("", ""));
    let file = config.path().join(FILE);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["projects"][0]["addedAt"], json!(entry.added_at), "camelCase keys");
    assert_eq!(Registry::open(config.path()).list().unwrap(), vec![entry]);
    // An unknown key makes the file unreadable, and an unreadable file is never overwritten.
    let bad = r#"{"projects":[{"path":"/x","name":"x","addedAt":"t","hidden":false,"coderProfile":"","note":"","extra":1}]}"#;
    std::fs::write(&file, bad).unwrap();
    assert!(matches!(r.list(), Err(Refused::Failed(_))));
    assert!(matches!(r.add(&a, None), Err(Refused::Failed(_))));
    assert!(matches!(r.remove("x"), Err(Refused::Failed(_))));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
    assert!(serde_json::from_str::<ProjectsFile>(r#"{"projects":[],"more":1}"#).is_err());
}

#[test]
fn a_duplicate_name_or_path_is_refused_and_a_bad_name_too() {
    let (r, work, _config) = registry();
    let (a, b) = (folder(&work, "alpha"), folder(&work, "beta"));
    r.add(&a, Some("KAgent")).unwrap();
    assert!(matches!(r.add(&b, Some("kagent")), Err(Refused::Taken(_))), "names are unique ignoring case");
    assert!(matches!(r.add(&a, Some("Other")), Err(Refused::Taken(_))), "so are paths");
    for bad in ["x".repeat(61), "a\nb".to_string()] {
        assert!(matches!(r.add(&b, Some(&bad)), Err(Refused::Invalid(_))), "{bad:?}");
    }
    assert_eq!(r.list().unwrap().len(), 1);
    assert_eq!(r.add(&b, Some("  Beta  ")).unwrap().name, "Beta");
    assert!(matches!(r.remove("nobody"), Err(Refused::Unknown(_))));
}

#[test]
fn removing_takes_the_entry_only() {
    let (r, work, _config) = registry();
    let a = folder(&work, "alpha");
    r.add(&a, None).unwrap();
    assert_eq!(r.remove("ALPHA").unwrap().path, a);
    assert!(r.list().unwrap().is_empty());
    assert!(std::path::Path::new(&a).is_dir(), "the folder stays");
    r.add(&a, None).unwrap();
}

#[tokio::test]
async fn a_removed_project_keeps_its_sessions_and_tickets() {
    let (r, work, _config) = registry();
    let a = folder(&work, "alpha");
    let store_dir = tempfile::tempdir().unwrap();
    let sessions = SessionStore::new(store_dir.path()).unwrap();
    let mut meta = sessions.create("in alpha").await.unwrap();
    meta.project = Some(a.clone());
    sessions.save_meta(&meta).await.unwrap();
    let (tx, _rx) = broadcast::channel(16);
    let tickets_dir = tempfile::tempdir().unwrap();
    let tickets = Tickets::new(tickets_dir.path(), tx);
    let t = tickets.create(Create { project: Some(a.clone()), title: "A ticket".into(), ..Default::default() }, By::Owner).unwrap();
    r.add(&a, None).unwrap();
    r.remove("alpha").unwrap();
    let found = crate::project_api::in_project(sessions.list().await.unwrap(), &a);
    assert_eq!(found.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [meta.id.as_str()], "the session still resolves by its folder");
    let listing = tickets.list(&Filter { project: Some(a.clone()), ..Default::default() });
    assert_eq!(listing.tickets.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), [t.key.as_str()], "so does the ticket");
    assert_eq!(existing_folders(&sessions, &tickets).await, vec![a], "and the folder is still one of 'Other folders'");
}

#[tokio::test]
async fn the_first_start_adopts_every_folder_with_a_session_or_tickets_and_a_second_changes_nothing() {
    let work = tempfile::tempdir().unwrap();
    let (with_session, with_tickets, both) = (folder(&work, "s"), folder(&work, "t"), folder(&work, "b"));
    let same_name = {
        let p = work.path().join("other").join("s");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()
    };
    let gone = work.path().join("deleted").to_string_lossy().to_string();
    let store_dir = tempfile::tempdir().unwrap();
    let sessions = SessionStore::new(store_dir.path()).unwrap();
    for project in [Some(&with_session), Some(&both), Some(&same_name), Some(&gone), None] {
        let mut meta = sessions.create("x").await.unwrap();
        meta.project = project.cloned();
        sessions.save_meta(&meta).await.unwrap();
    }
    let (tx, _rx) = broadcast::channel(16);
    let tickets_dir = tempfile::tempdir().unwrap();
    let tickets = Tickets::new(tickets_dir.path(), tx);
    for p in [&with_tickets, &both] {
        tickets.create(Create { project: Some(p.clone()), title: "t".into(), ..Default::default() }, By::Owner).unwrap();
    }
    tickets.create(Create { project: None, title: "inbox".into(), ..Default::default() }, By::Owner).unwrap();
    let config = tempfile::tempdir().unwrap();
    let r = Registry::open(config.path());
    assert!(!r.exists());
    let folders = existing_folders(&sessions, &tickets).await;
    let added = r.adopt(&folders).unwrap();
    let mut paths: Vec<String> = added.iter().map(|e| e.path.clone()).collect();
    paths.sort();
    let mut want = vec![with_session.clone(), with_tickets, both, same_name];
    want.sort();
    assert_eq!(paths, want, "every folder that exists, once; the deleted one and the folderless session are not added");
    let mut unique: Vec<String> = r.list().unwrap().into_iter().map(|e| e.name.to_lowercase()).collect();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4, "names are unique: the second `s` got a suffix");
    // A second start changes nothing, even after the owner removed one.
    let before = std::fs::read(config.path().join(FILE)).unwrap();
    assert!(r.adopt(&folders).unwrap().is_empty());
    assert_eq!(std::fs::read(config.path().join(FILE)).unwrap(), before);
    r.remove("b").unwrap();
    assert!(r.adopt(&folders).unwrap().is_empty());
    assert_eq!(r.list().unwrap().len(), 3, "a removed project stays removed although its sessions remain");
}

#[test]
fn with_nothing_to_adopt_the_file_is_still_written() {
    let config = tempfile::tempdir().unwrap();
    let r = Registry::open(config.path());
    assert!(r.adopt(&[]).unwrap().is_empty());
    assert!(r.exists(), "the marker of the first start");
    assert_eq!(std::fs::read_to_string(config.path().join(FILE)).unwrap().replace([' ', '\n'], ""), r#"{"projects":[]}"#);
}

#[test]
fn the_list_answers_added_and_available() {
    let (r, work, _config) = registry();
    let (a, b) = (folder(&work, "alpha"), folder(&work, "beta"));
    r.add(&a, None).unwrap();
    let base = json!({"roots": [], "projects": [{"path": a, "name": "alpha", "agentsMd": false}, {"path": b, "name": "beta", "agentsMd": true}]});
    let out = crate::project_api::with_registry(base, &r);
    assert_eq!(out["added"][0]["name"], "alpha");
    assert_eq!(out["available"].as_array().unwrap().len(), 1);
    assert_eq!(out["available"][0]["path"], json!(b));
    assert_eq!(out["projects"].as_array().unwrap().len(), 2, "projects is unchanged");
    assert!(out.get("registryError").is_none());
}

#[tokio::test]
async fn the_add_route_checks_the_folder_and_the_body() {
    let (r, work, _config) = registry();
    let a = folder(&work, "alpha");
    let e = super::http::add(&r, &json!({"path": a, "name": "Mine"})).await.unwrap();
    assert_eq!(e.name, "Mine");
    for body in [json!({"path": "/nonexistent/folder"}), json!({"path": "relative/dir"}), json!({"name": "x"}), json!({"path": a, "extra": 1}), json!({"path": 3})] {
        let err = super::http::add(&r, &body).await.unwrap_err();
        assert_eq!(err.0, axum::http::StatusCode::BAD_REQUEST, "{body}");
    }
    let dup = super::http::add(&r, &json!({"path": a})).await.unwrap_err();
    assert_eq!(dup.0, axum::http::StatusCode::CONFLICT);
    assert_eq!(r.list().unwrap().len(), 1);
}

#[test]
fn the_settings_tool_has_no_key_for_the_registry() {
    let view = crate::settings_tool::keys::full_view(&crate::settings::Settings::defaults());
    for key in crate::settings_tool::keys::leaves(&view) {
        assert!(!key.to_lowercase().contains("projects.json") && !key.starts_with("projects"), "{key}");
    }
}

#[tokio::test]
async fn the_patch_route_hides_and_shows_an_entry_and_changes_nothing_else() {
    let (r, work, _config) = registry();
    let (a, b) = (folder(&work, "alpha"), folder(&work, "beta"));
    r.add(&a, Some("Alpha")).unwrap();
    r.add(&b, None).unwrap();
    let before = r.list().unwrap();
    let hidden = super::http::patch(&r, "alpha", &json!({"hidden": true})).unwrap();
    assert!(hidden.hidden);
    let now = r.list().unwrap();
    assert!(now[0].hidden && !now[1].hidden, "only the named entry changes");
    assert_eq!((&now[0].path, &now[0].name, &now[0].added_at), (&before[0].path, &before[0].name, &before[0].added_at));
    assert_eq!(now[1], before[1]);
    assert!(!super::http::patch(&r, "ALPHA", &json!({"hidden": false})).unwrap().hidden, "names match ignoring case, and it can be shown again");
    for body in [json!({}), json!({"hidden": "yes"}), json!({"hidden": true, "extra": 1}), json!({"name": 3}), json!({"note": null}), json!(null)] {
        assert_eq!(super::http::patch(&r, "Alpha", &body).unwrap_err().0, axum::http::StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(super::http::patch(&r, "nobody", &json!({"hidden": true})).unwrap_err().0, axum::http::StatusCode::NOT_FOUND);
    assert!(std::path::Path::new(&a).is_dir(), "the folder stays");
}

#[test]
fn the_patch_route_sets_name_profile_and_note_and_refuses_a_taken_name() {
    let (r, work, _config) = registry();
    let (a, b) = (folder(&work, "alpha"), folder(&work, "beta"));
    r.add(&a, Some("Alpha")).unwrap();
    r.add(&b, Some("Beta")).unwrap();
    let e = super::http::patch(&r, "alpha", &json!({"name": "  Renamed ", "coderProfile": "claude-edit", "note": "line one\nline two", "hidden": true})).unwrap();
    assert_eq!((e.name.as_str(), e.coder_profile.as_str(), e.note.as_str(), e.hidden), ("Renamed", "claude-edit", "line one\nline two", true));
    assert_eq!((e.path.as_str(), e.added_at.as_str()), (a.as_str(), r.list().unwrap()[0].added_at.as_str()), "path and addedAt never change");
    assert_eq!(r.list().unwrap()[1].name, "Beta", "the other entry is untouched");
    // Found by the new name now, not the old.
    assert_eq!(super::http::patch(&r, "Alpha", &json!({"note": "x"})).unwrap_err().0, axum::http::StatusCode::NOT_FOUND);
    // A name another entry has, in any case, is a 409 and nothing at all is written (the note too).
    let before = std::fs::read(r.path.clone()).unwrap();
    let err = super::http::patch(&r, "renamed", &json!({"name": "BETA", "note": "must not stick"})).unwrap_err();
    assert_eq!(err.0, axum::http::StatusCode::CONFLICT);
    assert_eq!(std::fs::read(r.path.clone()).unwrap(), before);
    // The entry's own name in other letters is a rename of its case.
    assert_eq!(super::http::patch(&r, "renamed", &json!({"name": "RENAMED"})).unwrap().name, "RENAMED");
    // Empty profile and note clear them.
    let e = super::http::patch(&r, "renamed", &json!({"coderProfile": "", "note": ""})).unwrap();
    assert_eq!((e.coder_profile.as_str(), e.note.as_str()), ("", ""));
    // Bad values are 400 and write nothing.
    let before = std::fs::read(r.path.clone()).unwrap();
    for body in [json!({"name": ""}), json!({"name": "x".repeat(61)}), json!({"name": "a\u{7}b"}), json!({"coderProfile": "x".repeat(81)}), json!({"coderProfile": "a\nb"}), json!({"note": "n".repeat(2001)}), json!({"note": "a\u{7}"}), json!({"note": "ok", "name": ""})] {
        assert_eq!(super::http::patch(&r, "renamed", &body).unwrap_err().0, axum::http::StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(std::fs::read(r.path.clone()).unwrap(), before);
}
