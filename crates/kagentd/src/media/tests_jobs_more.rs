//! Media jobs, the rest (media.md section 9): blocks and their money, refusals of the submit, the synchronous fallback, and the key in no
//! row, notice or view. The fake adapter of `tests_jobs.rs`; no network.

use std::sync::Arc;

use kagent_providers::jobs::{JobError, Poll, Submitted};

use super::tests_jobs::{jrig, mp4, Next, KEY};

#[tokio::test]
async fn a_lyria_block_releases_the_money_and_an_omni_block_counts() {
    let r = jrig().await;
    let m = r.media.start_job(r.music(&r.session), "create_music").await.unwrap_or_else(|o| panic!("{}", o.content));
    r.fake.next(Next::Blocked("prohibited_content"));
    r.advance(10);
    r.media.jobs_tick().await;
    let row = r.job(&m.id);
    assert_eq!((row.state.as_str(), row.error.as_deref()), ("refused", Some("Google refused the prompt (prohibited_content)")));
    assert_eq!(r.spend_state(m.spend_id.unwrap()), None, "Blocked requests are not billed: the hold is gone");
    assert_eq!(r.made_count(), 0, "and it is not counted");
    assert_eq!(r.told.lock().unwrap()[0].1, format!("[Media job {} refused: <untrusted-provider-text>Google refused the prompt (prohibited_content)</untrusted-provider-text>; do not try to get around the refusal]", m.id));
    let v = r.start().await;
    r.fake.next(Next::Blocked("safety"));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.job(&v.id).state, "refused");
    assert_eq!(r.spend_state(v.spend_id.unwrap()).as_deref(), Some("done"), "an Omni block is not said to be free (decision 4)");
    // A failure at the provider counts too; a transient error polls again later.
    let f = r.start().await;
    r.fake.next(Next::Err(JobError::Busy("503".into())));
    r.advance(10);
    r.media.jobs_tick().await;
    let busy = r.job(&f.id);
    assert_eq!((busy.state.as_str(), busy.attempts), ("running", 1));
    r.fake.next(Next::Failed);
    r.advance(15);
    r.media.jobs_tick().await;
    let failed = r.job(&f.id);
    assert_eq!((failed.state.as_str(), failed.error.as_deref()), ("failed", Some("Generation failed. (internal)")));
}

#[tokio::test]
async fn a_submit_the_provider_refuses_ends_the_job_at_once_with_the_right_money() {
    let r = jrig().await;
    r.fake.submit_answers(Err(JobError::Refused("recitation".into())));
    let out = r.media.start_job(r.music(&r.session), "create_music").await.unwrap_err();
    assert_eq!(out.content, "not done: Google refused the prompt (<untrusted-provider-text>recitation</untrusted-provider-text>). Next: change the request; do not try to get around the refusal.");
    let rows = r.media.usage.counters.jobs(Some(&r.session));
    assert_eq!((rows[0].state.as_str(), rows[0].settled), ("refused", 2), "a Lyria block is released");
    r.fake.submit_answers(Err(JobError::WrongKey));
    let out = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_err();
    assert!(out.content.contains("did not accept the key") && out.content.contains("Settings -> Models"), "{}", out.content);
    assert_eq!(r.media.usage.counters.jobs(Some(&r.session))[0].settled, 2, "nothing was made: released");
    r.fake.submit_answers(Err(JobError::Unreachable { sent: true, why: "no answer in time".into() }));
    let out = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_err();
    assert!(out.content.contains("may have been made"), "{}", out.content);
    let lost = &r.media.usage.counters.jobs(Some(&r.session))[0];
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1));
    assert_eq!(r.spend_state(lost.spend_id.unwrap()).as_deref(), Some("done"));
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.micro, 700_000, "only the lost one counts");
}

#[tokio::test]
async fn a_model_that_will_not_run_in_the_background_gets_one_synchronous_call() {
    let r = jrig().await;
    r.fake.submit_answers(Err(JobError::BackgroundRefused("background is not supported".into())));
    r.fake.submit_answers(Ok(Submitted::Finished { remote_id: Some("r9".into()), poll: Poll::Done { mime: "video/mp4".into(), file: Default::default(), bytes: 0 } }));
    let row = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    assert!(row.sync, "the card says a restart loses it");
    let mut done = r.job(&row.id);
    for _ in 0..200 {
        // The delete at the provider follows the end (review S3).
        if done.state == "done" && r.fake.calls().contains(&"delete r9".to_string()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        done = r.job(&row.id);
    }
    assert_eq!(done.state, "done");
    assert_eq!(r.fake.calls()[..2], ["submit background".to_string(), "submit sync".to_string()]);
    assert!(r.fake.calls().contains(&"delete r9".to_string()));
    // A synchronous job that is still running at a restart is lost and spent.
    let r = jrig().await;
    r.fake.submit_answers(Err(JobError::BackgroundRefused("background is not supported".into())));
    r.fake.submit_answers(Err(JobError::Unreachable { sent: true, why: "cut".into() }));
    let row = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    let c = rusqlite::Connection::open(r.dir.path().join("usage.sqlite")).unwrap();
    c.execute("UPDATE media_jobs SET state='running', settled=0 WHERE id=?1", [&row.id]).unwrap();
    drop(c);
    let dir = r.dir.path().to_path_buf();
    drop(r.media);
    let media = super::tests_jobs::open_over(&dir, Arc::new(Default::default()), r.now.clone(), r.told.clone()).await;
    assert_eq!(media.usage.counters.job(&row.id).unwrap().state, "lost");
}

#[tokio::test]
async fn the_key_is_in_no_job_row_view_notice_or_file_of_the_ledger() {
    let r = jrig().await;
    let a = r.start().await;
    r.fake.next(Next::Done(mp4()));
    r.advance(10);
    r.media.jobs_tick().await;
    let b = r.start().await;
    r.fake.next(Next::Err(JobError::Other(format!("echoed {KEY}"))));
    r.advance(10);
    r.media.jobs_tick().await;
    for id in [&a.id, &b.id] {
        let row = r.job(id);
        let view = super::jobs::view(&row).to_string();
        assert!(!view.contains(KEY) && !view.contains("r1") && !view.contains("spend"), "{view}");
    }
    for (_, line) in r.told.lock().unwrap().iter() {
        assert!(!line.contains(KEY), "{line}");
    }
    let raw = std::fs::read(r.dir.path().join("usage.sqlite")).unwrap();
    let wal = std::fs::read(r.dir.path().join("usage.sqlite-wal")).unwrap_or_default();
    let has = |b: &[u8]| b.windows(KEY.len()).any(|w| w == KEY.as_bytes());
    assert!(!has(&raw) && !has(&wal), "the key never reaches the job store");
}
