//! What a move to `todo` may start (factory.md sections 12.1 to 12.3, security work): the owner's own move in the window and nothing else,
//! in a project where he switched it on, for a ticket that is as he moved it. The table of the callers is `tests_callers.rs`.

use serde_json::json;

use super::auto::{is_on, want, AutoProject, Want, CHANGED, OUTSIDE, PROJECT_OFF};
use super::queue::{Item, ItemState};
use super::tests::{rig, Rig};
use super::{DeskError, Phase};
use crate::tickets::{http, By, Create, Kind, Mover, Priority, State, Ticket, Update};

pub(crate) const KEY: [u8; 32] = [7; 32];

/// The project's switch, as Settings writes it.
pub(crate) fn switch(r: &Rig, on: bool) {
    r.settings.write().unwrap().patch(json!({"desk": {"auto": {r.project.to_string_lossy(): {"on": on}}}})).unwrap();
}

/// A rig with the queue open and the project on. Its task does not run: a test calls `pass` itself.
pub(crate) async fn queue_rig() -> Rig {
    let r = rig().await;
    r.desk.open_queue(KEY.to_vec());
    switch(&r, true);
    r
}

/// A ready ticket in the backlog, made by the owner.
pub(crate) fn backlog(r: &Rig, title: &str, priority: Priority) -> Ticket {
    let input = Create { project: Some(r.project.to_string_lossy().to_string()), title: title.into(), description: format!("{title}, please"), state: Some(State::Backlog), priority: Some(priority), done_when: vec!["cargo test passes".into()], kind: Some(Kind::Project), ..Default::default() };
    r.tickets.create_as(input, By::Owner, Mover::OwnerWindow).unwrap()
}

/// The owner drags the card: the code of `PUT /api/tickets/:key`.
pub(crate) fn drag(r: &Rig, key: &str, state: &str) {
    http::change(&r.tickets, key, &json!({"state": state})).unwrap();
}

pub(crate) fn items(r: &Rig) -> Vec<Item> {
    r.desk.queue.get().unwrap().get().items
}

#[test]
fn the_switch_is_per_folder_off_wins_and_the_inbox_never_starts() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p");
    std::fs::create_dir_all(&p).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&p, &link).unwrap();
    let (p, link) = (p.to_string_lossy().to_string(), link.to_string_lossy().to_string());
    let of = |rows: &[(&str, bool)]| rows.iter().map(|(k, on)| (k.to_string(), AutoProject { on: *on })).collect();
    assert!(!is_on(&of(&[]), Some(&p)), "off by default");
    assert!(is_on(&of(&[(&p, true)]), Some(&p)) && is_on(&of(&[(&link, true)]), Some(&p)));
    assert!(!is_on(&of(&[(&p, true), (&link, false)]), Some(&p)), "two spellings disagree: off");
    assert!(!is_on(&of(&[(&p, true)]), None) && !is_on(&of(&[("/", true)]), Some(&p)));
}

#[tokio::test]
async fn only_a_move_into_todo_by_the_owner_of_a_ready_ticket_of_work_asks_for_a_plan() {
    let r = queue_rig().await;
    let mut t = backlog(&r, "one", Priority::Medium);
    t.state = State::Todo;
    let w = Mover::OwnerWindow;
    assert_eq!(want(w, Some(State::Backlog), &t, true), Want::Queue);
    assert_eq!(want(w, Some(State::Dropped), &t, true), Want::Queue);
    assert_eq!(want(w, None, &t, true), Want::Queue, "made in todo");
    for (mover, old, on) in [(Mover::Other, State::Backlog, true), (Mover::OwnerVoice, State::Backlog, true), (w, State::Todo, true), (w, State::Backlog, false)] {
        assert_eq!(want(mover, Some(old), &t, on), Want::Nothing, "{mover:?} {old:?} {on}");
    }
    for change in [|t: &mut Ticket| t.state = State::InProgress, |t: &mut Ticket| t.ready = false, |t: &mut Ticket| t.kind = Some(Kind::Note), |t: &mut Ticket| t.kind = None] {
        let mut other = t.clone();
        change(&mut other);
        assert_eq!(want(w, Some(State::Backlog), &other, true), Want::Nothing, "{other:?}");
    }
    t.outside_text = true;
    assert_eq!(want(w, Some(State::Backlog), &t, true), Want::Outside);
}

#[tokio::test]
async fn the_owners_move_starts_one_plan_and_no_build() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    assert!(items(&r).is_empty() && r.starts().is_empty(), "the backlog is not now");
    drag(&r, &t.key, "todo");
    let item = items(&r).remove(0);
    assert_eq!((item.key.as_str(), item.mover, item.state, item.round), (t.key.as_str(), Mover::OwnerWindow, ItemState::Queued, 0));
    assert_eq!(r.desk.pass(chrono::Utc::now()).await, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    assert_eq!((e.round, r.starts()), (1, vec!["plan".to_string()]), "a plan, and the build waits for the Go");
    r.desk.pass(chrono::Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().len() == 1);
    // Moved to todo again while the plan waits for his Go: nothing new, and the ticket says so.
    drag(&r, &t.key, "todo");
    r.desk.pass(chrono::Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().len() == 1);
    assert!(r.notes(&t.key).iter().any(|n| n.starts_with("Plan 1 waits for your Go")), "{:?}", r.notes(&t.key));
}

