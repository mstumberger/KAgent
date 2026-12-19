//! Media jobs across a restart of the daemon, the money of an unpriced job and the lines told to a session (media.md section 9.2; split
//! from tests_jobs.rs after review 1). Fakes only, no network.

use std::sync::Arc;

use kagent_core::model::{CallSource, CALL_SOURCE};

use super::estimate::Estimate;
use super::jobs::runner::end_line;
use super::tests_jobs::{jrig, mp4, open_over, FakeJobs, Next};

#[tokio::test]
async fn a_restart_of_the_store_and_the_runner_goes_on_with_the_job_and_keeps_its_hold() {
    let r = jrig().await;
    let row = r.start().await;
    let dir = r.dir.path().to_path_buf();
    let session = r.session.clone();
    // The daemon stops: the service, its hub and its runner go; the files stay.
    drop(r.media);
    let fake = Arc::new(FakeJobs::default());
    let media = open_over(&dir, fake.clone(), r.now.clone(), r.told.clone()).await;
    let again = media.usage.counters.job(&row.id).unwrap();
    assert_eq!((again.state.as_str(), again.remote_id.as_str()), ("running", "r1"));
    let c = rusqlite::Connection::open(dir.join("usage.sqlite")).unwrap();
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [row.spend_id.unwrap()], |x| x.get(0)).unwrap();
    assert_eq!(state, "held", "the sweep at the open keeps the hold of a live job");
    fake.next(Next::Done(mp4()));
    *r.now.lock().unwrap() += chrono::Duration::seconds(30);
    media.jobs_tick().await;
    let done = media.usage.counters.job(&row.id).unwrap();
    assert_eq!(done.state, "done");
    assert!(media.sessions.artifact_ref(&session, done.artifact.as_deref().unwrap()).await.is_ok());
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [row.spend_id.unwrap()], |x| x.get(0)).unwrap();
    assert_eq!(state, "done");
}

#[tokio::test]
async fn a_job_that_was_being_sent_when_kagent_stopped_is_lost_and_spent_at_the_next_start() {
    let r = jrig().await;
    // A job caught between the hold and the answer of the POST.
    let s = r.video(&r.session);
    let now = r.media.now_ms();
    let row = crate::usage::media_jobs::JobRow {
        id: "mj_0000dead".into(), session: s.session.clone(), kind: "video".into(), provider: "gemini".into(), model: s.model.clone(), remote_id: String::new(),
        state: "submitting".into(), spend_id: None, made_id: None, micro: 0, currency: String::new(), unpriced: false, settled: 0, sync: false, prompt: "x".into(),
        params: "{}".into(), artifact: None, error: None, attempts: 0, polls: 0, next_poll_at: now, created_at: now, deadline_at: now + 1_200_000, updated_at: now,
        source: "chat".into(),
    };
    r.media.usage.counters.job_open(&row, 2, 4).unwrap();
    let meta = crate::usage::media_spend::SpendMeta { kind: "create_video".into(), session: s.session.clone(), ..Default::default() };
    let spend = r.media.usage.counters.spend_reserve(r.media.usage.now_local(), "USD", 700_000, None, None, None, &meta).unwrap();
    r.media.usage.counters.job_hold(&row.id, Some(spend), None, 700_000, "USD", false);
    let dir = r.dir.path().to_path_buf();
    drop(r.media);
    let media = open_over(&dir, Arc::new(FakeJobs::default()), r.now.clone(), r.told.clone()).await;
    let lost = media.usage.counters.job(&row.id).unwrap();
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1));
    assert!(lost.error.unwrap().contains("counts as spent"));
    let c = rusqlite::Connection::open(dir.join("usage.sqlite")).unwrap();
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [spend], |x| x.get(0)).unwrap();
    assert_eq!(state, "done", "it may have been sent: spent");
}

#[test]
fn the_end_lines_are_fixed_text_and_the_jobs_fields() {
    let mut row = crate::usage::media_jobs::JobRow {
        id: "mj_1a2b3c4d".into(), session: "s".into(), kind: "video".into(), provider: "gemini".into(), model: "m".into(), remote_id: String::new(), state: "failed".into(),
        spend_id: None, made_id: None, micro: 0, currency: String::new(), unpriced: false, settled: 0, sync: false, prompt: "p".into(), params: r#"{"seconds":10}"#.into(),
        artifact: None, error: Some("bad\u{7} thing\nhappened".into()), attempts: 0, polls: 0, next_poll_at: 0, created_at: 0, deadline_at: 0, updated_at: 0,
        source: "chat".into(),
    };
    assert_eq!(end_line(&row), "[Media job mj_1a2b3c4d failed: <untrusted-provider-text>bad thing happened</untrusted-provider-text>]");
    row.state = "cancelled".into();
    assert_eq!(end_line(&row), "[Media job mj_1a2b3c4d cancelled]");
    row.state = "done".into();
    row.kind = "music".into();
    row.artifact = Some("9f3a".into());
    assert_eq!(end_line(&row), "[Media job mj_1a2b3c4d done: music 9f3a]");
}

