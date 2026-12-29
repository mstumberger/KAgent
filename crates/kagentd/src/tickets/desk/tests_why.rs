//! Why a ticket does not start (factory.md section 12.11): the order of the reasons, and the `desk` field of the list.

use serde_json::json;

use super::tests::Rig;
use super::tests_auto::{backlog, drag, queue_rig, switch};
use super::why::{obstacles, Obstacle, Shown, Summary, INBOX, NOTE, NOT_MOVED, NO_KIND};
use super::{auto, pump, Phase};
use crate::tickets::{http, By, Create, Kind, Mover, Priority, State, Ticket, Update};

fn said(r: &Rig, key: &str) -> Option<Summary> {
    r.desk.summaries(&r.tickets.list(&Default::default()).tickets).remove(key)
}

fn held(r: &Rig, key: &str) -> String {
    let s = said(r, key).unwrap_or_else(|| panic!("{key} says nothing"));
    assert_eq!(s.phase, Shown::Held, "{s:?}");
    s.reason
}

fn made(r: &Rig, project: bool, kind: Option<Kind>, state: State, outside_text: bool) -> Ticket {
    let input = Create { project: project.then(|| r.project.to_string_lossy().to_string()), title: "x".into(), state: Some(state), kind, done_when: vec!["x works".into()], outside_text, ..Default::default() };
    // A change by an agent: nothing starts by it, and nothing by its making either when the switch of created tickets is off.
    r.tickets.create(input, By::Owner).unwrap()
}

#[tokio::test]
async fn the_obstacles_come_in_one_order() {
    let r = queue_rig().await;
    let mut t = backlog(&r, "one", Priority::Medium);
    assert!(obstacles(&t, true).is_empty());
    (t.kind, t.project, t.ready, t.outside_text) = (None, None, false, true);
    assert_eq!(obstacles(&t, false), [Obstacle::NoKind, Obstacle::Inbox, Obstacle::NotReady, Obstacle::ProjectOff, Obstacle::Outside]);
}

#[tokio::test]
async fn every_ticket_in_todo_that_is_not_started_says_why() {
    let r = queue_rig().await;
    r.settings.write().unwrap().patch(json!({"desk": {"autoPlan": false}})).unwrap();
    let legacy = made(&r, true, None, State::Todo, false);
    assert_eq!(held(&r, &legacy.key), NO_KIND);
    let note = made(&r, true, Some(Kind::Note), State::Todo, false);
    assert_eq!(held(&r, &note.key), NOTE);
    let inbox = made(&r, false, Some(Kind::Machine), State::Todo, false);
    r.phase(&inbox.key, Phase::Waiting).await;
    assert_eq!(held(&r, &inbox.key), INBOX);
    let outside = made(&r, true, Some(Kind::Project), State::Todo, true);
    r.phase(&outside.key, Phase::Waiting).await;
    assert_eq!(held(&r, &outside.key), auto::OUTSIDE);
    // Made in todo by somebody else: the desk's own word (planning waits for a click) is what holds it.
    let other = made(&r, true, Some(Kind::Project), State::Todo, false);
    r.phase(&other.key, Phase::Waiting).await;
    let s = said(&r, &other.key).unwrap();
    assert_eq!((s.reason.as_str(), s.can_start), (super::AUTO_OFF, true));
    // Moved there by somebody else.
    let moved = backlog(&r, "moved", Priority::Medium);
    r.tickets.update(&moved.key, Update { state: Some(State::Todo), ..Default::default() }, By::Agent).unwrap();
    let s = said(&r, &moved.key).unwrap();
    assert_eq!((s.reason.as_str(), s.can_start), (NOT_MOVED, true));
    // The switch is off.
    switch(&r, false);
    assert_eq!(held(&r, &moved.key), auto::PROJECT_OFF);
    assert!(!said(&r, &moved.key).unwrap().can_start);
}

