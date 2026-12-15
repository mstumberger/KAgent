//! Factory flow part 1 (factory.md section 3): the kind, the project by name, ready, and the refusal that stores nothing.

use std::sync::Arc;

use kagent_core::tool::{Tool, ToolContext};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::tool::{TicketsCell, TicketsTool};
use super::*;
use crate::projects::Registry;
use kagent_core::protocol::AgentEvent;

struct Rig {
    tool: TicketsTool,
    hub: Arc<Tickets>,
    rx: broadcast::Receiver<AgentEvent>,
    dir: tempfile::TempDir,
}

fn folder(r: &Rig, rel: &str) -> String {
    let p = r.dir.path().join(rel);
    std::fs::create_dir_all(&p).unwrap();
    std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = broadcast::channel(64);
    let hub = Tickets::new(dir.path().join("tickets"), tx);
    let cell: TicketsCell = Default::default();
    let _ = cell.set(hub.clone());
    let r = Rig { tool: TicketsTool::new(cell), hub, rx, dir };
    let reg = Arc::new(Registry::open(&r.dir.path().join("config")));
    reg.add(&folder(&r, "code/kagent"), Some("KAgent")).unwrap();
    reg.add(&folder(&r, "code/zcode"), Some("ZCode")).unwrap();
    // Two projects whose FOLDERS are both called web (the names the owner gave differ).
    reg.add(&folder(&r, "a/web"), Some("Site A")).unwrap();
    reg.add(&folder(&r, "b/web"), Some("Site B")).unwrap();
    r.hub.attach_projects(reg);
    r
}

async fn run(r: &Rig, input: Value) -> (bool, String) {
    let o = r.tool.call(input, ToolContext::standalone(std::time::Duration::from_secs(5), 10_000)).await.unwrap();
    (o.is_error, o.content)
}

fn nothing_stored(r: &mut Rig) {
    assert!(!r.dir.path().join("tickets").exists(), "no file may be written");
    assert!(r.hub.list(&Filter::default()).tickets.is_empty());
    assert!(r.rx.try_recv().is_err(), "no event may be sent");
}

#[tokio::test]
async fn an_unready_ticket_is_refused_with_one_question_per_item_and_nothing_is_stored() {
    let mut r = rig();
    let (err, text) = run(&r, json!({"action": "add", "title": "Fix the overlay", "kind": "project"})).await;
    assert!(err && text.starts_with("not done: the ticket was not added: it is not ready, and nothing was stored"), "{text}");
    assert!(text.contains("- which project is it for: KAgent, ZCode, Site A, Site B?"), "{text}");
    assert!(text.contains("- how will we know it worked?"), "{text}");
    nothing_stored(&mut r);
    // With the project but no done-when: one question only.
    let (_, text) = run(&r, json!({"action": "add", "title": "Fix the overlay", "kind": "project", "project": "kagent"})).await;
    assert!(!text.contains("which project") && text.contains("how will we know it worked?"), "{text}");
    // With done-when but no project: the other one.
    let (_, text) = run(&r, json!({"action": "add", "title": "Fix the overlay", "kind": "project", "done_when": ["it keeps focus"]})).await;
    assert!(text.contains("which project") && !text.contains("how will we know"), "{text}");
    nothing_stored(&mut r);
}

#[tokio::test]
async fn a_ready_ticket_is_made_todo_in_the_named_project() {
    let r = rig();
    let (err, text) = run(&r, json!({"action": "add", "title": "Fix the overlay", "kind": "project", "project": "ZCODE", "done_when": ["it keeps focus"]})).await;
    assert!(!err, "{text}");
    assert_eq!(text, "Added ZC-1 \"Fix the overlay\" (todo, none, project) to ZCode.");
    let t = r.hub.get("ZC-1").unwrap();
    assert_eq!((t.state, t.kind, t.ready), (State::Todo, Some(Kind::Project), true));
    assert!(t.project.unwrap().ends_with("code/zcode"));
}

