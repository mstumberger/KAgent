//! A job that was sent is never lost from the books (review 1 of media jobs: M1, M2, S1, S2): a dropped tool call does not cut the submit,
//! a submit cut off on its way ends `lost`, one job's download never holds up another, an accepted answer KAgent cannot use counts as
//! spent, a paid result is not fetched for ever, and a deleted conversation gets no file back and leaves no hold. Fakes only.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kagent_providers::jobs::{JobError, Poll, Submitted};
use tokio::sync::Notify;

use super::tests_jobs::{jrig, mp4, JRig, Next};

async fn until(what: &str, mut pred: impl FnMut() -> bool) {
    for _ in 0..300 {
        if pred() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("deadline: {what}");
}

fn count(r: &JRig, prefix: &str) -> usize {
    r.fake.calls().iter().filter(|c| c.starts_with(prefix)).count()
}

fn only(r: &JRig) -> crate::usage::media_jobs::JobRow {
    r.media.usage.counters.jobs(Some(&r.session))[0].clone()
}

/// A job that the provider finished and KAgent could not keep, retried: `downloading`, polled at once.
async fn downloading(r: &JRig) -> crate::usage::media_jobs::JobRow {
    let row = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "paid_not_stored");
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    r.job(&row.id)
}

#[tokio::test]
async fn a_dropped_tool_call_does_not_cut_the_submit_and_the_job_is_followed() {
    let r = jrig().await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_submit.lock().unwrap() = Some(hold.clone());
    let (media, start) = (r.media.clone(), r.video(&r.session));
    let call = tokio::spawn(async move { media.start_job(start, "create_video").await });
    until("the submit is out", || count(&r, "submit") == 1).await;
    // The tool call times out (or the owner stops the turn) while the request is out.
    call.abort();
    let _ = call.await;
    hold.notify_one();
    until("the job runs with its provider id", || only(&r).state == "running").await;
    assert_eq!(only(&r).remote_id, "r1", "the id of a paid job is kept, so it is polled and kept");
}

#[tokio::test]
async fn a_submit_cut_off_on_its_way_ends_lost_and_counts() {
    let r = jrig().await;
    *r.fake.hold_submit.lock().unwrap() = Some(Arc::new(Notify::new()));
    let (media, start) = (r.media.clone(), r.video(&r.session));
    let call = tokio::spawn(async move { media.start_job(start, "create_video").await });
    until("the submit is out", || count(&r, "submit") == 1).await;
    call.abort();
    let _ = call.await;
    // The task that followed the submit died (review 2, SH1: a submit still followed is never swept).
    r.media.submits_in_flight.lock().unwrap().clear();
    r.advance(170);
    r.media.jobs_tick().await;
    assert_eq!(only(&r).state, "submitting", "inside the submit's time and a minute it may still answer");
    r.advance(15);
    r.media.jobs_tick().await;
    let lost = only(&r);
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1), "a slot is freed and the money counts");
    assert_eq!(r.spend_state(lost.spend_id.unwrap()).as_deref(), Some("done"));
}

#[tokio::test]
async fn one_jobs_slow_poll_does_not_hold_up_a_submit_that_finished_at_once() {
    let r = jrig().await;
    let first = r.start().await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.advance(10);
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    until("the first job is being polled", || count(&r, "poll") == 1).await;
    r.fake.submit_answers(Ok(Submitted::Finished { remote_id: Some("r2".into()), poll: Poll::Done { mime: "video/mp4".into(), file: PathBuf::new(), bytes: 0 } }));
    let second = tokio::time::timeout(Duration::from_secs(3), r.media.start_job(r.video(&r.session), "create_video")).await.expect("not held up by the other job's poll").unwrap();
    assert_eq!(second.state, "done");
    hold.notify_one();
    tick.await.unwrap();
    assert_eq!(r.job(&first.id).state, "running");
}

#[tokio::test]
async fn an_accepted_create_that_cannot_be_used_counts_as_spent_and_is_cancelled() {
    let r = jrig().await;
    r.fake.submit_answers(Err(JobError::Accepted { remote_id: Some("r9".into()), why: "the answer is not JSON".into() }));
    let out = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_err();
    assert!(out.content.contains("the estimate counts as spent"), "{}", out.content);
    let lost = only(&r);
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1));
    assert!(r.fake.calls().contains(&"cancel r9".to_string()), "{:?}", r.fake.calls());
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.micro, 700_000);
}

#[tokio::test]
async fn a_paid_result_that_cannot_be_fetched_is_given_up_after_five_tries() {
    let r = jrig().await;
    let row = downloading(&r).await;
    for n in 1..=5 {
        r.fake.next(Next::Err(JobError::Busy("503".into())));
        r.advance(61);
        r.media.jobs_tick().await;
        let now = r.job(&row.id);
        let want = if n < 5 { "downloading" } else { "paid_not_stored" };
        assert_eq!(now.state, want, "try {n}");
    }
    assert!(r.job(&row.id).error.unwrap().contains("after 5 tries"));
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.micro, 700_000, "counted once");
    // Retry counts from zero again.
    assert_eq!(r.media.retry_job(&row.id).unwrap().attempts, 0);
}

#[tokio::test]
async fn a_result_whose_rows_are_gone_is_not_written_back() {
    let r = jrig().await;
    let row = downloading(&r).await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Done(mp4()));
    let before = count(&r, "poll");
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    until("the result is being fetched", || count(&r, "poll") == before + 1).await;
    r.media.usage.counters.jobs_forget(&r.session);
    hold.notify_one();
    tick.await.unwrap();
    let dir = r.media.sessions.artifacts_dir(&r.session);
    let files: Vec<_> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(files.is_empty(), "{files:?}");
    assert!(r.media.usage.counters.job(&row.id).is_none());
}

#[tokio::test]
async fn deleting_a_conversation_waits_for_a_keep_and_leaves_no_hold() {
    let r = jrig().await;
    let row = downloading(&r).await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_poll.lock().unwrap() = Some(hold.clone());
    r.fake.next(Next::Err(JobError::Busy("503".into())));
    let before = count(&r, "poll");
    let media = r.media.clone();
    let tick = tokio::spawn(async move { media.jobs_tick().await });
    until("the result is being fetched", || count(&r, "poll") == before + 1).await;
    let (media, session) = (r.media.clone(), r.session.clone());
    let forget = tokio::spawn(async move { media.forget_session_jobs(&session).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!forget.is_finished(), "the job being fetched is waited for");
    hold.notify_one();
    tick.await.unwrap();
    forget.await.unwrap();
    assert!(r.media.usage.counters.jobs(Some(&r.session)).is_empty());
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"), "the paid job's money is settled, no hold is left");
}