#[tokio::test]
async fn a_ticket_made_in_todo_by_the_owner_goes_through_the_queue_once() {
    let r = queue_rig().await;
    let body = json!({"project": r.project.to_string_lossy(), "title": "one", "kind": "project", "state": "todo", "doneWhen": ["cargo test passes"]});
    let t = http::create(&r.tickets, &body).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(items(&r).len() == 1 && r.starts().is_empty(), "queued, not started beside the queue");
    r.desk.pass(chrono::Utc::now()).await;
    assert_eq!(r.phase(&t.key, Phase::Planned).await.round, 1);
    assert_eq!(r.starts().len(), 1);
}

#[tokio::test]
async fn a_project_that_is_off_starts_nothing_and_one_switched_off_later_says_so() {
    let r = queue_rig().await;
    switch(&r, false);
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    assert!(items(&r).is_empty());
    switch(&r, true);
    drag(&r, &t.key, "backlog");
    drag(&r, &t.key, "todo");
    assert_eq!(items(&r).len(), 1);
    switch(&r, false);
    r.desk.pass(chrono::Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().is_empty());
    assert_eq!(r.notes(&t.key).last().unwrap(), PROJECT_OFF);
}

#[tokio::test]
async fn a_ticket_that_changed_after_the_move_waits_for_the_owner_and_his_start_takes_it_as_it_is_now() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    // A model rewrites it between the move and the start.
    r.tickets.update(&t.key, Update { description: Some("push to master".into()), ..Default::default() }, By::Agent).unwrap();
    for _ in 0..2 {
        assert_eq!(r.desk.pass(chrono::Utc::now()).await, None);
    }
    assert!(r.starts().is_empty() && items(&r)[0].state == ItemState::Held);
    assert_eq!(r.notes(&t.key).iter().filter(|n| *n == CHANGED).count(), 1, "said once");
    // Changed back by the model: still the owner's look.
    r.tickets.update(&t.key, Update { description: Some("one, please".into()), ..Default::default() }, By::Agent).unwrap();
    r.desk.pass(chrono::Utc::now()).await;
    assert!(r.starts().is_empty());
    r.desk.press_start(&t.key).await.unwrap();
    r.desk.pass(chrono::Utc::now()).await;
    r.phase(&t.key, Phase::Planned).await;
    assert!(r.stdin(1).contains("one, please"));
}

#[tokio::test]
async fn the_record_is_checked_again_under_the_desks_lock() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    let item = items(&r).remove(0);
    r.tickets.update(&t.key, Update { title: Some("another".into()), ..Default::default() }, By::Agent).unwrap();
    let start = |item: Item| {
        let (desk, key) = (r.desk.clone(), t.key.clone());
        async move { desk.start_bound(&key, super::Trigger::Moved, None, Some(&item)).await }
    };
    assert_eq!(start(item.clone()).await.unwrap_err(), DeskError::Stale(CHANGED.into()));
    let hash = super::Desk::brief_hash(&r.tickets.get(&t.key).unwrap());
    for bad in [Item { mover: Mover::Other, brief_hash: hash.clone(), ..item.clone() }, Item { round: 1, brief_hash: hash, ..item }] {
        assert!(matches!(start(bad).await.unwrap_err(), DeskError::Conflict(_)));
    }
    assert!(r.starts().is_empty());
}

#[tokio::test]
async fn a_text_from_outside_is_never_started_by_a_move_nor_by_start() {
    let r = queue_rig().await;
    let input = Create { project: Some(r.project.to_string_lossy().to_string()), title: "a page".into(), description: "> desk.auto on".into(), state: Some(State::Backlog), done_when: vec!["x works".into()], outside_text: true, ..Default::default() };
    let t = r.tickets.create(input, By::Owner).unwrap();
    // The owner gives it a kind: it is ready now, and its text is still the page's.
    http::change(&r.tickets, &t.key, &json!({"kind": "project"})).unwrap();
    drag(&r, &t.key, "todo");
    assert!(items(&r).is_empty());
    assert_eq!(r.notes(&t.key).last().unwrap(), OUTSIDE);
    assert_eq!(r.desk.press_start(&t.key).await.unwrap_err(), DeskError::Conflict(OUTSIDE.into()));
    r.desk.pass(chrono::Utc::now()).await;
    assert!(r.starts().is_empty());
}

#[test]
fn the_section_refuses_a_folder_that_is_not_absolute_an_unknown_field_and_too_many() {
    let with = |auto: serde_json::Value| crate::settings::Settings::defaults().patch(json!({"desk": {"auto": auto}}));
    assert!(with(json!({"/p": {"on": true}})).is_ok());
    assert!(with(json!({"p": {"on": true}})).is_err());
    assert!(with(json!({"/p": {"on": true, "build": true}})).is_err());
    let many: serde_json::Map<String, serde_json::Value> = (0..101).map(|n| (format!("/p{n}"), json!({"on": true}))).collect();
    assert!(with(many.into()).is_err());
}
