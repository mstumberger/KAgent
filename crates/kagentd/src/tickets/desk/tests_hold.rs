//! What holds the queue (factory.md sections 12.4 to 12.6, security work): its file gone or put back from an older copy, a pause that
//! cannot be written, the end of a hold and the hold of before part 3.

use chrono::Utc;
use serde_json::json;

use super::pump::STOPPED;
use super::tests::Rig;
use super::tests_auto::{backlog, drag, queue_rig};
use super::tests_queue::{file, restarted};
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
