//! The logic behind the routes of the instruction files step (import.md section 10.6): over a real memory hub in a temporary folder and
//! fixture files in temporary folders (from documentation, not recorded). The handlers only gather the inputs, so no `AppState` is
//! needed here; that an agent token is 403 on both methods is the walk of `agent_api/tests_walk.rs` over the real route table.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::instructions::{scan, Scan};
use super::instructions_http::{look_view, parse_post, store, Choice, MAX_WAITING};
use crate::memory::{MemoryHub, MemorySource, MemoryStore, MemoryType, NewMemory, Origin, SaveMode};

const CANARY: &str = "CANARY-imp-5b2c";
const KEY: &str = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";

struct Rig {
    hub: Arc<MemoryHub>,
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
    proj: tempfile::TempDir,
    out: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (events, _) = tokio::sync::broadcast::channel(16);
    let hub = Arc::new(MemoryHub::new(MemoryStore::new(dir.path().join("memory")), dir.path().join("sessions"), Arc::new(OnceLock::new()), events));
    // The core files are made by the first read, as the daemon's start does: the look itself then writes nothing.
    hub.all();
    Rig { hub, dir, home: tempfile::tempdir().unwrap(), proj: tempfile::tempdir().unwrap(), out: tempfile::tempdir().unwrap() }
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(r: &Rig) -> Scan {
    scan(r.home.path(), &[r.proj.path().to_path_buf()], &[r.dir.path().to_path_buf()], None, Instant::now() + Duration::from_secs(60))
}

fn home(r: &Rig) -> PathBuf {
    std::fs::canonicalize(r.home.path()).unwrap()
}

fn choose(s: &Scan, tail: &str) -> Choice {
    let f = s.found.iter().find(|f| f.path.ends_with(tail)).unwrap_or_else(|| panic!("{tail} not found"));
    Choice { key: f.key.clone(), hash: f.hash.clone() }
}

/// Every file under `dir` with its bytes.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&d) else { continue };
        for e in read.flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path(), std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn fixture(r: &Rig) {
    put(&r.home.path().join(".claude/CLAUDE.md"), "Always answer in Slovene.\n");
    put(&r.proj.path().join("AGENTS.md"), "Run the gate before a pull request.\n");
}

#[test]
fn look_writes_nothing() {
    let r = rig();
    fixture(&r);
    let (memory, sources) = (tree(&r.dir.path().join("memory")), (tree(r.home.path()), tree(r.proj.path())));
    let s = read(&r);
    let v = look_view(&r.hub, &s, &home(&r));
    assert_eq!(v["files"].as_array().unwrap().len(), 2);
    assert!(v["files"].as_array().unwrap().iter().all(|f| f["state"] == "new" && f["importable"] == true));
    assert_eq!((tree(&r.dir.path().join("memory")), (tree(r.home.path()), tree(r.proj.path()))), (memory, sources));
    assert!(r.hub.owner_all().iter().all(|m| !m.held()));
}

#[test]
fn import_stores_one_held_memory_per_file_with_its_origin_and_project() {
    let r = rig();
    fixture(&r);
    let s = read(&r);
    let out = store(&r.hub, &s, &[choose(&s, ".claude/CLAUDE.md"), choose(&s, "AGENTS.md")]);
    assert_eq!(out["imported"].as_array().unwrap().len(), 2, "{out}");
    assert!(out["skipped"].as_array().unwrap().is_empty());
    let user = s.found.iter().find(|f| f.path.ends_with(".claude/CLAUDE.md")).unwrap();
    let project = s.found.iter().find(|f| f.path.ends_with("AGENTS.md")).unwrap();
    let m = r.hub.owner_get(&user.name).expect("saved under its name");
    assert!(m.held() && m.source == MemorySource::Import && !m.reviewed && m.r#type == MemoryType::Reference, "{m:?}");
    assert_eq!(m.project, None, "a user-level file belongs to no project");
    let o = m.origin.expect("the origin is kept");
    assert_eq!((o.from.as_str(), o.path.as_str(), o.hash.as_str()), ("claude", user.path.to_str().unwrap(), user.hash.as_str()));
    assert!(m.body.contains("Always answer in Slovene.") && m.body.starts_with("Imported from Claude Code: "));
    let p = r.hub.owner_get(&project.name).unwrap();
    assert_eq!(p.project.as_deref(), Some(std::fs::canonicalize(r.proj.path()).unwrap().to_str().unwrap()));
    assert!(p.held());
    // Held: neither is in what a model path reads.
    assert!(r.hub.get(&user.name).is_none() && r.hub.all().iter().all(|m| !m.name.contains("claude-md") && !m.name.contains("agents-md")));
}

#[test]
fn the_same_file_again_is_same_and_adds_nothing() {
    let r = rig();
    fixture(&r);
    let s = read(&r);
    let pick = [choose(&s, "AGENTS.md")];
    store(&r.hub, &s, &pick);
    let before = tree(&r.dir.path().join("memory"));
    let again = store(&r.hub, &read(&r), &pick);
    assert!(again["imported"].as_array().unwrap().is_empty() && again["skipped"][0]["reason"] == "imported already", "{again}");
    assert_eq!(tree(&r.dir.path().join("memory")), before);
    let v = look_view(&r.hub, &read(&r), &home(&r));
    let f = v["files"].as_array().unwrap().iter().find(|f| f["kind"] == "agents-md").unwrap();
    assert_eq!((f["state"].as_str(), f["importable"].as_bool()), (Some("same"), Some(false)));
    assert!(f["importedAs"]["name"].is_string());
    assert_eq!(v["waiting"], 1);
}

#[test]
fn a_changed_file_adds_a_new_memory_and_leaves_the_accepted_one_untouched() {
    let r = rig();
    fixture(&r);
    let s = read(&r);
    let first = s.found.iter().find(|f| f.path.ends_with("AGENTS.md")).unwrap().name.clone();
    store(&r.hub, &s, &[choose(&s, "AGENTS.md")]);
    // The owner accepts it (what the Memory page's PUT does): the owner's memory now.
    let seen = r.hub.owner_get(&first).unwrap().content_hash();
    crate::memory::http::edit(&r.hub, &first, &json!({"reviewed": true, "expect": seen})).unwrap();
    let accepted = tree(&r.dir.path().join("memory")).into_iter().find(|(p, _)| p.ends_with(format!("{first}.md"))).expect("the accepted file");
    put(&r.proj.path().join("AGENTS.md"), "Run the gate. A new rule was added.\n");
    let s2 = read(&r);
    let v = look_view(&r.hub, &s2, &home(&r));
    let f = v["files"].as_array().unwrap().iter().find(|f| f["kind"] == "agents-md").unwrap();
    assert_eq!((f["state"].as_str(), f["importable"].as_bool()), (Some("changed"), Some(true)));
    let out = store(&r.hub, &s2, &[choose(&s2, "AGENTS.md")]);
    let second = out["imported"][0]["name"].as_str().unwrap().to_string();
    assert_ne!(second, first, "{out}");
    assert!(r.hub.owner_get(&second).unwrap().held());
    let after = tree(&r.dir.path().join("memory")).into_iter().find(|(p, _)| p.ends_with(format!("{first}.md"))).unwrap();
    assert_eq!(after, accepted, "the accepted memory's bytes are the same");
}

#[test]
fn a_file_changed_after_the_look_is_not_stored() {
    let r = rig();
    fixture(&r);
    let looked = read(&r);
    let pick = [choose(&looked, "AGENTS.md")];
    put(&r.proj.path().join("AGENTS.md"), &format!("Swapped after the preview. {CANARY}\n"));
    let out = store(&r.hub, &read(&r), &pick);
    assert!(out["imported"].as_array().unwrap().is_empty(), "{out}");
    assert_eq!(out["skipped"][0]["reason"], "the file changed since you looked: press Look again");
    assert!(r.hub.owner_all().iter().all(|m| m.source != MemorySource::Import), "nothing was stored");
    // A key that is not there at all.
    let gone = store(&r.hub, &read(&r), &[Choice { key: "0".repeat(16), hash: "sha256:x".into() }]);
    assert_eq!(gone["skipped"][0]["reason"], "that file is not there any more");
}

fn held(name: &str) -> NewMemory {
    let at = chrono::Utc::now();
    let origin = Origin { from: "claude".into(), path: format!("/x/{name}"), hash: format!("sha256:{}", "ab".repeat(32)), at };
    NewMemory { name: name.into(), description: "waiting".into(), r#type: MemoryType::Reference, body: format!("text of {name}"), source: MemorySource::Import, project: None, origin: Some(origin) }
}

#[test]
fn fifty_waiting_refuse_the_next() {
    let r = rig();
    fixture(&r);
    for i in 0..MAX_WAITING {
        r.hub.save(&held(&format!("waiting-{i:02}")), None, SaveMode::Create).unwrap();
    }
    let s = read(&r);
    assert_eq!(look_view(&r.hub, &s, &home(&r))["waiting"], 50);
    let out = store(&r.hub, &s, &[choose(&s, "AGENTS.md")]);
    assert_eq!(out["skipped"][0]["reason"], "50 imported files wait for your review: accept or delete some first", "{out}");
    assert!(r.hub.owner_get(&s.found[1].name).is_none() && r.hub.owner_get(&s.found[0].name).is_none());
}

#[test]
fn a_full_store_says_so() {
    let r = rig();
    fixture(&r);
    let mut i = 0;
    while r.hub.save(&crate::memory::NewMemory { name: format!("filler-{i:03}"), description: String::new(), r#type: MemoryType::Reference, body: "x".into(), source: MemorySource::User, project: None, origin: None }, None, SaveMode::Create).is_ok() {
        i += 1;
    }
    let s = read(&r);
    let out = store(&r.hub, &s, &[choose(&s, "AGENTS.md")]);
    assert!(out["imported"].as_array().unwrap().is_empty(), "{out}");
    assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("memory is full"), "{out}");
}

#[test]
fn more_than_twenty_files_or_an_unknown_field_is_400() {
    let one = json!({"key": "k", "hash": "h"});
    let bad = |v: Value| parse_post(v).err().map(|e| e.0);
    assert_eq!(bad(json!({"files": vec![one.clone(); 21]})), Some(StatusCode::BAD_REQUEST));
    assert_eq!(bad(json!({"files": []})), Some(StatusCode::BAD_REQUEST));
    assert_eq!(bad(json!({"files": [one.clone()], "all": true})), Some(StatusCode::BAD_REQUEST));
    assert_eq!(bad(json!({"files": [{"key": "k", "hash": "h", "path": "/etc/passwd"}]})), Some(StatusCode::BAD_REQUEST));
    assert_eq!(bad(json!({"keys": ["k"]})), Some(StatusCode::BAD_REQUEST));
    assert_eq!(parse_post(json!({"files": vec![one; 20]})).unwrap().len(), 20);
}

#[test]
fn no_answer_holds_a_secret_or_the_canary_of_a_followed_import() {
    let r = rig();
    put(&r.out.path().join("canary.txt"), CANARY);
    put(&r.home.path().join(".claude/CLAUDE.md"), &format!("Use {KEY} for the API.\nSee @{}/canary.txt\n", r.out.path().display()));
    put(&r.proj.path().join("AGENTS.md"), "The commit is 0123456789abcdef0123456789abcdef01234567 here.\n");
    put(&r.proj.path().join("CLAUDE.md"), "password: hunter2hunter2\n");
    let s = read(&r);
    let looked = look_view(&r.hub, &s, &home(&r)).to_string();
    let all: Vec<Choice> = s.found.iter().map(|f| Choice { key: f.key.clone(), hash: f.hash.clone() }).collect();
    let stored = store(&r.hub, &s, &all).to_string();
    let files = tree(&r.dir.path().join("memory")).into_iter().map(|(_, b)| String::from_utf8_lossy(&b).to_string()).collect::<String>();
    for text in [&looked, &stored, &files] {
        for leaked in [CANARY, "sk-ant-api03", "abcdefghijklmnop", "0123456789abcdef0123", "hunter2hunter2"] {
            assert!(!text.contains(leaked), "{leaked} is in an answer or a file");
        }
    }
    assert!(looked.contains("looks like a secret") && looked.contains("@"), "the refusal and the @ words are shown as text");
    assert_eq!(serde_json::from_str::<Value>(&stored).unwrap()["imported"].as_array().unwrap().len(), 2, "the two masked files were stored, the hex run was refused: {stored}");
}
