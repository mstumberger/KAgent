//! A deleted conversation does not wait on its media jobs, and the last points of review 2 of media jobs (SH5 and the NITs): the money's
//! mark and the ledger move together, an ended job's lock leaves the map, and only this machine gets the key over plain http. Fakes only.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use super::jobs::sent_safely;
use super::tests_jobs::{jrig, mp4, JRig, Next};

fn calls(r: &JRig, prefix: &str) -> usize {
    r.fake.calls().iter().filter(|c| c.starts_with(prefix)).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_conversation_does_not_wait_on_a_poll_in_progress() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(10);
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Done(mp4()));
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    for _ in 0..300 {
        if calls(&r, "poll") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    r.media.forget_session_jobs(&r.session).await;
    assert!(started.elapsed() < Duration::from_secs(4), "about 2 s, not the poll's time: {:?}", started.elapsed());
    let ended = r.job(&row.id);
    assert_eq!((ended.state.as_str(), ended.settled), ("cancelled", 1), "ended at once, the money counted; its row waits for the runner");
    hold.notify_waiters();
    tick.await.unwrap();
    assert_eq!(r.job(&row.id).state, "cancelled", "the poll's own move lost");
    r.media.jobs_tick().await;
    assert!(r.media.usage.counters.job(&row.id).is_none(), "the runner forgot it once its lock was free");
    let dir = r.media.sessions.artifacts_dir(&r.session);
    let left: Vec<_> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.iter().all(|f| !f.to_string_lossy().ends_with(".mp4") && !f.to_string_lossy().ends_with(".part")), "{left:?}");
    for _ in 0..300 {
        if calls(&r, "delete") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!((calls(&r, "cancel r1"), calls(&r, "delete r1")), (1, 1), "{:?}", r.fake.calls());
}

#[tokio::test]
async fn the_provider_is_told_from_a_task_of_its_own() {
    let r = jrig().await;
    r.start().await;
    // A one-thread runtime: a spawned task runs only when this one waits, so the deletion has returned before the provider is asked.
    r.media.forget_session_jobs(&r.session).await;
    assert_eq!(calls(&r, "cancel"), 0, "the deletion did not wait on the provider");
    for _ in 0..300 {
        if calls(&r, "delete") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!((calls(&r, "cancel r1"), calls(&r, "delete r1")), (1, 1), "{:?}", r.fake.calls());
}

#[tokio::test]
async fn the_mark_and_the_ledger_move_together() {
    let r = jrig().await;
    let row = r.start().await;
    // The ledger's table cannot be written: the mark is not kept either, so the money is never marked settled with its hold still there.
    let c = rusqlite::Connection::open(r.dir.path().join("usage.sqlite")).unwrap();
    c.execute_batch("CREATE TRIGGER no_settle BEFORE UPDATE ON media_spend BEGIN SELECT RAISE(ABORT, 'refused'); END;").unwrap();
    assert!(!r.media.usage.counters.job_settle(&row.id, true, chrono::Local::now()));
    assert_eq!(r.job(&row.id).settled, 0);
    c.execute_batch("DROP TRIGGER no_settle;").unwrap();
    assert!(r.media.usage.counters.job_settle(&row.id, true, chrono::Local::now()));
    assert!(!r.media.usage.counters.job_settle(&row.id, true, chrono::Local::now()), "once");
    assert_eq!((r.job(&row.id).settled, r.spend_state(row.spend_id.unwrap()).as_deref()), (1, Some("done")));
}

#[tokio::test]
async fn an_ended_jobs_lock_leaves_the_map() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(10);
    r.fake.next(Next::Running);
    r.media.jobs_tick().await;
    assert!(r.media.job_locks.lock().unwrap().contains_key(&row.id), "an open job keeps its lock");
    // A task still holds the lock of the ended job: it stays (review 3, S2); once nobody holds it, the next tick takes it away.
    let held = r.media.job_lock(&row.id);
    r.media.cancel_job(&row.id).await.unwrap();
    r.media.jobs_tick().await;
    assert!(r.media.job_locks.lock().unwrap().contains_key(&row.id), "never taken from a task that holds it");
    drop(held);
    r.media.jobs_tick().await;
    assert!(!r.media.job_locks.lock().unwrap().contains_key(&row.id));
}

