//! The plans a Paired device started (remote.md section 10.2): by a ticket it made ready, by an edit of a planned ticket, by "work on your
//! todo", by its signed Start, which the queue carries out later. Each starts in a task of its own and is the device's all the same.

use std::time::{Duration, Instant};

use kagent_core::agent::behind::StoppedWork;
use kagent_core::audit::remote::{scope, RemoteOrigin, Stay, REVOKED};
use serde_json::json;

use super::store::Phase;
use super::queue::ItemState;
use super::tests::{rig, Rig};
use super::tests_auto::{backlog, drag, items, queue_rig};
use super::tests_queue::{file, restarted, slow};
use crate::tickets::{By, Kind, Priority, Update};

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), ..Default::default() }
}

/// The run that goes on is of the phone: it is stopped for the phone, and for nobody else.
async fn is_the_phones(r: &Rig, starts: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while r.starts().len() < starts {
        assert!(Instant::now() < end, "the plan was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_b")).await, StoppedWork::default());
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_a")).await, StoppedWork { turns: 0, runs: 1 });
}

#[tokio::test]
async fn a_plan_is_of_the_phone_that_made_the_ticket_ready_or_changed_it() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"issues": {"onChange": "do"}})).unwrap();
    let own = r.create(Kind::Project, None);
    r.phase(&own.key, Phase::Planned).await;

    r.tool("exec sleep 60\n");
    let t = scope(Some(phone()), async { r.create(Kind::Project, None) }).await;
    is_the_phones(&r, 2).await;
    r.phase(&t.key, Phase::Failed).await;

    scope(Some(phone()), async { r.tickets.update(&own.key, Update { description: Some("something quite different".into()), ..Default::default() }, By::Owner) }).await.unwrap();
    is_the_phones(&r, 3).await;

    let gone = phone();
    gone.stay.end();
    scope(Some(gone), async { r.create(Kind::Project, None) }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.starts().len(), 3, "a phone that is out starts none");
}

/// A ticket in todo that the phone pressed Start on; nothing looked at the queue yet.
async fn started_by_the_phone(r: &Rig, title: &str, by: RemoteOrigin) -> String {
    let t = backlog(r, title, Priority::Medium);
    scope(Some(by.clone()), async { drag(r, &t.key, "todo") }).await;
    assert!(!items(r).iter().any(|i| i.key == t.key), "a drag of a phone leaves no record");
    scope(Some(by), r.desk.press_start(&t.key)).await.unwrap();
    t.key
}

fn withdraw(r: &Rig) {
    r.desk.withdraw_started_by(&|by| by.is_some_and(|by| by.device == "d_a"));
}

#[tokio::test]
async fn a_plan_the_queue_starts_for_a_phones_start_is_the_phones() {
    let r = queue_rig().await;
    r.desk.adopt(|_| None);
    let key = started_by_the_phone(&r, "one", phone()).await;
    assert_eq!(items(&r)[0].started_by, Some(phone()));
    slow(&r);
    // The queue has a task of its own, with nobody behind it.
    r.desk.pass(chrono::Utc::now()).await;
    r.phase(&key, Phase::Planning).await;
    withdraw(&r);
    is_the_phones(&r, 1).await;
    r.phase(&key, Phase::Failed).await;
    r.desk.pass(chrono::Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().len() == 1, "and it is not tried again");
}

#[tokio::test]
async fn what_waits_of_a_phone_goes_with_it_and_the_windows_stays() {
    let r = queue_rig().await;
    r.desk.adopt(|_| None);
    let of_phone = started_by_the_phone(&r, "one", phone()).await;
    let own = backlog(&r, "two", Priority::Medium);
    drag(&r, &own.key, "todo");
    // The phone's Start on what the owner queued himself changes nothing, and his on the phone's makes it his.
    scope(Some(phone()), r.desk.press_start(&own.key)).await.unwrap();
    let both = started_by_the_phone(&r, "three", phone()).await;
    r.desk.press_start(&both).await.unwrap();
    withdraw(&r);
    let left: Vec<String> = items(&r).into_iter().map(|i| i.key).collect();
    assert_eq!(left, [own.key, both]);
    assert!(r.notes(&of_phone).last().unwrap().contains(REVOKED), "{:?}", r.notes(&of_phone));

    // A phone that went out in the middle of its request leaves nothing.
    let gone = phone();
    gone.stay.end();
    assert!(scope(Some(gone), r.desk.press_start(&of_phone)).await.is_err());
    assert_eq!(items(&r).len(), 2);
}

#[tokio::test]
async fn after_a_restart_a_phones_record_waits_until_it_is_known_and_goes_when_it_is_out() {
    let r = queue_rig().await;
    let key = started_by_the_phone(&r, "one", phone()).await;
    assert!(std::fs::read_to_string(file(&r)).unwrap().contains("\"startedBy\""));

    let desk = restarted(&r).await;
    let state = || desk.queue.get().unwrap().get().items.first().map(|i| i.state);
    assert_eq!(desk.pass(chrono::Utc::now()).await, None);
    assert_eq!((state(), r.starts().len()), (Some(ItemState::Queued), 0), "nobody knows yet whether the phone is paired");
    let stay = Stay::default();
    desk.adopt(|device| (device == "d_a").then(|| stay.clone()));
    assert_eq!(state(), Some(ItemState::Queued));
    stay.end();
    assert!(desk.queue.get().unwrap().get().items[0].started_by.as_ref().unwrap().stay.is_over(), "the stay it has now");

    let desk = restarted(&r).await;
    desk.adopt(|_| None);
    desk.pass(chrono::Utc::now()).await;
    assert!(desk.queue.get().unwrap().is_empty() && r.starts().is_empty(), "revoked while the daemon was down");
    assert!(r.notes(&key).last().unwrap().contains(REVOKED));

    // The window's record is as it was: no device in the file, so the seal of an older one holds.
    withdraw(&r);
    let own = backlog(&r, "two", Priority::Medium);
    drag(&r, &own.key, "todo");
    assert!(!std::fs::read_to_string(file(&r)).unwrap().contains("startedBy"));
}