#[tokio::test]
async fn outside_todo_only_a_ticket_with_no_kind_in_the_backlog_has_a_reason() {
    let r = queue_rig().await;
    let legacy = made(&r, true, None, State::Backlog, false);
    assert_eq!(held(&r, &legacy.key), NO_KIND);
    let ready = backlog(&r, "one", Priority::Medium);
    let done = made(&r, true, None, State::Done, false);
    let working = made(&r, true, None, State::InProgress, false);
    for t in [&ready.key, &done.key, &working.key] {
        assert_eq!(said(&r, t), None, "{t}");
    }
}

#[tokio::test]
async fn the_queue_shows_its_places_in_the_order_they_start_and_why_they_wait() {
    let r = queue_rig().await;
    r.desk.pause_queue("you paused it");
    let low = backlog(&r, "low", Priority::Low);
    let urgent = backlog(&r, "urgent", Priority::Urgent);
    drag(&r, &low.key, "todo");
    drag(&r, &urgent.key, "todo");
    // Before the pump looked at it: the card says queued at once, with what holds the queue.
    let (a, b) = (said(&r, &urgent.key).unwrap(), said(&r, &low.key).unwrap());
    assert_eq!((a.phase, a.position, a.reason.as_str()), (Shown::Queued, Some(1), pump::PAUSED));
    assert_eq!((b.phase, b.position), (Shown::Queued, Some(2)));
    r.desk.resume_queue();
    r.desk.pass(chrono::Utc::now()).await;
    assert_eq!(said(&r, &urgent.key).unwrap().phase, Shown::Planning);
    let b = said(&r, &low.key).unwrap();
    assert_eq!((b.phase, b.position, b.reason.as_str()), (Shown::Queued, Some(1), pump::ONE_AT_A_TIME));
    r.phase(&urgent.key, Phase::Planned).await;
    // The plan came back and the ticket rests in in_review.
    let s = said(&r, &urgent.key).unwrap();
    assert_eq!((s.phase, s.reason.as_str()), (Shown::Planned, ""));
}

#[tokio::test]
async fn the_list_carries_the_desk_of_each_ticket() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    let legacy = r.tickets.create_as(Create { title: "y".into(), ..Default::default() }, By::Owner, Mover::Other).unwrap();
    let listing = r.tickets.list(&Default::default());
    let mut out = http::listing_json(&listing);
    http::with_desk(&mut out, &r.desk.summaries(&listing.tickets));
    let of = |key: &str| out["tickets"].as_array().unwrap().iter().find(|x| x["key"] == key).unwrap().clone();
    assert!(of(&t.key).get("desk").is_none(), "a ready ticket in the backlog says nothing");
    assert_eq!(of(&legacy.key)["desk"], json!({"phase": "held", "position": null, "reason": NO_KIND, "canStart": false}));
}

#[tokio::test]
async fn a_held_record_offers_start_only_while_nothing_stands_against_it() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    http::change(&r.tickets, &t.key, &json!({"title": "another wish"})).unwrap();
    r.desk.pass(chrono::Utc::now()).await;
    let s = said(&r, &t.key).unwrap();
    assert_eq!((s.reason.as_str(), s.can_start), (auto::CHANGED, true));
    // Start would answer 409 now: the button goes.
    switch(&r, false);
    assert!(!said(&r, &t.key).unwrap().can_start);
}

#[tokio::test]
async fn the_list_says_per_project_whether_it_is_on_however_the_folder_is_spelled() {
    let r = super::tests::rig().await;
    backlog(&r, "one", Priority::Medium);
    r.settings.write().unwrap().patch(json!({"desk": {"auto": {format!("{}/./", r.project.display()): {"on": true}}}})).unwrap();
    let mut listing = r.tickets.list(&Default::default());
    http::mark_switches(&mut listing, &r.desk);
    let said: Vec<_> = listing.projects.iter().map(|p| (p.path.is_some(), p.auto_start)).collect();
    assert_eq!(said, [(false, None), (true, Some(true))]);
}
