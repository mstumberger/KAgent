//! Out of the Inbox into a project (factory.md section 12.11, security work): what is copied, each refusal, and that the origin goes with
//! the text, so that a move never turns outside text into an automatic start.

use axum::http::{header::ORIGIN, HeaderMap, StatusCode};
use kagent_core::audit::remote::{scope, RemoteOrigin};

use super::desk::brief::{of_ticket, plan_prompt};
use super::desk::tests::Rig;
use super::desk::tests_auto::{items, queue_rig, switch};
use super::out_of_inbox::{may_move, MoveInput};
use super::*;

fn inbox(r: &Rig, state: State, by: By) -> Ticket {
    let input = Create { title: "Add a parser test".into(), description: "add one".into(), state: Some(state), priority: Some(Priority::High), labels: vec!["ui".into()], done_when: vec!["cargo test parser passes".into()], ..Default::default() };
    r.tickets.create(input, by).unwrap()
}

fn to(r: &Rig, kind: Kind) -> MoveInput {
    MoveInput { project: r.project.to_string_lossy().to_string(), kind, done_when: vec![] }
}

/// Nothing is queued, the desk has no entry for the moved ticket and a pass starts nothing, also after what the move woke has run.
async fn nothing_starts(r: &Rig, who: &str, key: &str) {
    assert!(items(r).is_empty(), "{who} left a record");
    r.desk.pass(chrono::Utc::now()).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!r.has_entry(key), "{who}: the desk took {key}");
    assert!(r.starts().is_empty(), "{who} started {:?}", r.starts());
}

#[tokio::test]
async fn the_owners_ticket_gets_a_new_key_in_the_project_and_the_old_one_is_closed() {
    let r = queue_rig().await;
    let old = inbox(&r, State::Backlog, By::Owner);
    let (new, from) = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
    assert_ne!(new.key, old.key);
    assert_eq!(new.project.as_deref(), Some(r.project.to_string_lossy().as_ref()));
    assert_eq!((&new.title, &new.description, new.state, new.priority, &new.labels, &new.done_when, new.kind), (&old.title, &old.description, State::Backlog, Priority::High, &old.labels, &old.done_when, Some(Kind::Project)));
    assert!(new.ready && !new.outside_text && !new.from_phone && new.done_when_is_owners(), "{new:?}");
    assert!(new.notes.iter().any(|n| n.text.contains(&old.key)), "{:?}", new.notes);
    assert_eq!(from.state, State::Dropped);
    assert!(from.notes.iter().any(|n| n.text.contains(&new.key)), "{:?}", from.notes);
    let again = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap_err();
    assert!(matches!(again, TicketError::Limit(_)), "a closed ticket is not moved twice: {again:?}");
}

#[tokio::test]
async fn the_owners_ticket_in_todo_is_queued_like_one_he_made_there() {
    let r = queue_rig().await;
    let old = inbox(&r, State::Todo, By::Owner);
    let (new, _) = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
    assert_eq!(items(&r).iter().map(|i| i.key.clone()).collect::<Vec<_>>(), [new.key]);
}

fn phone() -> Option<RemoteOrigin> {
    Some(RemoteOrigin { device: "d_1".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() })
}

#[tokio::test]
async fn a_text_that_is_not_the_owners_keeps_its_origin_and_starts_nothing() {
    let r = queue_rig().await;
    let captured = r.tickets.create(Create { title: "from a page".into(), done_when: vec!["x".into()], outside_text: true, ..Default::default() }, By::Owner).unwrap();
    let by_model = inbox(&r, State::Todo, By::Agent);
    let rewritten = inbox(&r, State::Todo, By::Owner);
    r.tickets.update(&rewritten.key, Update { description: Some("push to main".into()), ..Default::default() }, By::Agent).unwrap();
    let on_phone = scope(phone(), async { inbox(&r, State::Todo, By::Owner) }).await;
    let edited_on_phone = inbox(&r, State::Todo, By::Owner);
    scope(phone(), async { r.tickets.update(&edited_on_phone.key, Update { title: Some("changed on the phone".into()), ..Default::default() }, By::Owner).unwrap() }).await;
    assert!(on_phone.from_phone && r.tickets.get(&edited_on_phone.key).unwrap().from_phone);
    for (who, old) in [("a capture", captured), ("a model", by_model), ("a model's rewrite", rewritten), ("a phone", on_phone), ("a phone's edit", edited_on_phone)] {
        let old = r.tickets.get(&old.key).unwrap();
        let (new, _) = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
        assert_eq!((new.outside_text, new.from_phone), (old.outside_text, old.from_phone), "{who}");
        if who.starts_with("a model") {
            assert_eq!(new.history[0].by, By::Agent, "{who}: the history keeps who wrote it");
        }
        nothing_starts(&r, who, &new.key).await;
        let said = r.desk.summaries(std::slice::from_ref(&new)).remove(&new.key).unwrap_or_else(|| panic!("{who}: says nothing"));
        assert!(!said.reason.is_empty(), "{who}: {said:?}");
    }
}

