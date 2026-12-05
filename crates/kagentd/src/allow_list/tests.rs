//! The store and the owner's routes (allow-list.md sections 5 and 6): add, edit, remove, count, the card's Always; an
//! entry written into the file by hand is checked on load; an agent token gets 403. Temporary folders only.

use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use kagent_core::allowlist::Pattern;
use kagent_core::permission::PermissionMode;

fn lit(v: &str) -> Pattern {
    Pattern::Literal { value: v.into() }
}

fn hostname(arg: &str) -> EntryInput {
    EntryInput { program: "hostname".into(), args: vec![lit(arg)], rest: None, note: "mine".into() }
}

fn store() -> (tempfile::TempDir, Arc<AllowStore>, Arc<PermissionEngine>) {
    let dir = tempfile::tempdir().unwrap();
    let s = AllowStore::open(dir.path());
    let engine = Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![]));
    s.attach(engine.clone());
    (dir, s, engine)
}

#[test]
fn the_owner_adds_edits_and_removes_and_the_engine_follows() {
    let (dir, s, engine) = store();
    let e = s.add(&hostname("-s")).unwrap();
    assert!(e.id.starts_with("al_") && e.source == Source::Owner && !e.added_at.is_empty());
    assert_eq!(engine.allow_list().entries().len(), 1, "active at once");
    assert!(s.add(&hostname("-s")).unwrap_err().contains("already in the list"));
    let why = s.add(&EntryInput { program: "bash".into(), args: vec![lit("-c")], rest: None, note: String::new() }).unwrap_err();
    assert!(why.contains("class B"), "{why}");
    let edited = s.edit(&e.id, &hostname("-f")).unwrap();
    assert_eq!((edited.id.as_str(), edited.added_at.as_str(), edited.args.clone()), (e.id.as_str(), e.added_at.as_str(), vec![lit("-f")]));
    assert!(s.edit(&e.id, &EntryInput { program: "sudo".into(), args: vec![], rest: None, note: String::new() }).is_err(), "an edit is checked like an add");
    // Saved, and read again by a new store.
    let again = AllowStore::open(dir.path());
    assert_eq!(again.snapshot().entries, s.snapshot().entries);
    s.remove(&e.id).unwrap();
    assert!(engine.allow_list().entries().is_empty());
    assert!(s.remove(&e.id).is_err());
}

#[test]
fn uses_are_counted_and_the_cards_always_adds_the_exact_command_once() {
    use kagent_core::allowlist::AllowSink;
    let (_dir, s, _engine) = store();
    let id = s.remember("hostname -s").unwrap();
    assert_eq!(s.remember("hostname -s").unwrap(), id, "not twice");
    let e = s.snapshot().entries[0].clone();
    assert_eq!((e.source, e.args.clone(), e.rest.clone()), (Source::Card, vec![lit("-s")], None), "the narrowest entry");
    assert!(s.remember("bash -c id").is_err() && s.remember("ls | sh").is_err());
    s.used(&id);
    s.used(&id);
    let e = s.snapshot().entries[0].clone();
    assert_eq!(e.uses, 2);
    assert!(e.last_used.is_some());
    let v = s.view();
    assert_eq!(v["entries"][0]["active"], true);
    assert!(v["entries"][0]["words"].as_str().unwrap().starts_with("hostname ("), "{v}");
    assert_eq!(s.check("hostname -s")["entry"], json!(id));
    assert!(s.check("hostname -s; id")["entry"].is_null());
}

