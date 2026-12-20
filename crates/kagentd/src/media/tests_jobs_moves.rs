//! An ended job is never polled or moved again (review 2 of media jobs: MU1, SH1 and the Retry in one transaction): a tick that was held
//! up does not poll a job another tick ended, a move names the states it may come from, the owner's Cancel waits for a poll in progress,
//! a submit still on its way is never swept, and a result that comes back after a Cancel leaves nothing. Fakes only.

use std::sync::Arc;
use std::time::Duration;

use kagent_providers::jobs::{JobError, Poll, Submitted};
use tokio::sync::Notify;

use super::jobs::RetryRefused;
use super::tests_jobs::{jrig, mp4, JRig, Next};
use crate::usage::media_jobs::JobSet;

async fn until(what: &str, mut pred: impl FnMut() -> bool) {
    for _ in 0..300 {
        if pred() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("deadline: {what}");
}

fn count(r: &JRig, call: &str) -> usize {
    r.fake.calls().iter().filter(|c| *c == call).count()
}

/// The files of the conversation's artifacts folder, sorted.
fn files(r: &JRig) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(r.media.sessions.artifacts_dir(&r.session)).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

#[tokio::test]
async fn a_tick_that_was_held_up_never_polls_a_job_another_tick_ended() {
    let r = jrig().await;
    r.fake.submit_answers(Ok(Submitted::Started { remote_id: "r1".into() }));
    r.fake.submit_answers(Ok(Submitted::Started { remote_id: "r2".into() }));
    let one = r.start().await;
    r.advance(1);
    let two = r.start().await;
    r.advance(10);
    // Tick A is held up in the poll of job 1.
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    let media = r.media.clone();
    let tick_a = tokio::spawn(async move { media.jobs_tick().await });
    until("tick A polls job 1", || count(&r, "poll r1") == 1).await;
    // Tick B skips job 1 (its lock is taken) and finishes job 2, which is deleted at the provider.
    *r.fake.hold_poll.lock().unwrap() = None;
    r.fake.next(Next::Done(mp4()));
    r.media.jobs_tick().await;
    assert_eq!(r.job(&two.id).state, "done");
    // Job 1 is still running; a poll of job 2 now would be a 404 (it is gone at the provider).
    r.fake.next(Next::Running);
    r.fake.next(Next::Err(JobError::NotFound));
    hold.notify_waiters();
    tick_a.await.unwrap();
    let after = r.job(&two.id);
    assert_eq!((after.state.as_str(), after.settled), ("done", 1), "an ended job stays as it ended");
    assert_eq!((count(&r, "poll r2"), count(&r, "delete r2")), (1, 1), "no second poll or delete: {:?}", r.fake.calls());
    assert_eq!(r.job(&one.id).state, "running");
}

#[tokio::test]
async fn a_move_names_the_states_it_may_come_from_and_an_end_is_left_only_by_retry() {
    let r = jrig().await;
    let row = r.start().await;
    let c = &r.media.usage.counters;
    r.media.cancel_job(&row.id).await.unwrap();
    for (from, to) in [("cancelled", "failed"), ("cancelled", "running"), ("cancelled", "downloading"), ("cancelled", "done")] {
        assert!(!c.job_move(&row.id, from, to, &JobSet::default(), 0), "{from} -> {to}");
    }
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "paid_not_stored");
    let c = &r.media.usage.counters;
    for to in ["failed", "downloading", "done", "cancelled"] {
        assert!(!c.job_move(&row.id, "paid_not_stored", to, &JobSet::default(), 0), "paid_not_stored -> {to} is not a move");
    }
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading", "the owner's Retry is the one way out");
}

#[tokio::test]
async fn the_owners_cancel_waits_for_a_poll_in_progress() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(10);
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Done(mp4()));
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    until("the poll", || count(&r, "poll r1") == 1).await;
    let media = r.media.clone();
    let id = row.id.clone();
    let cancel = tokio::spawn(async move { media.cancel_job(&id).await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!cancel.is_finished(), "the cancel waits for the job's lock");
    hold.notify_waiters();
    tick.await.unwrap();
    assert_eq!(cancel.await.unwrap().unwrap_err(), Some("done".into()), "the finished poll came first; the cancel finds it done");
    assert_eq!(r.job(&row.id).state, "done");
}