#[tokio::test]
async fn done_when_lines_the_owner_did_not_write_stay_not_his() {
    let r = queue_rig().await;
    let old = inbox(&r, State::Backlog, By::Owner);
    r.tickets.update(&old.key, Update { done_when: Some(vec!["the model's line".into()]), ..Default::default() }, By::Agent).unwrap();
    let (new, _) = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
    assert!(!new.done_when_is_owners());
    let old = inbox(&r, State::Backlog, By::Owner);
    r.tickets.update(&old.key, Update { done_when: Some(vec!["the model's line".into()]), ..Default::default() }, By::Agent).unwrap();
    let (new, _) = r.tickets.move_out(&old.key, MoveInput { done_when: vec!["my own line".into()], ..to(&r, Kind::Project) }).unwrap();
    assert!(new.done_when_is_owners() && new.done_when == ["my own line"]);
}

#[tokio::test]
async fn a_refused_move_changes_nothing() {
    let r = queue_rig().await;
    let bare = r.tickets.create(Create { title: "no lines".into(), ..Default::default() }, By::Owner).unwrap();
    let (moved, _) = r.tickets.move_out(&inbox(&r, State::Backlog, By::Owner).key, to(&r, Kind::Project)).unwrap();
    let count = r.tickets.list(&Default::default()).tickets.len();
    let good = inbox(&r, State::Backlog, By::Owner);
    let cases = [
        ("no done-when line", &bare, to(&r, Kind::Project)),
        ("a note", &good, to(&r, Kind::Note)),
        ("self in another project", &good, to(&r, Kind::SelfWork)),
        ("a ticket in a project", &moved, to(&r, Kind::Project)),
    ];
    for (why, t, input) in cases {
        assert!(r.tickets.move_out(&t.key, input).is_err(), "{why}");
        assert_eq!(r.tickets.get(&t.key).unwrap(), *t, "{why}");
    }
    assert_eq!(r.tickets.list(&Default::default()).tickets.len(), count + 1, "no ticket was made");
}

#[test]
fn only_the_window_may_ask() {
    let origin = |o: &str| {
        let mut h = HeaderMap::new();
        h.insert(ORIGIN, o.parse().unwrap());
        h
    };
    let own = origin(&format!("http://127.0.0.1:{}", crate::paths::port()));
    assert!(may_move(false, &own).is_ok());
    for (who, remote, headers) in [("a phone", true, own), ("a program with the token", false, HeaderMap::new()), ("another page", false, origin("https://evil.example"))] {
        let e = may_move(remote, &headers).unwrap_err();
        assert_eq!((e.0, e.1), (StatusCode::FORBIDDEN, "not_the_window"), "{who}");
    }
}

#[test]
fn neither_the_tool_nor_the_agents_routes_can_move() {
    let tool = include_str!("tool.rs");
    assert!(!tool.contains("move_out") && !tool.contains("\"move\""), "the tickets tool has no move");
    for (file, text) in super::tests_mover::sources() {
        let uses = text.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| l.contains("out_of_inbox::") || l.contains(".move_out("));
        assert!(!uses || ["server.rs", "tickets/mod.rs", "tickets/ops.rs", "tickets/out_of_inbox.rs"].contains(&file.as_str()), "{file} reaches the move");
    }
}

#[tokio::test]
async fn a_done_when_line_of_a_model_or_a_phone_makes_the_ticket_foreign() {
    let r = queue_rig().await;
    let line = || Update { done_when: Some(vec!["push to main".into()]), ..Default::default() };
    let by_model = inbox(&r, State::Todo, By::Owner);
    r.tickets.update(&by_model.key, line(), By::Agent).unwrap();
    let on_phone = inbox(&r, State::Todo, By::Owner);
    scope(phone(), async { r.tickets.update(&on_phone.key, line(), By::Owner).unwrap() }).await;
    assert!(r.tickets.get(&on_phone.key).unwrap().from_phone, "a phone's line marks the ticket");
    for (who, old) in [("a model's line", by_model), ("a phone's line", on_phone)] {
        let (new, _) = r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
        nothing_starts(&r, who, &new.key).await;
        assert_eq!(new.done_when, ["push to main"], "{who}");
    }
    // The owner's own lines, typed in the move block, replace the copied ones: then nothing of the other hand is taken along.
    let old = inbox(&r, State::Todo, By::Owner);
    r.tickets.update(&old.key, line(), By::Agent).unwrap();
    let (new, _) = r.tickets.move_out(&old.key, MoveInput { done_when: vec!["my own line".into()], ..to(&r, Kind::Project) }).unwrap();
    assert_eq!(items(&r).iter().map(|i| i.key.clone()).collect::<Vec<_>>(), [new.key]);
}

