//! The queue at work (factory.md sections 12.4 to 12.7): the order, one at a time, a restart at every place, the seal, the limit, the caps,
//! the pause of the kill switch, no timer without work, and a Go that waits for a free run.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use kagent_core::workflow::EngineConfig;
use serde_json::json;

use super::doors::STOPPED;
use super::go::{Caller, STALE};
use super::pump::{nap, ONE_AT_A_TIME, PAUSED};
use super::queue::{ItemState, Queue, REFUSED};
use super::tests::{line, Rig};
use super::tests_auto::{backlog, drag, items, queue_rig, KEY};
use super::{Desk, Phase, RESTARTED};
use crate::tickets::{By, Kind, Mover, Priority, State, Update};

/// The same data in a daemon that starts again: `recover`, then the queue, as `boot/agent.rs` does.
pub(super) async fn restarted(r: &Rig) -> Arc<Desk> {
    let desk = Desk::new(r.tickets.clone(), r.agent.clone(), r.settings.clone(), r.dir.path().join("data/desk"));
    desk.recover().await;
    desk.open_queue(KEY.to_vec());
    desk
}

pub(super) fn file(r: &Rig) -> std::path::PathBuf {
    r.dir.path().join("data/desk/queue.json")
}

/// The tool waits until `release`.
pub(super) fn slow(r: &Rig) {
    r.tool(&format!("while [ ! -e $OUT/release ]; do sleep 0.05; done\n{}", line(json!({"k": "final", "ok": true, "text": "## Plan\n1. Go."}))));
}

/// What a daemon that ended in the middle of the plan left: `planning` with a run nobody knows.
fn cut_off(desk: &Desk, key: &str, round: u32) {
    let mut e = desk.entry(key);
    (e.phase, e.round) = (Phase::Planning, round);
    (e.plan_run, e.plan_session) = (Some("gone-run".into()), Some("gone-session".into()));
    desk.files.save(&e).unwrap();
}

#[tokio::test]
async fn three_moves_are_planned_one_after_another_urgent_first() {
    let r = queue_rig().await;
    let (a, b, c) = (backlog(&r, "one", Priority::Medium), backlog(&r, "two", Priority::Low), backlog(&r, "three", Priority::Urgent));
    for t in [&a, &b, &c] {
        drag(&r, &t.key, "todo");
    }
    slow(&r);
    r.desk.pass(Utc::now()).await;
    r.phase(&c.key, Phase::Planning).await;
    // Another look while it runs starts nothing.
    assert_eq!(r.desk.pass(Utc::now()).await, None);
    assert_eq!(items(&r).iter().filter(|i| i.state == ItemState::Started).count(), 1);
    for t in [&a, &b] {
        assert_eq!(r.notes(&t.key).iter().filter(|n| *n == ONE_AT_A_TIME).count(), 1, "said once: {:?}", r.notes(&t.key));
    }
    std::fs::write(r.out("release"), "").unwrap();
    r.phase(&c.key, Phase::Planned).await;
    for t in [&a, &b] {
        assert_eq!(r.desk.entry(&t.key).round, 0, "{} waits for its turn", t.key);
        r.desk.pass(Utc::now()).await;
        r.phase(&t.key, Phase::Planned).await;
    }
    r.desk.pass(Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().len() == 3);
}

#[tokio::test]
async fn the_task_of_the_queue_starts_the_next_by_itself() {
    let r = queue_rig().await;
    r.desk.run_queue();
    let (a, b) = (backlog(&r, "one", Priority::Medium), backlog(&r, "two", Priority::Medium));
    drag(&r, &a.key, "todo");
    drag(&r, &b.key, "todo");
    r.phase(&a.key, Phase::Planned).await;
    r.phase(&b.key, Phase::Planned).await;
    assert_eq!(r.starts().len(), 2);
}

#[tokio::test]
async fn a_restart_between_the_move_and_the_start_starts_it_once() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    let desk = restarted(&r).await;
    desk.pass(Utc::now()).await;
    r.phase(&t.key, Phase::Planned).await;
    let again = restarted(&r).await;
    again.pass(Utc::now()).await;
    again.pass(Utc::now()).await;
    assert!(again.queue.get().unwrap().is_empty() && r.starts().len() == 1);
}

#[tokio::test]
async fn a_plan_a_restart_cut_off_is_tried_once_more_and_not_a_third_time() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    r.desk.queue.get().unwrap().edit(&t.key, |i| (i.state, i.tries) = (ItemState::Started, 1));
    cut_off(&r.desk, &t.key, 1);
    let desk = restarted(&r).await;
    assert_eq!(desk.entry(&t.key).reason, RESTARTED);
    slow(&r);
    desk.pass(Utc::now()).await;
    let i = desk.queue.get().unwrap().get().items.remove(0);
    assert_eq!((i.state, i.tries, desk.entry(&t.key).round), (ItemState::Started, 2, 2), "the one more try");
    // Cut off again: it ends there.
    cut_off(&desk, &t.key, 2);
    let desk = restarted(&r).await;
    desk.pass(Utc::now()).await;
    assert!(desk.queue.get().unwrap().is_empty());
    assert_eq!(desk.entry(&t.key).phase, Phase::Failed);
    std::fs::write(r.out("release"), "").unwrap();
}

