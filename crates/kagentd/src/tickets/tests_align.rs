//! Aligning on change (tickets.md section 12): what marks, what does not, and that only the owner resolves a mark.

use serde_json::json;
use tokio::sync::broadcast;

use super::tool::{TicketsCell, TicketsTool};
use super::align::{Action, AlignInput};
use super::*;
use kagent_core::tool::{Tool, ToolContext};

fn rig() -> (Arc<Tickets>, broadcast::Receiver<kagent_core::protocol::AgentEvent>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = broadcast::channel(64);
    (Tickets::new(dir.path().join("tickets"), tx), rx, dir)
}

fn add(h: &Tickets, title: &str, parent: Option<&str>) -> Ticket {
    h.create(Create { project: None, title: title.into(), parent: parent.map(str::to_string), ..Default::default() }, By::Owner).unwrap()
}

fn set(h: &Tickets, key: &str, u: serde_json::Value) -> Ticket {
    h.update(key, serde_json::from_value(u).unwrap(), By::Owner).unwrap().0
}

fn marks(h: &Tickets, key: &str) -> Vec<(String, String)> {
    h.get(key).unwrap().out_of_line.iter().map(|m| (m.id.clone(), m.what.clone())).collect()
}

#[test]
fn a_state_or_scope_change_marks_open_children_and_what_a_ticket_blocks() {
    let (h, mut rx, _d) = rig();
    let p = add(&h, "Parent", None);
    let c1 = add(&h, "Child one", Some(&p.key));
    let c2 = add(&h, "Child two", Some(&p.key));
    let done = add(&h, "Child done", Some(&p.key));
    set(&h, &done.key, json!({"state": "done"}));
    let other = add(&h, "Blocked", None);
    set(&h, &p.key, json!({"links": [{"kind": "blocks", "value": other.key, "label": ""}]}));
    assert_eq!(marks(&h, &other.key), vec![("IN-1:blocking".into(), "IN-1 now blocks this ticket".into())]);
    while rx.try_recv().is_ok() {}
    set(&h, &p.key, json!({"state": "dropped"}));
    assert_eq!(marks(&h, &c1.key), vec![("IN-1:state".into(), "state: todo -> dropped".into())]);
    assert_eq!(marks(&h, &c2.key).len(), 1);
    assert_eq!(marks(&h, &other.key).len(), 2, "the blocked ticket has the blocking mark and the state mark");
    assert!(marks(&h, &done.key).is_empty(), "a done ticket is not marked");
    assert!(marks(&h, &p.key).is_empty(), "the changed ticket is not marked");
    // The linked ticket itself is untouched: no change of state, text, history or time.
    let c = h.get(&c1.key).unwrap();
    assert_eq!((c.state, c.history.len(), c.updated_at), (State::Todo, 1, c1.updated_at));
    let announced: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|e| match e { kagent_core::protocol::AgentEvent::TicketChanged { key, .. } => Some(key), _ => None }).collect();
    assert!(announced.contains(&c1.key) && announced.contains(&other.key), "{announced:?}");
    // Scope text marks too; labels, priority and notes do not.
    set(&h, &p.key, json!({"state": "todo"}));
    set(&h, &p.key, json!({"labels": ["x"], "priority": "high", "note": "n"}));
    assert_eq!(marks(&h, &c2.key).iter().filter(|m| m.0 == "IN-1:scope").count(), 0);
    set(&h, &p.key, json!({"description": "new text", "title": "Parent 2"}));
    assert!(marks(&h, &c2.key).contains(&("IN-1:scope".into(), "title, description changed".into())));
}