#[test]
fn only_this_machine_gets_the_key_over_plain_http() {
    for ok in ["https://generativelanguage.googleapis.com/v1beta", "http://localhost:8080/v1", "http://LOCALHOST./v1", "http://127.0.0.1:9/v1", "http://[::1]:9/v1"] {
        assert!(sent_safely(ok), "{ok}");
    }
    for no in ["http://evil.localhost:8080/v1", "http://localhost.evil.example/v1", "http://10.0.0.2/v1", "http://example.com/v1", "ftp://localhost/v1"] {
        assert!(!sent_safely(no), "{no}");
    }
}

#[test]
fn an_outside_agent_never_gets_the_media_job_tools() {
    // Not even in a pre-approved proposal (review 2, SH4): they are on the NEVER list, and their group is not eligible.
    for tool in ["create_video", "create_music"] {
        assert!(crate::agent_api::allow::never(tool), "{tool}");
        assert!(!crate::agent_api::allow::eligible(kagent_core::tools::group_of(tool)), "{tool}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_cancel_waits_at_most_two_seconds_for_a_poll() {
    // Review 3, S1: a poll that holds the lock longer does not hold the Cancel; the job ends without the lock and the poll's move loses.
    let r = jrig().await;
    let row = r.start().await;
    r.advance(10);
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Done(mp4()));
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    for _ in 0..300 {
        if calls(&r, "poll") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    let cancelled = r.media.cancel_job(&row.id).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert_eq!(cancelled.state, "cancelled");
    hold.notify_waiters();
    tick.await.unwrap();
    let after = r.job(&row.id);
    assert_eq!((after.state.as_str(), after.artifact.is_none()), ("cancelled", true), "the poll's own move lost and kept nothing");
    // Not even the folder its download made (review 3, S2).
    assert!(!r.media.sessions.artifacts_dir(&r.session).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_whose_poll_is_still_held_is_forgotten_only_after_the_poll() {
    // Review 3, S2: the runner forgets a deleted conversation's job only when the poll lets go of that very lock, and then nothing of
    // the conversation is left on disk.
    let r = jrig().await;
    let row = r.start().await;
    r.advance(10);
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Done(mp4()));
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    for _ in 0..300 {
        if calls(&r, "poll") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r.media.forget_session_jobs(&r.session).await;
    r.media.sessions.delete(&r.session).await.unwrap();
    r.media.jobs_tick().await;
    assert!(r.media.usage.counters.job(&row.id).is_some(), "the poll still holds the job: its row stays");
    hold.notify_waiters();
    tick.await.unwrap();
    r.media.jobs_tick().await;
    assert!(r.media.usage.counters.job(&row.id).is_none());
    let dir = r.media.sessions.artifacts_dir(&r.session);
    assert!(!dir.exists(), "nothing of the deleted conversation on disk: {:?}", std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
}

#[tokio::test]
async fn a_conversation_being_deleted_is_told_nothing() {
    let r = jrig().await;
    r.start().await;
    r.media.forget_session_jobs(&r.session).await;
    assert!(r.told.lock().unwrap().is_empty(), "{:?}", r.told.lock().unwrap());
}

#[tokio::test]
async fn the_rows_of_a_conversation_that_is_gone_are_deleted_at_the_start() {
    let r = jrig().await;
    let row = r.start().await;
    let other = r.media.sessions.create("other").await.unwrap().id;
    let kept = r.media.start_job(r.video(&other), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    r.media.sessions.delete(&r.session).await.unwrap();
    r.media.forget_orphans().await;
    assert!(r.media.usage.counters.job(&row.id).is_none(), "the prompt of a deleted conversation is not kept");
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"), "no hold is left behind");
    assert_eq!(r.job(&kept.id).state, "running", "a live conversation's job is untouched");
    for _ in 0..300 {
        if calls(&r, "delete") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!((calls(&r, "cancel r1"), calls(&r, "delete r1")), (1, 1), "{:?}", r.fake.calls());
}
