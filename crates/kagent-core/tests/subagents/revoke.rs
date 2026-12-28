//! Remote access (remote.md section 10.2): what a Paired device started carries the device, also when a turn is woken later, and is stopped
//! when the device is out. What others started goes on.

use std::sync::Arc;

use kagent_core::agent::behind::StoppedWork;
use kagent_core::agent::children::ChildStatus;
use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::Via;
use kagent_core::session::last_turn::{LastStatus, LastTurn};
use kagent_core::tools::background::TaskStatus;
use serde_json::json;
use tokio::sync::Notify;

use super::coder::{req, with_launcher};
use super::rig::*;

fn phone(id: &str) -> RemoteOrigin {
    RemoteOrigin { device: id.into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() }
}

/// The device is out: its stay ends, then its work is looked for.
async fn revoke(r: &Rig, phone: &RemoteOrigin) -> StoppedWork {
    phone.stay.end();
    r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == phone.device)).await
}

async fn send_as(r: &Rig, by: Option<&RemoteOrigin>, session: &str, text: &str) -> anyhow::Result<()> {
    scope(by.cloned(), async { r.agent.send(session, text.into(), Via::Text).await }).await.map(|_| ())
}

async fn last(r: &Rig, session: &str) -> LastTurn {
    r.store.meta(session).await.unwrap().last_turn.expect("a turn began")
}

fn started_by(turn: &LastTurn) -> Option<&str> {
    turn.started_by.as_ref().map(|by| by.device.as_str())
}

#[tokio::test]
async fn a_turn_and_the_subagent_it_started_stop_with_the_phone_and_the_rest_goes_on() {
    let release = Arc::new(Notify::new());
    let r = rig(&[("parent", vec![run("job-a"), hold(), gated(&release, "for the window")]), ("job-a", vec![hold()])], PermissionMode::Ask).await;
    let a = phone("d_a");
    send_as(&r, Some(&a), &r.session, "go").await.unwrap();
    let child = kids(&r, 1).await.remove(0);
    until(10, "both ask the model", || r.model.of("parent").len() == 2 && r.model.of("job-a").len() == 1).await;
    // The window's own turn, in another conversation.
    let other = r.store.create("w").await.unwrap().id;
    send_as(&r, None, &other, "mine").await.unwrap();
    until(10, "the window's turn asks", || r.model.of("parent").len() == 3).await;

    assert_eq!(revoke(&r, &phone("d_b")).await, StoppedWork::default(), "another phone started nothing");
    assert_eq!(revoke(&r, &a).await, StoppedWork { turns: 2, runs: 0 });
    wait_turns(&r, &r.session, 1).await;
    wait_status(&r, &child.id, ChildStatus::Cancelled).await;
    for session in [&r.session, &child.id] {
        let end = last(&r, session).await;
        assert_eq!((end.status, end.error.as_deref(), started_by(&end)), (LastStatus::Cancelled, Some(REVOKED), Some("d_a")));
    }
    assert_eq!(revoke(&r, &a).await, StoppedWork::default(), "nothing is counted twice");
    release.notify_one();
    wait_turns(&r, &other, 1).await;
    let end = last(&r, &other).await;
    assert_eq!((end.status, started_by(&end)), (LastStatus::Completed, None));
}

#[tokio::test]
async fn a_turn_woken_by_a_subagent_or_a_command_still_belongs_to_the_phone() {
    let release = Arc::new(Notify::new());
    let shell = call("shell", json!({"command": "sleep 0.2", "background": true}));
    let r = rig(&[("parent", vec![run("job-a"), say("started"), hold(), shell, say("started"), hold()]), ("job-a", vec![gated(&release, "found it")])], PermissionMode::Full).await;
    for (id, ended) in [("d_a", 2), ("d_b", 4)] {
        let by = phone(id);
        send_as(&r, Some(&by), &r.session, "go").await.unwrap();
        wait_turns(&r, &r.session, ended - 1).await;
        release.notify_one();
        // The turn the end wakes: nobody of the machine sent it.
        until(10, "the woken turn asks the model", || r.model.of("parent").len() == ended / 2 * 3).await;
        assert_eq!(started_by(&last(&r, &r.session).await), Some(id));
        assert_eq!(revoke(&r, &by).await, StoppedWork { turns: 1, runs: 0 });
        wait_turns(&r, &r.session, ended).await;
    }
}