#[test]
fn a_second_change_of_the_same_kind_replaces_the_mark_and_marks_are_capped() {
    let (h, _rx, _d) = rig();
    let p = add(&h, "Parent", None);
    let c = add(&h, "Child", Some(&p.key));
    set(&h, &p.key, json!({"state": "in_progress"}));
    set(&h, &p.key, json!({"state": "in_review"}));
    assert_eq!(marks(&h, &c.key), vec![("IN-1:state".into(), "state: in_progress -> in_review".into())]);
    // 25 blockers of one ticket: one mark each (the source is part of the id), only the newest 20 stay.
    let (h2, _rx2, _d2) = rig();
    let blocked = add(&h2, "Blocked", None);
    for i in 0..25 {
        let s = add(&h2, &format!("Blocker {i}"), None);
        set(&h2, &s.key, json!({"links": [{"kind": "blocks", "value": blocked.key, "label": ""}]}));
    }
    let ids: Vec<String> = h2.get(&blocked.key).unwrap().out_of_line.into_iter().map(|m| m.id).collect();
    assert_eq!(ids.len(), MAX_MARKS);
    assert_eq!(ids.last().unwrap(), "IN-26:blocking");
    assert!(!ids.contains(&"IN-2:blocking".to_string()), "the oldest went first");
}

#[test]
fn blocks_links_name_a_ticket_of_the_project_and_removing_one_marks_too() {
    let (h, _rx, _d) = rig();
    let a = add(&h, "A", None);
    let b = add(&h, "B", None);
    let upd = |links: serde_json::Value| h.update(&a.key, serde_json::from_value(json!({"links": links})).unwrap(), By::Owner);
    assert!(upd(json!([{"kind": "blocks", "value": "IN-99", "label": ""}])).unwrap_err().message().contains("no ticket IN-99"));
    assert!(upd(json!([{"kind": "blocks", "value": "IN-1", "label": ""}])).unwrap_err().message().contains("cannot block itself"));
    assert!(upd(json!([{"kind": "blocks", "value": "nonsense", "label": ""}])).unwrap_err().message().contains("a ticket key"));
    upd(json!([{"kind": "blocks", "value": b.key, "label": ""}])).unwrap();
    upd(json!([])).unwrap();
    assert_eq!(marks(&h, &b.key), vec![("IN-1:blocking".into(), "IN-1 no longer blocks this ticket".into())]);
}

#[test]
fn a_file_of_the_old_format_reads_unchanged_and_is_written_without_marks() {
    let (h, _rx, d) = rig();
    let old = json!({"project": null, "prefix": "IN", "next": 3, "tickets": [
        {"key": "IN-1", "title": "Old", "state": "todo", "createdAt": "2026-11-01T09:00:00Z", "updatedAt": "2026-11-01T09:00:00Z",
         "links": [{"kind": "url", "value": "https://x.test"}]},
        {"key": "IN-2", "title": "Old child", "state": "todo", "parent": "IN-1", "createdAt": "2026-11-01T09:00:00Z", "updatedAt": "2026-11-01T09:00:00Z"}]});
    let dir = d.path().join("tickets");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inbox.json"), serde_json::to_vec(&old).unwrap()).unwrap();
    let t = h.get("IN-2").unwrap();
    assert!(t.out_of_line.is_empty() && t.parent.as_deref() == Some("IN-1"));
    set(&h, "IN-2", json!({"priority": "low"}));
    let text = std::fs::read_to_string(dir.join("inbox.json")).unwrap();
    assert!(!text.contains("outOfLine"), "a ticket with no marks writes none");
    set(&h, "IN-1", json!({"state": "in_progress"}));
    assert!(std::fs::read_to_string(dir.join("inbox.json")).unwrap().contains("outOfLine"));
}

#[test]
fn the_owner_accepts_with_a_note_or_dismisses_and_nothing_else_changes() {
    let (h, _rx, _d) = rig();
    let p = add(&h, "Parent", None);
    let c = add(&h, "Child", Some(&p.key));
    set(&h, &p.key, json!({"state": "dropped"}));
    let mark = "IN-1:state".to_string();
    let t = h.align(&c.key, &AlignInput { mark: mark.clone(), action: Action::Accept }).unwrap();
    assert!(t.out_of_line.is_empty());
    assert_eq!(t.notes.len(), 1);
    assert_eq!(t.notes[0].by, By::Owner);
    assert_eq!(t.notes[0].text, "Aligned with IN-1: state: todo -> dropped. IN-1 is now: dropped, \"Parent\".");
    assert_eq!(t.history.last().unwrap().what, "aligned with IN-1 (state: todo -> dropped): accepted");
    assert_eq!((t.state, t.description.as_str(), t.parent.as_deref()), (State::Todo, "", Some("IN-1")), "accept changes no field");
    assert!(matches!(h.align(&c.key, &AlignInput { mark: mark.clone(), action: Action::Accept }), Err(TicketError::NotFound(_))), "a resolved mark is gone");
    set(&h, &p.key, json!({"title": "Parent two"}));
    let t = h.align(&c.key, &AlignInput { mark: "IN-1:scope".into(), action: Action::Dismiss }).unwrap();
    assert!(t.out_of_line.is_empty() && t.notes.len() == 1, "dismiss writes no note");
    assert_eq!(t.history.last().unwrap().what, "aligned with IN-1 (title changed): dismissed");
    assert!(matches!(h.align("IN-77", &AlignInput { mark, action: Action::Dismiss }), Err(TicketError::NotFound(_))));
}

