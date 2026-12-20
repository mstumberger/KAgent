//! A result that arrived is kept or stays retryable (review 2 of media jobs: SH2 and the late result): a disk error is never the
//! provider's failure, a cut answer is counted, the deadline makes one last poll, a download that does not come in time stays retryable,
//! and a result for a deleted conversation leaves no folder. Fakes only.

use std::sync::Arc;
use std::time::Duration;

use kagent_providers::jobs::{JobError, Poll, Submitted};
use tokio::sync::Notify;

use super::tests_jobs::{jrig, mp4, JRig, Next};

fn count(r: &JRig, prefix: &str) -> usize {
    r.fake.calls().iter().filter(|c| c.starts_with(prefix)).count()
}

async fn poll_once(r: &JRig) {
    r.advance(61);
    r.media.jobs_tick().await;
}

#[tokio::test]
async fn a_disk_error_on_the_first_download_is_paid_not_stored_and_stays_at_the_provider() {
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Err(JobError::Storage("the download could not be written: No space left on device".into())));
    poll_once(&r).await;
    let paid = r.job(&row.id);
    assert_eq!((paid.state.as_str(), paid.settled), ("paid_not_stored", 1), "never `failed`: the answer came");
    assert_eq!(count(&r, "delete"), 0, "kept at the provider for the Retry");
    assert!(paid.error.unwrap().contains("could not be kept on this machine"));
    r.fake.next(Next::Done(mp4()));
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "done");
}

#[tokio::test]
async fn a_running_job_is_never_ended_early_by_cuts_and_a_cut_at_the_deadline_stays_retryable() {
    // Review 3, S3 (chosen: cuts and transient errors count toward the 5 only in `downloading`).
    let r = jrig().await;
    let row = r.start().await;
    for i in 0..12 {
        let e = if i % 2 == 0 { JobError::Cut("no answer in time".into()) } else { JobError::Unreachable { sent: true, why: "reset".into() } };
        r.fake.next(Next::Err(e));
        poll_once(&r).await;
    }
    assert_eq!(r.job(&row.id).state, "running", "no answer said it completed: the deadline decides");
    // The last poll at the deadline is cut: it may be the result, so it is retryable and kept at the provider.
    r.advance(20 * 60);
    r.fake.next(Next::Err(JobError::Cut("the body broke".into())));
    r.media.jobs_tick().await;
    let paid = r.job(&row.id);
    assert_eq!((paid.state.as_str(), paid.settled), ("paid_not_stored", 1));
    assert_eq!((count(&r, "cancel"), count(&r, "delete")), (0, 0));
    // No answer at all at the deadline: timed out, cancelled there.
    let r = jrig().await;
    let row = r.start().await;
    r.advance(20 * 60);
    r.fake.next(Next::Err(JobError::Unreachable { sent: true, why: "reset".into() }));
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "timed_out");
    assert_eq!(count(&r, "cancel"), 1);
}

#[tokio::test]
async fn the_deadline_makes_one_last_poll_and_keeps_a_job_that_finished() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(20 * 60);
    r.fake.next(Next::Done(mp4()));
    r.media.jobs_tick().await;
    let kept = r.job(&row.id);
    assert_eq!((kept.state.as_str(), kept.artifact.is_some()), ("done", true), "it finished in the last wait: kept, not timed out");
    assert_eq!(count(&r, "cancel"), 0);
    // A poll that fails at the deadline: timed out.
    let r = jrig().await;
    let row = r.start().await;
    r.advance(20 * 60);
    r.fake.next(Next::Err(JobError::Busy("503".into())));
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "timed_out");
    assert_eq!(count(&r, "poll"), 1);
}

#[tokio::test]
async fn a_download_that_says_running_is_counted_and_has_a_deadline() {
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    poll_once(&r).await;
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    for _ in 0..4 {
        r.fake.next(Next::Running);
        poll_once(&r).await;
    }
    assert_eq!(r.job(&row.id).state, "downloading");
    r.fake.next(Next::Running);
    poll_once(&r).await;
    let paid = r.job(&row.id);
    assert_eq!(paid.state, "paid_not_stored");
    assert!(paid.error.unwrap().contains("not ready after 5 polls"));
    // Retried again: a download that goes past its own deadline stays retryable.
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    r.advance(11 * 60);
    r.media.jobs_tick().await;
    let late = r.job(&row.id);
    assert_eq!(late.state, "paid_not_stored");
    assert!(late.error.unwrap().contains("within 10 min"));
}

#[tokio::test]
async fn a_result_for_a_conversation_deleted_meanwhile_leaves_no_folder() {
    let r = jrig().await;
    let hold = Arc::new(Notify::new());
    *r.fake.hold_submit.lock().unwrap() = Some(hold.clone());
    r.fake.submit_answers(Ok(Submitted::Finished { remote_id: Some("r8".into()), poll: Poll::Done { mime: "video/mp4".into(), file: Default::default(), bytes: 0 } }));
    let media = r.media.clone();
    let start = r.video(&r.session);
    let call = tokio::spawn(async move { media.start_job(start, "create_video").await });
    for _ in 0..300 {
        if r.media.usage.counters.jobs(Some(&r.session)).iter().any(|j| j.spend_id.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The conversation is deleted while the answer is on its way: its rows go, and its folder (it had none yet).
    r.media.forget_session_jobs(&r.session).await;
    let folder = r.media.sessions.artifacts_dir(&r.session);
    let _ = std::fs::remove_dir_all(&folder);
    hold.notify_waiters();
    let _ = call.await.unwrap();
    assert!(!folder.exists(), "no folder and no .part come back for a deleted conversation");
}
