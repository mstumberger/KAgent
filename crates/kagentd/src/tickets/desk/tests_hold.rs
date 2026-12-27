//! What holds the queue (factory.md sections 12.4 to 12.6, security work): its file gone or put back from an older copy, a pause that
//! cannot be written, the end of a hold and the hold of before part 3.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use chrono::{Duration, Utc};
use kagent_core::protocol::AgentEvent;
use serde_json::json;

use super::doors::STOPPED;
use super::tests::Rig;
use super::tests_auto::{backlog, drag, items, queue_rig};
use super::tests_queue::{file, restarted, slow};
use super::Phase;
use crate::tickets::Priority;

/// The daemon starts again: the queue is empty, paused, and says why; nothing starts.
async fn refused(r: &Rig, what: &str) {
    let desk = restarted(r).await;
    desk.pass(Utc::now()).await;
    let v = desk.queue_view();
    assert_eq!((v["paused"].clone(), v["items"].clone()), (json!(true), json!([])), "{what}: {v}");
    assert!(!v["why"].as_str().unwrap().is_empty() && r.starts().is_empty(), "{what}: {v}");
}

#[tokio::test]
async fn a_queue_file_that_is_gone_comes_up_paused() {
    let r = queue_rig().await;
    r.desk.pause_queue(STOPPED);
    std::fs::remove_file(file(&r)).unwrap();
    refused(&r, "deleted while paused").await;
    // The refusal is a pause like any other: it holds over the next restart too.
    refused(&r, "the start after").await;
}

#[tokio::test]
async fn an_older_sealed_copy_is_refused_and_a_newer_one_is_not() {
    let r = queue_rig().await;
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    let older = std::fs::read(file(&r)).unwrap();
    let seen = file(&r).with_file_name("queue.seen");
    let seen_then = std::fs::read(&seen);
    r.desk.pause_queue(STOPPED);
    let newer = std::fs::read(file(&r)).unwrap();
    std::fs::write(file(&r), &older).unwrap();
    refused(&r, "the copy of before the pause").await;
    // A daemon that ended between its two files: the queue is one write ahead of what was seen, and is good.
    std::fs::write(file(&r), &newer).unwrap();
    std::fs::write(&seen, seen_then.unwrap()).unwrap();
    let desk = restarted(&r).await;
    assert_eq!((desk.queue_view()["why"].clone(), desk.queue_view()["items"][0]["key"].clone()), (json!(STOPPED), json!(t.key)));
    // What was seen, edited or gone, proves nothing: paused.
    std::fs::write(&seen, "{}").unwrap();
    refused(&r, "an edited record of what was seen").await;
    std::fs::write(file(&r), &older).unwrap();
    std::fs::remove_file(&seen).unwrap();
    refused(&r, "no record of what was seen").await;
}

#[tokio::test]
async fn a_pause_that_cannot_be_written_holds_is_told_and_is_written_later() {
    let r = queue_rig().await;
    let desk = Arc::downgrade(&r.desk);
    r.agent.set_on_stop_all(Arc::new(move || {
        desk.upgrade().unwrap().pause_queue(STOPPED);
    }));
    let (a, b) = (backlog(&r, "one", Priority::Medium), backlog(&r, "two", Priority::Medium));
    drag(&r, &a.key, "todo");
    let mut events = r.events.subscribe();
    let dir = r.dir.path().join("data/desk");
    let mode = |m: u32| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap(); // not a program
    mode(0o500);
    r.agent.stop_all().await;
    let v = r.desk.queue_view();
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, AgentEvent::Notice { level, text, .. } if level == "error" && text.contains("not on disk")));
    r.desk.pass(Utc::now()).await;
    mode(0o700);
    assert_eq!(v["paused"], json!(true), "it holds in memory");
    assert!(v["unsaved"].as_str().is_some_and(|w| !w.is_empty()), "{v}");
    assert!(told, "the owner gets a notice");
    assert!(r.starts().is_empty());
    // The next change writes it, whatever that change is.
    drag(&r, &b.key, "todo");
    assert_eq!(r.desk.queue_view()["unsaved"], json!(null));
    let again = restarted(&r).await;
    assert_eq!((again.queue_view()["paused"].clone(), again.queue_view()["why"].clone()), (json!(true), json!(STOPPED)));
}

#[tokio::test]
async fn the_kill_switch_while_a_plan_is_being_started_ends_that_plan() {
    let r = queue_rig().await;
    let desk = Arc::downgrade(&r.desk);
    r.agent.set_on_stop_all(Arc::new(move || {
        desk.upgrade().unwrap().pause_queue(STOPPED);
    }));
    let t = backlog(&r, "one", Priority::Medium);
    drag(&r, &t.key, "todo");
    slow(&r);
    // The start waits for the desk's lock: its record says `started`, its run does not exist yet, so Stop cannot see the run.
    let lock = r.desk.hold_state().await;
    let look = tokio::spawn({
        let desk = r.desk.clone();
        async move { desk.pass(Utc::now()).await }
    });
    while items(&r)[0].state != super::queue::ItemState::Started {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    r.agent.stop_all().await;
    drop(lock);
    look.await.unwrap();
    let e = r.phase(&t.key, Phase::Failed).await;
    assert!(e.plan_file.is_none(), "{e:?}");
    r.desk.pass(Utc::now()).await;
    assert!(r.starts().len() <= 1 && r.desk.entry(&t.key).phase == Phase::Failed, "and nothing takes its place");
}

#[tokio::test]
async fn a_hold_ends_after_eight_days_at_most() {
    let r = queue_rig().await;
    let now = Utc::now();
    r.desk.limit_seen("usage limit reached|4102444800", now);
    assert_eq!(r.desk.held(now).unwrap().until, Some(now + Duration::days(8)));
    // One that stands in the file already (an older version wrote it, or the clock was set back) is cut once, not pushed on.
    let path = r.dir.path().join("data/desk/limit.json");
    std::fs::write(&path, r#"{"until": "2100-01-01T00:00:00Z", "said": "limit"}"#).unwrap();
    let until = r.desk.held(now).unwrap().until;
    assert_eq!(until, Some(now + Duration::days(8)));
    assert_eq!(r.desk.held(now + Duration::days(1)).unwrap().until, until);
    assert!(r.desk.held(now + Duration::days(9)).is_none());
}

#[tokio::test]
async fn the_hold_the_self_queue_kept_before_is_read_once() {
    let r = queue_rig().await;
    let now = Utc::now();
    let old = r.dir.path().join("data/self/limit.json");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    let until = now + Duration::hours(3);
    std::fs::write(&old, json!({"until": until, "said": "usage limit"}).to_string()).unwrap();
    assert_eq!(r.desk.held(now).map(|h| h.until), Some(Some(until)));
    assert!(old.exists(), "nothing is removed");
    // From now on the desk's own file counts, the old one whatever it says does not.
    std::fs::write(&old, json!({"until": now + Duration::days(7), "said": "usage limit"}).to_string()).unwrap();
    assert!(r.desk.held(now + Duration::hours(4)).is_none());
}