#[test]
fn no_body_can_carry_marks_and_the_route_takes_only_the_two_actions() {
    let (h, _rx, _d) = rig();
    let t = add(&h, "A", None);
    assert!(super::http::change(&h, &t.key, &json!({"outOfLine": []})).is_err(), "PUT refuses an outOfLine field");
    assert!(serde_json::from_value::<Create>(json!({"title": "x", "outOfLine": []})).is_err());
    assert!(serde_json::from_value::<AlignInput>(json!({"mark": "a", "action": "delete"})).is_err());
    assert!(serde_json::from_value::<AlignInput>(json!({"mark": "a", "action": "accept", "x": 1})).is_err());
}

#[tokio::test]
async fn the_tool_reads_the_marks_and_cannot_resolve_them() {
    let (h, _rx, _d) = rig();
    let cell: TicketsCell = Default::default();
    let _ = cell.set(h.clone());
    let tool = TicketsTool::new(cell);
    let run = |v: serde_json::Value| {
        let tool = &tool;
        async move { tool.call(v, ToolContext::standalone(std::time::Duration::from_secs(5), 10_000)).await.unwrap() }
    };
    let none = run(json!({"action": "out_of_line"})).await;
    assert_eq!(none.content, "Nothing is out of line in Inbox.");
    let p = add(&h, "Parent", None);
    let c = add(&h, "Child", Some(&p.key));
    set(&h, &p.key, json!({"state": "dropped"}));
    let all = run(json!({"action": "out_of_line"})).await;
    assert!(all.content.starts_with("IN-2 is out of line: IN-1 state: todo -> dropped ("), "{}", all.content);
    assert_eq!(run(json!({"action": "out_of_line", "key": "IN-1"})).await.content, "Nothing is out of line in Inbox.");
    assert!(run(json!({"action": "list"})).await.content.contains("IN-2 [todo, none] Child [out of line: 1]"));
    assert!(tool.assess(&json!({"action": "out_of_line"})).read_only, "reading the marks asks nothing");
    // Every way the agent could try to resolve: an unknown action, or an update that carries marks.
    for input in [json!({"action": "align", "key": c.key, "mark": "IN-1:state"}), json!({"action": "accept", "key": c.key}), json!({"action": "dismiss", "key": c.key})] {
        let o = run(input).await;
        assert!(o.content.contains("unknown action"), "{}", o.content);
    }
    let o = run(json!({"action": "update", "key": c.key, "outOfLine": []})).await;
    assert!(o.content.contains("nothing to change"), "an unknown field changes nothing: {}", o.content);
    assert_eq!(h.get(&c.key).unwrap().out_of_line.len(), 1, "the mark stays");
}

#[tokio::test]
async fn an_agent_token_is_refused_on_the_align_route() {
    use axum::routing::post as post_route;
    let owner = Arc::new("owner-token".to_string());
    let app = crate::server::guard_api(axum::Router::new().route("/api/tickets/{key}/align", post_route(|| async { "aligned" })), owner);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    for token in ["at_0123456789abcdef", "wrong", ""] {
        let res = client.post(format!("{base}/api/tickets/KA-1/align")).bearer_auth(token).json(&json!({"mark": "a", "action": "accept"})).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403), "{token}: {}", res.status());
    }
    assert_eq!(client.post(format!("{base}/api/tickets/KA-1/align")).bearer_auth("owner-token").json(&json!({})).send().await.unwrap().status().as_u16(), 200);
}