#[test]
fn an_entry_written_into_the_file_by_hand_is_checked_and_never_matches() {
    let dir = tempfile::tempdir().unwrap();
    let bash = std::fs::canonicalize("/usr/bin/bash").map(|p| p.to_string_lossy().to_string()).unwrap_or("/usr/bin/bash".into());
    let file = json!({"version": 1, "entries": [
        {"id": "al_bad", "program": bash, "args": [{"kind": "literal", "value": "-c"}], "rest": {"pattern": {"kind": "name"}, "max": 1}},
        {"id": "al_ok", "program": std::fs::canonicalize("/usr/bin/hostname").unwrap(), "args": [{"kind": "literal", "value": "-s"}]}
    ]});
    std::fs::write(dir.path().join(FILE), file.to_string()).unwrap();
    let s = AllowStore::open(dir.path());
    let engine = Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![]));
    s.attach(engine.clone());
    let active: Vec<String> = engine.allow_list().entries().iter().map(|e| e.id.clone()).collect();
    assert_eq!(active, vec!["al_ok"], "the shell is kept in the file but never active");
    let v = s.view();
    assert_eq!(v["entries"][0]["active"], false);
    assert!(v["entries"][0]["refused"].as_str().unwrap().contains("class B"), "{v}");
    assert!(s.check("bash -c x")["entry"].is_null());
    // A file that cannot be read is kept aside, not lost.
    std::fs::write(dir.path().join(FILE), "{not json").unwrap();
    let s = AllowStore::open(dir.path());
    assert!(s.snapshot().entries.is_empty() && dir.path().join(format!("{FILE}.bad")).exists());
}

#[tokio::test]
async fn the_routes_take_the_owners_token_and_refuse_an_agent_token() {
    let (_dir, s, _engine) = store();
    let owner = "owner-token-0123456789".to_string();
    let app = axum::Router::new().nest("/api", crate::server::guard_api(http::routes::<()>(s.clone()), Arc::new(owner.clone())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let send = |method: reqwest::Method, path: &str, token: &str, body: Option<Value>| {
        let mut r = client.request(method, format!("{base}{path}")).header("authorization", format!("Bearer {token}"));
        if let Some(b) = body {
            r = r.json(&b);
        }
        r.send()
    };
    let body = json!({"program": "hostname", "args": [{"kind": "literal", "value": "-s"}]});
    for token in ["at_agenttoken", "wrong"] {
        for (m, path, b) in [
            (reqwest::Method::GET, "/api/allow-list", None),
            (reqwest::Method::POST, "/api/allow-list", Some(body.clone())),
            (reqwest::Method::PUT, "/api/allow-list/al_x", Some(body.clone())),
            (reqwest::Method::DELETE, "/api/allow-list/al_x", None),
            (reqwest::Method::POST, "/api/allow-list/check", Some(json!({"command": "hostname -s"}))),
        ] {
            let status = send(m.clone(), path, token, b).await.unwrap().status().as_u16();
            assert_eq!(status, if token.starts_with("at_") { 403 } else { 401 }, "{m} {path} with {token}");
        }
    }
    assert!(s.snapshot().entries.is_empty(), "nothing was added");
    let res = send(reqwest::Method::POST, "/api/allow-list", &owner, Some(body)).await.unwrap();
    assert_eq!(res.status().as_u16(), 200);
    let res = send(reqwest::Method::POST, "/api/allow-list", &owner, Some(json!({"program": "sudo", "args": []}))).await.unwrap();
    assert_eq!(res.status().as_u16(), 400);
    let v: Value = res.json().await.unwrap();
    assert!(v["error"]["message"].as_str().unwrap().contains("class A"), "{v}");
    let res = send(reqwest::Method::POST, "/api/allow-list", &owner, Some(json!({"program": "ls", "args": [{"kind": "regex", "value": ".*"}]}))).await.unwrap();
    assert_eq!(res.status().as_u16(), 400, "no free regex");
    let v: Value = send(reqwest::Method::GET, "/api/allow-list", &owner, None).await.unwrap().json().await.unwrap();
    assert_eq!(v["entries"].as_array().unwrap().len(), 1);
    server.abort();
}

#[test]
fn the_file_and_its_backup_are_kagents_own_configuration() {
    use kagent_core::agent::hooks::protect;
    let (config, _) = protect::dirs();
    for name in [FILE, "allow-list-rules-backup.json"] {
        let path = config.join(name).display().to_string();
        assert!(protect::is_protected(&path), "a file tool asks for {path}");
        for cmd in [format!("echo x > {path}"), format!("cp /tmp/x {path}"), format!("rm {path}"), format!("sed -i s/a/b/ {path}")] {
            assert!(protect::protected_command(&cmd, None), "{cmd}");
        }
    }
}