#[tokio::test]
async fn a_submit_still_on_its_way_is_never_swept_and_ends_once() {
    let r = jrig().await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_submit.lock().unwrap() = Some(hold.clone());
    r.fake.submit_answers(Ok(Submitted::Finished { remote_id: Some("r5".into()), poll: Poll::Done { mime: "video/mp4".into(), file: Default::default(), bytes: 0 } }));
    let media = r.media.clone();
    let start = r.video(&r.session);
    let call = tokio::spawn(async move { media.start_job(start, "create_video").await });
    until("the submit is on its way", || r.media.usage.counters.jobs(Some(&r.session)).iter().any(|j| j.state == "submitting" && j.spend_id.is_some())).await;
    let id = r.media.usage.counters.jobs(Some(&r.session))[0].id.clone();
    // A suspend or a jump of the clock: the row looks old, its task is alive.
    r.advance(10 * 60);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&id).state, "submitting", "its own task follows it");
    hold.notify_waiters();
    let row = call.await.unwrap().unwrap_or_else(|o| panic!("{}", o.content));
    let done = r.job(&id);
    assert_eq!((row.state.as_str(), done.state.as_str(), done.settled), ("done", "done", 1));
    assert_eq!(r.spend_state(done.spend_id.unwrap()).as_deref(), Some("done"));
    let c = rusqlite::Connection::open(r.dir.path().join("usage.sqlite")).unwrap();
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM media_spend WHERE session=?1", [&r.session], |x| x.get(0)).unwrap();
    assert_eq!(rows, 1, "one settle");
    let artifact = done.artifact.unwrap();
    assert_eq!(files(&r), [format!("{artifact}.json"), format!("{artifact}.mp4")], "nothing but the artifact on disk");
}

#[tokio::test]
async fn a_result_that_comes_back_after_a_cancel_is_dropped_and_forgotten_at_the_provider() {
    let r = jrig().await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_submit.lock().unwrap() = Some(hold.clone());
    r.fake.submit_answers(Ok(Submitted::Finished { remote_id: Some("r7".into()), poll: Poll::Done { mime: "video/mp4".into(), file: Default::default(), bytes: 0 } }));
    let media = r.media.clone();
    let start = r.video(&r.session);
    let call = tokio::spawn(async move { media.start_job(start, "create_video").await });
    until("the submit is on its way", || r.media.usage.counters.jobs(Some(&r.session)).iter().any(|j| j.state == "submitting" && j.spend_id.is_some())).await;
    let id = r.media.usage.counters.jobs(Some(&r.session))[0].id.clone();
    assert_eq!(r.media.cancel_job(&id).await.unwrap().state, "cancelled");
    hold.notify_waiters();
    let _ = call.await.unwrap();
    assert_eq!(r.job(&id).state, "cancelled");
    assert!(files(&r).iter().all(|f| !f.ends_with(".part") && !f.ends_with(".body")), "{:?}", files(&r));
    assert_eq!((count(&r, "cancel r7"), count(&r, "delete r7")), (1, 1), "{:?}", r.fake.calls());
}

#[tokio::test]
async fn a_retry_counts_the_open_jobs_of_its_conversation_too() {
    let r = jrig().await;
    let paid = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&paid.id).state, "paid_not_stored");
    let a = r.start().await;
    r.start().await;
    assert_eq!(r.media.retry_job(&paid.id).unwrap_err(), RetryRefused::Conversation(2));
    assert_eq!(r.job(&paid.id).state, "paid_not_stored", "nothing changed");
    r.media.cancel_job(&a.id).await.unwrap();
    let again = r.media.retry_job(&paid.id).unwrap();
    assert_eq!((again.state.as_str(), again.attempts), ("downloading", 0));
    assert!(again.deadline_at > r.media.now_ms(), "a retried download has a deadline of its own");
}