#[tokio::test]
async fn a_plan_that_cannot_start_is_tried_twice_with_a_minute_between() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    r.settings.write().unwrap().patch(json!({"coders": {"claudeBinary": r.dir.path().join("gone").display().to_string()}})).unwrap();
    let now = Utc::now();
    assert_eq!(r.desk.pass(now).await, Some(now + chrono::Duration::seconds(60)));
    let i = items(&r).remove(0);
    assert_eq!((i.state, i.tries), (ItemState::Queued, 1));
    r.desk.pass(now + chrono::Duration::seconds(10)).await;
    assert_eq!(items(&r)[0].tries, 1, "not before its minute");
    assert_eq!(r.desk.pass(now + chrono::Duration::seconds(61)).await, None, "that was the last: no timer is left");
    assert!(items(&r).is_empty());
    assert_eq!(r.desk.entry(&t.key).phase, Phase::Failed);
}

#[tokio::test]
async fn a_record_somebody_else_wrote_starts_nothing_and_pauses_the_queue() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    r.tickets.update(&t.key, Update { state: Some(State::Todo), ..Default::default() }, By::Agent).unwrap();
    assert!(items(&r).is_empty());
    // A sealed queue with another ticket's record; then the file is edited to name this one.
    let other = backlog(&r, "two", Priority::Medium);
    drag(&r, &other.key, "todo");
    let sealed = std::fs::read_to_string(file(&r)).unwrap();
    assert!(sealed.contains("owner_window"));
    let forged = [sealed.replace(&other.key, &t.key), sealed.replace("owner_window", "other"), sealed.replace("\"seal\": \"", "\"seal\": \"0"), "{}".into(), "not json".into()];
    for text in forged {
        std::fs::write(file(&r), &text).unwrap();
        let desk = restarted(&r).await;
        desk.pass(Utc::now()).await;
        let d = desk.queue.get().unwrap().get();
        assert!(d.paused && d.items.is_empty() && d.why == REFUSED, "{text}: {d:?}");
        assert!(file(&r).with_extension("json.refused").exists());
    }
    // Even a sealed record of another mover starts nothing.
    let desk = restarted(&r).await;
    desk.resume_queue();
    desk.press_start(&other.key).await.unwrap();
    desk.queue.get().unwrap().edit(&other.key, |i| i.mover = Mover::Other);
    desk.pass(Utc::now()).await;
    assert!(desk.queue.get().unwrap().is_empty() && r.starts().is_empty());
}

#[tokio::test]
async fn the_seal_is_of_the_key_and_the_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    assert_eq!(std::fs::metadata(file(&r)).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(Queue::open(file(&r), KEY.to_vec()).get().items.len(), 1);
    assert!(Queue::open(file(&r), vec![8; 32]).get().items.is_empty(), "another key's seal");
}

#[tokio::test]
async fn a_known_limit_holds_until_its_reset_and_then_it_starts() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    let now = Utc::now();
    r.desk.limit_seen("usage limit reached", now);
    let until = r.desk.pass(now).await.unwrap();
    assert_eq!(until, now + chrono::Duration::hours(5));
    assert!(r.starts().is_empty());
    assert!(r.notes(&t.key).last().unwrap().starts_with("Waits: Claude Code's usage limit was reached"), "{:?}", r.notes(&t.key));
    r.desk.pass(until + chrono::Duration::seconds(1)).await;
    r.phase(&t.key, Phase::Planned).await;
}

#[tokio::test]
async fn the_days_cap_holds_until_the_next_day() {
    let r = queue_rig().await;
    r.settings.write().unwrap().patch(json!({"desk": {"plansPerDay": 1}})).unwrap();
    let (a, b) = (backlog(&r, "one", Priority::Medium), backlog(&r, "two", Priority::Medium));
    drag(&r, &a.key, "todo");
    drag(&r, &b.key, "todo");
    r.desk.pass(Utc::now()).await;
    r.phase(&a.key, Phase::Planned).await;
    let now = Utc::now();
    let next = r.desk.pass(now).await.unwrap();
    assert!(next > now && next <= now + chrono::Duration::hours(26), "{next}");
    assert!(r.notes(&b.key).last().unwrap().contains("the most desk.plansPerDay allows"));
    assert_eq!(r.starts().len(), 1);
}

