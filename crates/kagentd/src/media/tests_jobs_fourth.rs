//! Review 4 of media jobs: a conversation is gone only when its record is not found (M1, N3), and a deleted conversation's job is
//! cancelled even when a poll moved it meanwhile (S1). Fakes only.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use super::tests_jobs::{jrig, mp4, JRig, Next};
use kagent_core::session::SessionOrigin;

use crate::usage::media_jobs::JobSet;

fn record_file(r: &JRig) -> PathBuf {
    let dir = r.media.sessions.artifacts_dir(&r.session);
    dir.parent().unwrap().join(format!("{}.meta.json", r.session))
}

fn calls(r: &JRig, prefix: &str) -> usize {
    r.fake.calls().iter().filter(|c| c.starts_with(prefix)).count()
}

#[tokio::test]
async fn a_record_that_cannot_be_read_is_not_a_conversation_that_is_gone() {
    let r = jrig().await;
    let row = r.start().await;
    let folder = r.media.sessions.artifacts_dir(&r.session);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("keep.png"), b"x").unwrap();
    // A record an older KAgent cannot parse (a downgrade), or one that cannot be read: the job and the folder are left as they are.
    std::fs::write(record_file(&r), b"{not json").unwrap();
    r.media.forget_orphans().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.job(&row.id).state, "running");
    assert!(folder.join("keep.png").exists());
    assert_eq!((calls(&r, "cancel"), calls(&r, "delete")), (0, 0), "{:?}", r.fake.calls());
    // Not found: the conversation is gone; its rows and its folder go, the provider forgets the job.
    std::fs::remove_file(record_file(&r)).unwrap();
    r.media.forget_orphans().await;
    assert!(r.media.usage.counters.job(&row.id).is_none());
    assert!(!folder.exists(), "the folder of a conversation that is gone goes too");
    for _ in 0..300 {
        if calls(&r, "delete") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!((calls(&r, "cancel r1"), calls(&r, "delete r1")), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_runner_keeps_the_folder_of_a_conversation_whose_record_cannot_be_read() {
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
    let folder = r.media.sessions.artifacts_dir(&r.session);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("keep.png"), b"x").unwrap();
    std::fs::write(record_file(&r), b"{not json").unwrap();
    hold.notify_waiters();
    tick.await.unwrap();
    r.media.jobs_tick().await;
    assert!(r.media.usage.counters.job(&row.id).is_none(), "the job is forgotten");
    assert!(folder.join("keep.png").exists(), "a record that cannot be read is not a conversation that is gone");
}

#[tokio::test]
async fn a_job_a_poll_moved_meanwhile_is_still_cancelled() {
    let r = jrig().await;
    let seen = r.start().await;
    // A poll moved it on after the deletion read the row.
    assert!(r.media.usage.counters.job_move(&seen.id, "running", "downloading", &JobSet::default(), 0));
    let ended = r.media.forget_open(&seen).expect("the cancel is tried again on the row as it is now");
    assert_eq!(ended.state, "cancelled");
    assert_eq!(r.job(&seen.id).state, "cancelled");
}

#[tokio::test]
async fn an_alert_conversation_still_needs_a_media_budget() {
    // Review 4, S2 (decided): no budget is needed only from a chat, a voice conversation or Telegram.
    let r = jrig().await;
    let alert = r.media.sessions.create_with("a", SessionOrigin::Alert, None).await.unwrap().id;
    let out = r.media.start_job(r.video(&alert), "create_video").await.unwrap_err();
    assert!(out.content.contains("an unattended call may only spend inside a media budget"), "{}", out.content);
    assert_eq!(calls(&r, "submit"), 0);
    let telegram = r.media.sessions.create_with("g", SessionOrigin::Telegram, None).await.unwrap().id;
    assert!(r.media.start_job(r.video(&telegram), "create_video").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_that_loses_after_the_artifact_was_put_takes_the_artifact_away() {
    // Review 4, N4: a Retry'd download whose job is cancelled between the put and the end keeps nothing.
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    *super::jobs::runner::AFTER_PUT.lock().unwrap() = Some((row.id.clone(), gate.clone()));
    r.fake.next(Next::Done(mp4()));
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    let folder = r.media.sessions.artifacts_dir(&r.session);
    let has_video = || std::fs::read_dir(&folder).map(|d| d.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".mp4"))).unwrap_or(false);
    for _ in 0..300 {
        if has_video() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(has_video(), "the artifact was put");
    assert!(r.media.usage.counters.job_move(&row.id, "downloading", "cancelled", &JobSet::default(), 0), "cancelled meanwhile");
    gate.add_permits(1);
    tick.await.unwrap();
    *super::jobs::runner::AFTER_PUT.lock().unwrap() = None;
    let left: Vec<_> = std::fs::read_dir(&folder).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "nothing of the lost end is kept: {left:?}");
    assert_eq!(r.job(&row.id).artifact, None);
}