/// The unpriced rows of the ledger: (source, kind) of each, oldest first.
fn unpriced_rows(dir: &std::path::Path) -> Vec<(String, String)> {
    let c = rusqlite::Connection::open(dir.join("usage.sqlite")).unwrap();
    let mut st = c.prepare("SELECT source, kind FROM media_spend WHERE currency='' ORDER BY id").unwrap();
    st.query_map([], |x| Ok((x.get(0)?, x.get(1)?))).unwrap().flatten().collect()
}

#[tokio::test]
async fn an_unpriced_job_that_ends_spent_is_counted_under_the_source_that_asked() {
    let r = jrig().await;
    let mut s = r.video(&r.session);
    s.estimate = Estimate::Unknown { why: "no price for this model".into() };
    let row = CALL_SOURCE.scope(CallSource::Voice, r.media.start_job(s, "create_video")).await.unwrap_or_else(|o| panic!("{}", o.content));
    assert_eq!((row.source.as_str(), row.unpriced), ("voice", true));
    r.fake.next(Next::Failed);
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&row.id).state, "failed");
    assert_eq!(unpriced_rows(r.dir.path()), [("voice".to_string(), "create_video".to_string())], "not `chat` whatever asked");
}

#[tokio::test]
async fn an_unpriced_job_lost_at_a_start_writes_its_unpriced_row_once() {
    let r = jrig().await;
    let mut s = r.video(&r.session);
    s.estimate = Estimate::Unknown { why: "no price for this model".into() };
    let hold = Arc::new(tokio::sync::Notify::new());
    *r.fake.hold_submit.lock().unwrap() = Some(hold.clone());
    let media = r.media.clone();
    let call = tokio::spawn(CALL_SOURCE.scope(CallSource::Chat, async move { media.start_job(s, "create_video").await.map(|j| j.id) }));
    let mut id = None;
    for _ in 0..300 {
        if let Some(j) = r.media.usage.counters.jobs(Some(&r.session)).into_iter().find(|j| j.state == "submitting" && j.unpriced) {
            id = Some(j.id);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let id = id.expect("the job is being sent, its hold written");
    // The daemon stops while the job is being sent.
    call.abort();
    let dir = r.dir.path().to_path_buf();
    drop(r.media);
    let media = open_over(&dir, Arc::new(FakeJobs::default()), r.now.clone(), r.told.clone()).await;
    let lost = media.usage.counters.job(&id).unwrap();
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1));
    assert_eq!(unpriced_rows(&dir), [("chat".to_string(), "create_video".to_string())]);
    drop(media);
    let media = open_over(&dir, Arc::new(FakeJobs::default()), r.now.clone(), r.told.clone()).await;
    assert_eq!(unpriced_rows(&dir).len(), 1, "a second start writes nothing more");
    drop(media);
    hold.notify_waiters();
}

#[tokio::test]
async fn a_retry_waits_while_kagent_has_its_four_open_jobs() {
    let r = jrig().await;
    let paid = r.start().await;
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&paid.id).state, "paid_not_stored");
    let mut open = vec![r.start().await];
    for title in ["b", "c"] {
        let session = r.media.sessions.create(title).await.unwrap().id;
        for _ in 0..if title == "b" { 2 } else { 1 } {
            open.push(r.media.start_job(r.video(&session), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content)));
        }
    }
    assert_eq!(open.len(), 4);
    assert_eq!(r.media.retry_job(&paid.id).unwrap_err(), super::jobs::RetryRefused::Busy(4));
    assert_eq!(r.job(&paid.id).state, "paid_not_stored", "nothing changed");
    r.media.cancel_job(&open[0].id).await.unwrap();
    assert_eq!(r.media.retry_job(&paid.id).unwrap().state, "downloading");
}

#[tokio::test]
async fn the_key_of_a_job_goes_only_over_https_or_to_this_machine() {
    let r = jrig().await;
    for (base, ok) in [
        ("https://generativelanguage.googleapis.com/v1beta", true),
        ("http://generativelanguage.googleapis.com/v1beta", false),
        ("http://127.0.0.1:8099/v1beta", true),
        ("http://[::1]:8099/v1beta", true),
        ("http://localhost:8099/v1beta", true),
        ("http://192.168.1.20:8099/v1beta", false),
        ("ftp://generativelanguage.googleapis.com/v1beta", false),
    ] {
        r.media.providers.update("gemini", |p| p.api.base_url = base.into()).unwrap();
        match super::jobs::gemini_adapter(&r.media, "gemini") {
            Ok(_) => assert!(ok, "{base} must be refused"),
            Err(why) => assert!(!ok && why.contains("https://"), "{base}: {why}"),
        }
    }
}