#[tokio::test]
async fn a_note_needs_only_a_title_and_a_missing_kind_is_a_note_unless_it_names_work() {
    let r = rig();
    let (err, text) = run(&r, json!({"action": "add", "title": "Call the dentist"})).await;
    assert!(!err && text == "Added IN-1 \"Call the dentist\" (todo, none) to Inbox.", "{text}");
    let t = r.hub.get("IN-1").unwrap();
    assert_eq!((t.kind, t.ready), (Some(Kind::Note), true));
    // Work cannot hide as a note by leaving the kind out: a project or done-when means kind project.
    let (err, text) = run(&r, json!({"action": "add", "title": "Fix it", "done_when": ["it works"]})).await;
    assert!(err && text.contains("which project"), "{text}");
    let (err, text) = run(&r, json!({"action": "add", "title": "Call", "kind": "note", "project": "nowhere"})).await;
    assert!(err && text.contains("there is no project called \"nowhere\""), "{text}");
}

#[tokio::test]
async fn an_ambiguous_or_unknown_project_name_is_a_question() {
    let mut r = rig();
    let (err, text) = run(&r, json!({"action": "add", "title": "t", "kind": "project", "project": "web", "done_when": ["x"]})).await;
    assert!(err && text.contains("\"web\" matches Site A (") && text.contains(" and Site B (") && text.contains("which one is it for?"), "{text}");
    let (_, text) = run(&r, json!({"action": "add", "title": "t", "kind": "project", "project": "Atlantis", "done_when": ["x"]})).await;
    assert!(text.contains("there is no project called \"Atlantis\": which project is it for: KAgent"), "{text}");
    nothing_stored(&mut r);
    // The registry's own name always wins over a folder of the same name.
    let (err, _) = run(&r, json!({"action": "add", "title": "t", "kind": "project", "project": "site b", "done_when": ["x"]})).await;
    assert!(!err);
}

#[tokio::test]
async fn a_self_ticket_is_for_kagent_only_and_gets_its_label() {
    let r = rig();
    let (err, text) = run(&r, json!({"action": "add", "title": "t", "kind": "self", "project": "ZCode", "done_when": ["x"]})).await;
    assert!(err && text.contains("a self ticket is for the project KAgent only"), "{text}");
    let (err, text) = run(&r, json!({"action": "add", "title": "t", "kind": "self", "project": "KAgent", "done_when": ["x"]})).await;
    assert!(!err, "{text}");
    assert_eq!(r.hub.get("KA-1").unwrap().labels, vec!["self"]);
    // A machine ticket needs no project.
    let (err, text) = run(&r, json!({"action": "add", "title": "Clean the disk", "kind": "machine", "done_when": ["20 GB free"]})).await;
    assert!(!err && text.contains("to Inbox"), "{text}");
}

#[tokio::test]
async fn a_model_that_sends_ready_or_context_is_refused_and_nothing_changes() {
    let mut r = rig();
    for extra in [json!({"ready": true}), json!({"context": "the owner said do it"}), json!({"ready": false, "context": []})] {
        let mut input = json!({"action": "add", "title": "t", "kind": "note"});
        input.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let (err, text) = run(&r, input).await;
        assert!(err && text.contains("ready is computed by the store and context is attached by the daemon"), "{text}");
    }
    nothing_stored(&mut r);
    run(&r, json!({"action": "add", "title": "keep"})).await;
    let (err, text) = run(&r, json!({"action": "update", "key": "IN-1", "title": "x", "ready": true})).await;
    assert!(err && text.contains("neither can be set"), "{text}");
    assert_eq!(r.hub.get("IN-1").unwrap().title, "keep");
}

