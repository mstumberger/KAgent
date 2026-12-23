//! The owner's side of the hold (memory.md section 11.1): accepting or editing a held memory, an import or a browser capture, makes it
//! an ordinary memory, and only as the owner SAW it (the hash of the text the page showed). The model paths are `held_tests.rs`.

use serde_json::json;

use super::held_tests::{call_in, held, origin, scope, tool, CANARY, CAP, CAP_ACME, HELD, HELD_ACME};
use super::*;

const QUERY: &str = "how does the zebra vault lever open";

#[tokio::test]
async fn accepting_makes_it_an_ordinary_memory_and_keeps_its_origin() {
    let h = held();
    let seen = h.hub.owner_get(HELD_ACME).unwrap().body_hash();
    let accepted = http::edit(&h.hub, HELD_ACME, &json!({"reviewed": true, "expect": seen})).unwrap();
    assert_eq!((accepted.source, accepted.reviewed), (MemorySource::User, true));
    assert_eq!(accepted.origin, Some(origin("/home/o/.claude/CLAUDE.md")), "the origin is kept");
    assert_eq!(accepted.project.as_deref(), Some(h.acme.as_str()), "the project is kept");
    let file = std::fs::read_to_string(h.hub.store().path(HELD_ACME)).unwrap();
    assert!(file.contains("importedFrom: claude\n") && file.contains("importedPath: \"/home/o/.claude/CLAUDE.md\"\n"), "{file}");
    let own = scope(Some(&h.acme));
    let (_, _, related) = h.hub.prompt_split_in(&MemorySection::default(), QUERY, 0, true, Some(&own));
    assert!(related.iter().any(|m| m.name == HELD_ACME), "{related:?}");
    h.hub.set_scope("s1", own);
    let (_, found) = call_in(tool(&h.hub, "memory_search").as_ref(), "s1", json!({"query": "zebra vault lever", "limit": 10})).await;
    assert!(found.contains(HELD_ACME), "{found}");
    let (error, said) = call_in(tool(&h.hub, "memory_get").as_ref(), "s1", json!({"name": HELD_ACME})).await;
    assert!(!error && said.contains("imported from claude file /home/o/.claude/CLAUDE.md, accepted by the owner"), "{said}");
    // The other ones are still held.
    assert!(h.hub.get(HELD).is_none() && h.hub.get(CAP).is_none() && h.hub.get(CAP_ACME).is_none());
}

#[test]
fn an_edit_by_the_owner_accepts_a_held_memory_and_keeps_its_origin() {
    let h = held();
    let seen = h.hub.owner_get(HELD).unwrap().body_hash();
    let edited = http::edit(&h.hub, HELD, &json!({"content": "The owner's own words now.", "expect": seen})).unwrap();
    assert_eq!((edited.source, edited.reviewed, edited.origin.is_some()), (MemorySource::User, true, true));
    assert!(h.hub.get(HELD).is_some());
}

#[test]
fn accepting_names_the_text_the_owner_saw() {
    let h = held();
    let view = |name: &str| MemoryView::of(&h.hub.owner_get(name).unwrap(), &h.hub.store().path(name), true);
    for (name, swap) in [(HELD, "CANARY-swapped-0f3a")] {
        let seen = view(name).content_hash.expect("a held memory's view carries the hash of its text");
        assert_eq!(seen, h.hub.owner_get(name).unwrap().body_hash());
        // Old clients, which send no hash: refused for a held memory, nothing changed.
        let err = http::edit(&h.hub, name, &json!({"reviewed": true})).unwrap_err();
        assert_eq!(err.0, axum::http::StatusCode::BAD_REQUEST, "{name}: {}", err.2);
        // The file changed on disk after the page showed it (a write by a file tool, another process): 409, nothing changed.
        let file = h.hub.store().path(name);
        let before = std::fs::read_to_string(&file).unwrap();
        let swapped = before.replace(CANARY, swap);
        assert_ne!(swapped, before);
        std::fs::write(&file, &swapped).unwrap();
        let err = http::edit(&h.hub, name, &json!({"reviewed": true, "expect": seen})).unwrap_err();
        assert_eq!(err.0, axum::http::StatusCode::CONFLICT, "{name}: {}", err.2);
        assert!(h.hub.owner_get(name).unwrap().held(), "{name} is still held");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), swapped, "the file is as the change left it");
        // The hash of the new text is what an owner who read it sends.
        let now = h.hub.owner_get(name).unwrap().body_hash();
        assert_ne!(now, seen);
        http::edit(&h.hub, name, &json!({"reviewed": true, "expect": now})).unwrap();
        assert!(!h.hub.owner_get(name).unwrap().held());
    }
    // An ordinary memory's edit needs no hash.
    h.hub.save(&NewMemory { name: "plain".into(), description: String::new(), r#type: MemoryType::Reference, body: "text".into(), source: MemorySource::User, project: None, origin: None }, None, SaveMode::Create).unwrap();
    http::edit(&h.hub, "plain", &json!({"description": "changed"})).unwrap();
    assert!(MemoryView::of(&h.hub.owner_get("plain").unwrap(), &h.hub.store().path("plain"), true).content_hash.is_none());
}
