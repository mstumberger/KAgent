//! The job routes (media.md section 9.2, api.md section 19.1) over the functions the handlers wrap: list, one job, Cancel (409 once it
//! ended, 404 for an unknown id), Retry, the line the conversation is told, and no key, remote id or ledger id in any answer. The 403 of
//! an agent token is the walk in `agent_api/tests_walk.rs`, which has these paths as sentinels.

use axum::http::StatusCode;
use serde_json::Value;

use super::jobs::runner::end_line;
use super::jobs_api::{cancel, list, one, retry};
use super::tests_jobs::{jrig, mp4, Next, KEY};

fn clean(v: &Value, remote: &str) {
    let text = v.to_string();
    assert!(!text.contains(KEY) && !text.contains(&format!("\"{remote}\"")) && !text.contains("spend") && !text.contains("remote"), "{text}");
}

#[tokio::test]
async fn the_owner_lists_reads_and_cancels_a_job_and_an_ended_one_is_a_conflict() {
    let r = jrig().await;
    let row = r.start().await;
    let remote = row.remote_id.clone();
    let other = r.media.sessions.create("u").await.unwrap().id;
    let all = list(&r.media, None);
    assert_eq!(all["jobs"].as_array().unwrap().len(), 1);
    assert!(list(&r.media, Some(&other))["jobs"].as_array().unwrap().is_empty(), "the list of a conversation is its own");
    let v = one(&r.media, &row.id, Some(&r.session)).unwrap();
    assert_eq!((v["state"].as_str(), v["kind"].as_str(), v["estimate"].as_str()), (Some("running"), Some("video"), Some("estimated 0.70 USD")));
    assert_eq!(v["params"]["seconds"], 10);
    clean(&v, &remote);
    clean(&all, &remote);
    let e = one(&r.media, "mj_00000000", Some(&r.session)).unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND);
    // One job is answered only to its own conversation (review S7): another one, or none, is a 404 and changes nothing.
    assert_eq!(one(&r.media, &row.id, Some(&other)).unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(one(&r.media, &row.id, None).unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(cancel(&r.media, &row.id, Some(&other)).await.unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(retry(&r.media, &row.id, Some(&other)).unwrap_err().0, StatusCode::NOT_FOUND);
    assert_eq!(r.job(&row.id).state, "running");
    let v = cancel(&r.media, &row.id, Some(&r.session)).await.unwrap();
    assert_eq!(v["state"], "cancelled");
    assert!(r.fake.calls().iter().any(|c| c.starts_with("cancel")), "{:?}", r.fake.calls());
    let e = cancel(&r.media, &row.id, Some(&r.session)).await.unwrap_err();
    assert_eq!((e.0, e.2.as_str()), (StatusCode::CONFLICT, "the job already ended (cancelled)"));
    assert_eq!(cancel(&r.media, "mj_00000000", Some(&r.session)).await.unwrap_err().0, StatusCode::NOT_FOUND);
    // The conversation is told once, in words a model reads as a fact.
    let told = r.told.lock().unwrap().clone();
    assert_eq!(told, vec![(r.session.clone(), format!("[Media job {} cancelled]", row.id))]);
}

#[tokio::test]
async fn retry_is_for_a_paid_job_that_was_not_stored_and_the_told_line_names_the_artifact() {
    let r = jrig().await;
    let row = r.start().await;
    assert_eq!(retry(&r.media, &row.id, Some(&r.session)).unwrap_err().0, StatusCode::CONFLICT, "a running job is not retried");
    assert_eq!(retry(&r.media, "mj_00000000", Some(&r.session)).unwrap_err().0, StatusCode::NOT_FOUND);
    r.fake.next(Next::Done(b"<html>no</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(one(&r.media, &row.id, Some(&r.session)).unwrap()["state"], "paid_not_stored");
    assert_eq!(retry(&r.media, &row.id, Some(&r.session)).unwrap()["state"], "downloading");
    r.fake.next(Next::Done(mp4()));
    r.media.jobs_tick().await;
    let done = r.job(&row.id);
    let v = one(&r.media, &row.id, Some(&r.session)).unwrap();
    assert_eq!((v["state"].as_str(), v["artifact"].as_str()), (Some("done"), done.artifact.as_deref()));
    assert_eq!(end_line(&done), format!("[Media job {} done: video {}, 10 s]", row.id, done.artifact.as_deref().unwrap()));
    // Deleting the conversation takes its rows with it.
    r.media.forget_session_jobs(&r.session).await;
    assert!(list(&r.media, None)["jobs"].as_array().unwrap().is_empty());
}