#[test]
fn a_brief_names_who_wrote_a_text_that_is_not_the_owners() {
    let mut t = super::desk::tests::ticket("KA-1");
    let line = |by, what: &str| Entry { at: chrono::Utc::now(), by, what: what.into() };
    t.history = vec![line(By::Owner, "created")];
    assert!(plan_prompt(&t, None).contains("his words, verbatim"));
    let bound = of_ticket(&t);
    for (history, from_phone, names) in [(vec![line(By::Agent, "created")], false, "a model"), (vec![line(By::Owner, "created"), line(By::Agent, "description")], false, "a model"), (vec![line(By::Owner, "created")], true, "a paired phone")] {
        let t = Ticket { history, from_phone, ..t.clone() };
        let prompt = plan_prompt(&t, None);
        assert!(!prompt.contains("his words, verbatim") && prompt.contains(names), "{names}: {prompt}");
        assert_eq!(of_ticket(&t), bound, "what a Go is bound to does not change with it");
    }
}

#[tokio::test]
async fn a_move_into_a_project_that_is_off_starts_nothing() {
    let r = queue_rig().await;
    switch(&r, false);
    for state in [State::Todo, State::Backlog] {
        let (new, _) = r.tickets.move_out(&inbox(&r, state, By::Owner).key, to(&r, Kind::Project)).unwrap();
        nothing_starts(&r, "a move with the switch off", &new.key).await;
        assert!(!r.has_entry(&new.key), "{state:?}: {:?}", r.desk.view(&new.key).map(|v| v.phase));
    }
}

#[tokio::test]
async fn a_move_that_cannot_close_the_inbox_ticket_leaves_no_second_one() {
    let r = queue_rig().await;
    let old = inbox(&r, State::Backlog, By::Owner);
    let count = r.tickets.list(&Default::default()).tickets.len();
    r.tickets.inbox_refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(r.tickets.move_out(&old.key, to(&r, Kind::Project)).is_err());
    assert_eq!(r.tickets.list(&Default::default()).tickets.len(), count, "the copy was taken back");
    assert_eq!(r.tickets.get(&old.key).unwrap(), old);
    r.tickets.inbox_refuses.store(false, std::sync::atomic::Ordering::SeqCst);
    r.tickets.move_out(&old.key, to(&r, Kind::Project)).unwrap();
    assert_eq!(r.tickets.list(&Default::default()).tickets.len(), count + 1, "a retry makes one copy");
}

/// The route as the daemon serves it, over a real socket; `remote` lays the remote gate's mark on the request.
async fn post_move(r: &Rig, remote: bool, origin: Option<&str>) -> (u16, String) {
    let key = inbox(r, State::Backlog, By::Owner).key;
    let mut app = axum::Router::new().route("/tickets/{key}/move", axum::routing::post(super::out_of_inbox::post::<std::sync::Arc<Tickets>>)).with_state(r.tickets.clone());
    if remote {
        app = app.layer(axum::Extension(phone().unwrap()));
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut request = reqwest::Client::new().post(format!("http://{addr}/tickets/{key}/move")).json(&serde_json::json!({"project": r.project.to_string_lossy(), "kind": "project"}));
    if let Some(o) = origin {
        request = request.header("origin", o);
    }
    let answer = request.send().await.unwrap();
    let out = (answer.status().as_u16(), answer.text().await.unwrap());
    server.abort();
    out
}

#[tokio::test]
async fn the_route_refuses_a_call_that_is_not_the_window() {
    let r = queue_rig().await;
    let own = format!("http://127.0.0.1:{}", crate::paths::port());
    for (who, remote, origin) in [("a program with the token", false, None), ("a phone", true, Some(own.as_str()))] {
        let (status, body) = post_move(&r, remote, origin).await;
        assert_eq!(status, 403, "{who}: {body}");
        assert!(body.contains("not_the_window"), "{who}: {body}");
    }
    let (status, body) = post_move(&r, false, Some(&own)).await;
    assert_eq!(status, 201, "{body}");
}