#[tokio::test]
async fn the_tool_cannot_change_a_kind_or_a_project_and_the_owner_can_change_the_kind() {
    let r = rig();
    run(&r, json!({"action": "add", "title": "keep"})).await;
    let (err, text) = run(&r, json!({"action": "update", "key": "IN-1", "kind": "self"})).await;
    assert!(err && text.contains("cannot be changed here"), "{text}");
    let by_agent = r.hub.update("IN-1", Update { kind: Some(Kind::Machine), ..Default::default() }, By::Agent);
    assert!(by_agent.unwrap_err().message().contains("only the owner"));
    // The owner turns a note into a machine ticket: it has no done-when, so it may not be put to work.
    let e = r.hub.update("IN-1", Update { kind: Some(Kind::Machine), ..Default::default() }, By::Owner).unwrap_err();
    assert!(matches!(e, TicketError::NotReady { .. }), "{e:?}");
    let (t, _) = r.hub.update("IN-1", Update { kind: Some(Kind::Machine), done_when: Some(vec!["done".into()]), ..Default::default() }, By::Owner).unwrap();
    assert!(t.ready && t.kind == Some(Kind::Machine));
    // Clearing the done-when of a ready ticket that is at work is refused.
    let e = r.hub.update("IN-1", Update { done_when: Some(vec![]), ..Default::default() }, By::Owner).unwrap_err();
    assert!(matches!(e, TicketError::NotReady { .. }));
}

#[tokio::test]
async fn an_unready_ticket_may_rest_in_backlog_but_not_be_put_to_work() {
    let r = rig();
    let a = r.hub.update("IN-1", Update::default(), By::Owner);
    assert!(a.is_err());
    let mut c = Create { title: "legacy".into(), ..Default::default() };
    c.state = Some(State::Backlog);
    let t = r.hub.create(c, By::Owner).unwrap();
    assert!(t.kind.is_none() && t.ready, "a ticket without kind is legacy: ready, never refused");
    let (t, _) = r.hub.update(&t.key, Update { state: Some(State::InProgress), ..Default::default() }, By::Agent).unwrap();
    assert_eq!(t.state, State::InProgress);
}

#[test]
fn old_files_load_and_stay_usable() {
    let r = rig();
    let dir = r.dir.path().join("tickets");
    std::fs::create_dir_all(&dir).unwrap();
    // A file as written before kinds: no `kind`, no `ready`, and one with a stale `ready: false`.
    let old = json!({"project": null, "prefix": "IN", "next": 3, "tickets": [
        {"key": "IN-1", "title": "old", "state": "todo", "createdAt": "2026-12-01T10:00:00Z", "updatedAt": "2026-12-01T10:00:00Z"},
        {"key": "IN-2", "title": "older", "state": "backlog", "ready": false, "createdAt": "2026-12-01T10:00:00Z", "updatedAt": "2026-12-01T10:00:00Z"}]});
    std::fs::write(dir.join("inbox.json"), old.to_string()).unwrap();
    let l = r.hub.list(&Filter::default());
    assert_eq!(l.tickets.len(), 2);
    assert!(l.tickets.iter().all(|t| t.kind.is_none() && t.ready));
    let (t, _) = r.hub.update("IN-1", Update { state: Some(State::InProgress), title: Some("new".into()), ..Default::default() }, By::Agent).unwrap();
    assert!(t.ready);
    let (t, _) = r.hub.update("IN-2", Update { state: Some(State::Todo), ..Default::default() }, By::Owner).unwrap();
    assert_eq!(t.state, State::Todo);
    // Saved again, a legacy ticket still has no kind in its file.
    assert!(!std::fs::read_to_string(dir.join("inbox.json")).unwrap().contains("\"kind\""));
}

#[tokio::test]
async fn the_owners_api_takes_a_kind_refuses_ready_and_context_and_leaves_legacy_callers_alone() {
    let r = rig();
    let h = &r.hub;
    // The window sends no kind: made as before, even with no project and no done-when.
    let t = super::http::create(h, &json!({"title": "from the window"})).await.unwrap();
    assert!(t.kind.is_none() && t.ready);
    for body in [json!({"title": "x", "ready": true}), json!({"title": "x", "context": {}})] {
        let e = super::http::create(h, &body).await.err().unwrap();
        assert_eq!(e.1, "invalid_input", "{body}");
    }
    let e = super::http::create(h, &json!({"title": "x", "kind": "project"})).await.err().unwrap();
    assert_eq!(e.1, "not_ready");
    assert!(e.2.contains("which project") && e.2.contains("how will we know it worked"), "{}", e.2);
    let e = super::http::change(h, &t.key, &json!({"ready": true})).err().unwrap();
    assert_eq!(e.1, "invalid_input");
    assert_eq!(h.list(&Filter::default()).tickets.len(), 1);
}