#[tokio::test]
async fn a_ticket_that_leaves_todo_leaves_the_queue_and_a_deleted_one_too() {
    let r = queue_rig().await;
    let (a, b) = (backlog(&r, "one", Priority::Medium), backlog(&r, "two", Priority::Medium));
    drag(&r, &a.key, "todo");
    drag(&r, &b.key, "todo");
    // Whoever takes it out: only the way in is the owner's.
    r.tickets.update(&a.key, Update { state: Some(State::Backlog), ..Default::default() }, By::Agent).unwrap();
    assert_eq!(items(&r).iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), [b.key.as_str()]);
    // Back by the agent: it is in todo again and has no record.
    r.tickets.update(&a.key, Update { state: Some(State::Todo), ..Default::default() }, By::Agent).unwrap();
    r.tickets.delete(&b.key).unwrap();
    r.desk.pass(Utc::now()).await;
    assert!(items(&r).is_empty() && r.starts().is_empty());
}

#[tokio::test]
async fn an_empty_queue_has_no_timer_and_wakes_nobody() {
    let r = queue_rig().await;
    assert_eq!(r.desk.pass(Utc::now()).await, None);
    assert_eq!(nap(None, Utc::now()), None);
    assert!(nap(Some(Utc::now() + chrono::Duration::days(1)), Utc::now()).unwrap() <= Duration::from_secs(300));
    r.desk.wake();
    let rung = tokio::time::timeout(Duration::from_millis(50), r.desk.bell.notified()).await;
    assert!(rung.is_err(), "a run that ends does not wake an empty queue");
    assert!(!file(&r).exists(), "and nothing is written");
}

#[tokio::test]
async fn the_kill_switch_pauses_the_queue_over_a_restart_until_resume() {
    let r = queue_rig().await;
    let desk = Arc::downgrade(&r.desk);
    r.agent.set_on_stop_all(Arc::new(move || desk.upgrade().unwrap().pause_queue(STOPPED)));
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    r.agent.stop_all().await;
    assert_eq!(r.desk.pass(Utc::now()).await, None);
    let desk = restarted(&r).await;
    assert_eq!(desk.pass(Utc::now()).await, None);
    assert_eq!((desk.queue_view()["paused"].clone(), desk.queue_view()["why"].clone()), (json!(true), json!(STOPPED)));
    assert!(r.starts().is_empty());
    assert_eq!(r.notes(&t.key).last().unwrap(), PAUSED);
    desk.resume_queue();
    desk.pass(Utc::now()).await;
    r.phase(&t.key, Phase::Planned).await;
}

#[tokio::test]
async fn a_go_while_the_most_runs_are_active_waits_and_starts_when_one_ends() {
    let (r, engine) = super::tests_go::build_rig_engine().await;
    r.desk.open_queue(KEY.to_vec());
    let tickets = [r.create(Kind::Project, None), r.create(Kind::Project, None), r.create(Kind::Project, None)];
    let mut hashes = Vec::new();
    for t in &tickets {
        hashes.push(r.phase(&t.key, Phase::Planned).await.plan_hash.unwrap());
    }
    engine.set_config(EngineConfig { max_runs: 1, ..engine.config() });
    slow(&r);
    let [a, b, c] = &tickets;
    let first = r.desk.go(&a.key, &hashes[0], Caller::OwnerWindow).await.unwrap();
    assert!(!first.go_waits && first.build_run.is_some());
    for (t, hash) in [(b, &hashes[1]), (c, &hashes[2])] {
        let v = r.desk.go(&t.key, hash, Caller::OwnerWindow).await.unwrap();
        assert!(v.go_waits && v.phase == Phase::Planned && v.build_run.is_none() && !v.stale, "{v:?}");
        assert!(r.notes(&t.key).last().unwrap().starts_with("Your Go waits: "), "{:?}", r.notes(&t.key));
    }
    r.desk.pass(Utc::now()).await;
    assert!(r.desk.view(&b.key).unwrap().go_waits, "still full");
    // The second ticket changes meanwhile: its Go was for the old one.
    r.tickets.update(&b.key, Update { description: Some("something else".into()), ..Default::default() }, By::Agent).unwrap();
    engine.stop_run(first.build_run.as_deref().unwrap()).await.unwrap();
    r.desk.pass(Utc::now()).await;
    let (vb, vc) = (r.desk.view(&b.key).unwrap(), r.desk.view(&c.key).unwrap());
    assert!(!vb.go_waits && vb.build_run.is_none(), "{vb:?}");
    assert!(r.notes(&b.key).iter().any(|n| n.starts_with("Your Go was not carried out: ") && n.contains(STALE.trim_end_matches('.'))), "{:?}", r.notes(&b.key));
    assert!(!vc.go_waits && vc.phase == Phase::Building, "{vc:?}");
    std::fs::write(r.out("release"), "").unwrap();
    engine.stop_run(vc.build_run.as_deref().unwrap()).await.unwrap();
}

