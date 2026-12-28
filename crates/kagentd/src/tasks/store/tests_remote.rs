//! A task a Paired device ran by hand (remote.md section 10.2): its run is that device's, the task and its schedule never are.

use super::tests::{ids, input, minutes, now, rig};
use super::*;

fn phone(id: &str) -> RemoteOrigin {
    RemoteOrigin { device: id.into(), name: "Pixel".into(), ..Default::default() }
}

async fn asks(store: &TaskStore, by: &RemoteOrigin, id: &str) -> Result<(), TaskError> {
    remote::scope(Some(by.clone()), async { store.request_run(id) }).await
}

fn todo(store: &TaskStore, what: &str) -> String {
    store.add(input(json!({"what": what, "kind": "agent"})), now()).unwrap().id
}

#[tokio::test]
async fn a_run_by_hand_is_the_devices_and_only_that_run_is_stopped() {
    let r = rig();
    let (a, b) = (phone("d_a"), phone("d_b"));
    let (of_a, of_b, own, waits) = (todo(&r.store, "one"), todo(&r.store, "two"), todo(&r.store, "three"), todo(&r.store, "four"));
    asks(&r.store, &a, &of_a).await.unwrap();
    asks(&r.store, &b, &of_b).await.unwrap();
    r.store.request_run(&own).unwrap();
    assert_eq!(r.store.claim(now(), 8).len(), 3);
    asks(&r.store, &a, &waits).await.unwrap();
    assert_eq!((r.store.started_by(&of_a), r.store.started_by(&own)), (Some(a.clone()), None));

    let stops = r.store.runs_started_by(&|by| by.is_some_and(|by| by.device == "d_a"));
    assert_eq!(stops.len(), 1, "the one that runs");
    stops.iter().for_each(CancellationToken::cancel);
    let token = |id: &str| r.store.cancel_token(id);
    assert!(token(&of_a).is_cancelled() && !token(&of_b).is_cancelled() && !token(&own).is_cancelled());
    assert!(r.store.claim(now(), 8).is_empty(), "what it asked for and had not begun never begins");
    assert!(r.store.get(&waits).is_some(), "the task stays");
    assert!(r.store.runs_started_by(&|by| by.is_some_and(|by| by.device == "d_a")).is_empty(), "and none is counted twice");
}

#[tokio::test]
async fn a_device_that_is_out_runs_no_task_and_a_run_that_was_due_or_asked_for_at_the_window_is_not_its_own() {
    let r = rig();
    let a = phone("d_a");
    let every = |by: Option<&RemoteOrigin>| by.is_some();
    // Asked for at the window too, before and after the phone.
    for window_first in [true, false] {
        let id = todo(&r.store, "both");
        for from_window in [window_first, !window_first] {
            if from_window { r.store.request_run(&id).unwrap() } else { asks(&r.store, &a, &id).await.unwrap() }
        }
        assert!(r.store.runs_started_by(&every).is_empty());
        assert_eq!(ids(&r.store.claim(now(), 8)), [id.as_str()], "the window's wish stays");
        assert_eq!(r.store.started_by(&id), None);
    }
    // Due by its schedule at the same moment.
    let daily = r.store.add(input(json!({"what": "ping", "kind": "remind", "schedule": "daily 10:00"})), minutes(-60)).unwrap().id;
    asks(&r.store, &a, &daily).await.unwrap();
    assert_eq!(ids(&r.store.claim(now(), 8)), [daily.as_str()]);
    assert_eq!(r.store.started_by(&daily), None);

    let id = todo(&r.store, "late");
    a.stay.end();
    assert_eq!(asks(&r.store, &a, &id).await.unwrap_err(), TaskError::Busy(remote::REVOKED.into()));
    assert!(r.store.claim(now(), 8).is_empty());
}