#[tokio::test]
async fn a_command_in_the_background_stops_with_the_phone_that_started_it() {
    let sleep = || call("shell", json!({"command": "sleep 40", "background": true}));
    let r = rig(&[("parent", vec![sleep(), say("started"), sleep(), say("started")])], PermissionMode::Full).await;
    let a = phone("d_a");
    for (n, by) in [Some(&a), None].into_iter().enumerate() {
        send_as(&r, by, &r.session, "go").await.unwrap();
        wait_turns(&r, &r.session, n + 1).await;
    }
    a.stay.end();
    let of_a = |by: Option<&RemoteOrigin>| by == Some(&a);
    assert_eq!((r.background.stop_started_by(&of_a), r.background.running()), (1, 1));
    // One that is started as the phone goes out does not stay either.
    let late = scope(Some(a.clone()), r.background.start(&r.session, "sleep 40", None)).await;
    assert_eq!((late, r.background.running()), (Err(REVOKED.to_string()), 1));
    let killed = r.background.list(&r.session).iter().filter(|t| serde_json::to_value(t).unwrap()["status"] == json!(TaskStatus::Killed)).count();
    assert_eq!((killed, r.background.stop_all()), (2, 1));
}

#[tokio::test]
async fn a_message_of_the_phone_that_waits_is_taken_out_and_the_window_s_turn_goes_on() {
    let release = Arc::new(Notify::new());
    let r = rig(&[("parent", vec![gated(&release, "done")])], PermissionMode::Ask).await;
    let a = phone("d_a");
    send_as(&r, None, &r.session, "mine").await.unwrap();
    until(10, "the turn asks", || r.model.of("parent").len() == 1).await;
    send_as(&r, Some(&a), &r.session, "from the phone").await.unwrap();
    assert_eq!(revoke(&r, &a).await, StoppedWork::default(), "it only wrote into the turn");
    assert_eq!(send_as(&r, Some(&a), &r.session, "too late").await.unwrap_err().to_string(), REVOKED);
    release.notify_one();
    wait_turns(&r, &r.session, 1).await;
    assert!(r.agent.wait_idle(&r.session).await.error.is_none());
    assert_eq!(last(&r, &r.session).await.status, LastStatus::Completed);
    let said: Vec<String> = messages(&r, &r.session).await.into_iter().map(|m| m.content).collect();
    assert_eq!(said, ["mine", "done"], "and starts no turn of its own");
    assert_eq!(send_as(&r, Some(&a), &r.session, "too late").await.unwrap_err().to_string(), REVOKED, "nor in an idle conversation");
}

#[tokio::test]
async fn a_coder_run_of_the_phone_is_killed_and_its_waiting_one_never_starts() {
    let (r, fake) = with_launcher(&[("parent", vec![])]).await;
    r.agent.set_max_concurrent_children(1).await;
    let a = phone("d_a");
    let start = |by: Option<RemoteOrigin>, title: &'static str| scope(by, r.agent.start_coder(req(&r.session, title)));
    let first = start(Some(a.clone()), "job-a").await.unwrap();
    let second = start(Some(a.clone()), "job-b").await.unwrap();
    let mine = start(None, "job-w").await.unwrap();
    assert_eq!(revoke(&r, &a).await, StoppedWork { turns: 0, runs: 1 });
    for id in [&first.id, &second.id] {
        wait_status(&r, id, ChildStatus::Cancelled).await;
    }
    assert_eq!(*fake.stopped.lock().unwrap(), [first.id]);
    wait_status(&r, &mine.id, ChildStatus::Running).await;
    let late = start(Some(a), "job-c").await.unwrap();
    r.agent.cancel_child(&r.session, &mine.id).await.unwrap();
    wait_status(&r, &late.id, ChildStatus::Failed).await;
    let started: Vec<String> = fake.started.lock().unwrap().iter().map(|j| j.title.clone()).collect();
    assert_eq!(started, ["job-a", "job-w"], "no program for a phone that is out");
}