#[tokio::test]
async fn a_go_is_refused_as_before_while_the_queue_is_paused() {
    let (r, engine) = super::tests_go::build_rig_engine().await;
    r.desk.open_queue(KEY.to_vec());
    let t = r.create(Kind::Project, None);
    let hash = r.phase(&t.key, Phase::Planned).await.plan_hash.unwrap();
    engine.set_config(EngineConfig { max_runs: 0, ..engine.config() });
    r.desk.pause_queue(STOPPED);
    assert!(matches!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap_err(), super::DeskError::Conflict(_)));
    assert!(!r.desk.view(&t.key).unwrap().go_waits);
}

#[tokio::test]
async fn a_go_that_waits_ends_when_the_ticket_is_put_away() {
    let (r, engine) = super::tests_go::build_rig_engine().await;
    r.desk.open_queue(KEY.to_vec());
    let tickets = [r.create(Kind::Project, None), r.create(Kind::Project, None), r.create(Kind::Project, None)];
    let mut hashes = Vec::new();
    for t in &tickets {
        hashes.push(r.phase(&t.key, Phase::Planned).await.plan_hash.unwrap());
    }
    engine.set_config(EngineConfig { max_runs: 1, ..engine.config() });
    slow(&r);
    let first = r.desk.go(&tickets[0].key, &hashes[0], Caller::OwnerWindow).await.unwrap();
    for (n, state) in [(1, "dropped"), (2, "backlog")] {
        let key = &tickets[n].key;
        assert!(r.desk.go(key, &hashes[n], Caller::OwnerWindow).await.unwrap().go_waits);
        drag(&r, key, state);
        assert!(!r.desk.view(key).unwrap().go_waits, "{state}: the Go is gone at once");
        assert!(r.notes(key).last().unwrap().starts_with("Your Go does not wait any more: the ticket is in "), "{:?}", r.notes(key));
    }
    // One that is still in the file (a crash between the ticket's file and the queue's) is looked at again.
    let key = &tickets[1].key;
    r.desk.queue.get().unwrap().put_go(super::queue::WaitingGo { key: key.clone(), plan_hash: hashes[1].clone(), caller: Caller::OwnerWindow, build: None, at: Utc::now() });
    engine.stop_run(first.build_run.as_deref().unwrap()).await.unwrap();
    r.desk.pass(Utc::now()).await;
    for t in &tickets[1..] {
        let v = r.desk.view(&t.key).unwrap();
        assert!(v.build_run.is_none() && !v.go_waits && v.reason.is_empty(), "{v:?}");
    }
    assert_eq!(engine.list(None).len(), 1, "nothing was built after the first");
    std::fs::write(r.out("release"), "").unwrap();
}

fn phone() -> Option<kagent_core::audit::remote::RemoteOrigin> {
    Some(kagent_core::audit::remote::RemoteOrigin { device: "d_1".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() })
}

/// remote.md section 9.2: Start needs a Step-up from a phone, so neither its drag nor its new ticket may leave a record; nor may it say
/// that a page's text is the owner's.
#[tokio::test]
async fn a_move_from_a_phone_leaves_no_record_and_does_not_take_the_mark_away() {
    use crate::tickets::http::{change, create};
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    kagent_core::audit::remote::scope(phone(), async {
        assert_eq!(change(&r.tickets, &t.key, &json!({"state": "todo"})).unwrap().state, State::Todo, "the ticket itself moves");
        assert!(items(&r).is_empty(), "nothing waits to start");
        create(&r.tickets, &json!({"title": "two", "kind": "project", "project": r.project, "doneWhen": ["tests pass"], "state": "todo"})).await.unwrap();
        assert!(items(&r).is_empty());
        assert!(change(&r.tickets, &t.key, &json!({"textIsMine": true})).is_err());
    })
    .await;
    // The same move in the window starts it.
    drag(&r, &t.key, "backlog");
    drag(&r, &t.key, "todo");
    assert_eq!(items(&r).len(), 1);
}

#[tokio::test]
async fn a_go_from_a_phone_does_not_wait_for_a_free_run() {
    let (r, engine) = super::tests_go::build_rig_engine().await;
    r.desk.open_queue(KEY.to_vec());
    let t = r.create(Kind::Project, None);
    let hash = r.phase(&t.key, Phase::Planned).await.plan_hash.unwrap();
    engine.set_config(EngineConfig { max_runs: 0, ..engine.config() });
    let said = kagent_core::audit::remote::scope(phone(), r.desk.go(&t.key, &hash, Caller::OwnerWindow)).await;
    assert!(matches!(said.unwrap_err(), super::DeskError::Conflict(_)));
    assert!(!r.desk.view(&t.key).unwrap().go_waits);
    assert!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap().go_waits, "in the window it waits");
}
