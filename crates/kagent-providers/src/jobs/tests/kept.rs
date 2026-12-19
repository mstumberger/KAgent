//! Review 2 of media jobs (SH2, SH7, the memory bound) against the fake server on loopback: a broken answer still names its job, a body
//! cut while it is read is `Cut`, this machine's own failures are `Storage`, and one answer is read at a time. Every answer is FROM
//! DOCUMENTATION, NOT RECORDED.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[tokio::test]
async fn an_accepted_create_whose_answer_breaks_still_names_its_job_for_the_cancel() {
    let fake = Fake::default();
    let base = fake.start().await;
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 1000, 100_000);
    // The id comes first, then the answer is not JSON any more (the real adapter path: keep_body, read_body, interpret).
    fake.answer("POST", "/v1beta/interactions", "200 OK", r#"{"id": "v1_abc", "status": "in_progress", "steps": [oops"#);
    assert!(matches!(g.submit(&video("x"), &s).await.unwrap_err(), JobError::Accepted { remote_id: Some(id), .. } if id == "v1_abc"));
    // An `id` deeper in the answer is not the job's.
    fake.answer("POST", "/v1beta/interactions", "200 OK", r#"{"steps": [{"id": "step_1"}], "status": "in_progress", oops"#);
    assert!(matches!(g.submit(&video("x"), &s).await.unwrap_err(), JobError::Accepted { remote_id: None, .. }));
    // A cut answer that named its job first: the id is kept.
    let cut = cut_server().await;
    let g = GeminiInteractions::new(client(), &cut, KEY);
    assert!(matches!(g.submit(&video("x"), &s).await.unwrap_err(), JobError::Accepted { remote_id: Some(id), .. } if id == "v1_cut"));
    assert!(files_in(dir.path()).is_empty());
}

/// A server that answers 200 with a body shorter than it says and closes: the body is cut while it is read.
async fn cut_server() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0u8; 8192];
            let _ = s.read(&mut buf).await;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100000\r\n\r\n{\"id\": \"v1_cut\", \"status\": \"comp").await;
            let _ = s.shutdown().await;
        }
    });
    format!("http://{addr}/v1beta/openai")
}

#[tokio::test]
async fn a_body_cut_while_it_is_read_is_cut_and_transient() {
    let base = cut_server().await;
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let e = g.poll(ID, JobKind::Video, &sink(dir.path(), 1000, 1_000_000)).await.unwrap_err();
    assert!(matches!(e, JobError::Cut(_)) && e.transient(), "{e:?}");
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn this_machines_own_failures_are_storage_never_the_providers() {
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("GET", &format!("/v1beta/interactions/{ID}"), "200 OK", fixture("get_completed_video.json"));
    let g = GeminiInteractions::new(client(), &base, KEY);
    // The folder cannot be made (a file stands where it should be).
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("blocked"), b"x").unwrap();
    let e = g.poll(ID, JobKind::Video, &sink(&dir.path().join("blocked"), 100_000, 1_000_000)).await.unwrap_err();
    assert!(matches!(&e, JobError::Storage(why) if why.contains("could not be written")), "{e:?}");
    // The result cannot be put in place (a folder that is not empty stands where the .part goes): not a result that was not there.
    let s = sink(dir.path(), 100_000, 1_000_000);
    std::fs::create_dir(s.part()).unwrap();
    std::fs::write(s.part().join("keep"), b"x").unwrap();
    let e = g.poll(ID, JobKind::Video, &s).await.unwrap_err();
    assert!(matches!(&e, JobError::Storage(why) if why.contains("could not be put in place")), "{e:?}");
}

#[tokio::test]
async fn a_create_that_waits_for_the_gate_is_never_cut_after_it_was_accepted() {
    // Review 3, M1: the gate holds the decode only. Another job's download holds it longer than the create's own time limit: the create
    // was read inside its limit and runs.
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("POST", "/v1beta/interactions", "200 OK", json!({"id": ID, "status": "in_progress"}).to_string());
    let dir = tempfile::tempdir().unwrap();
    let g = Arc::new(GeminiInteractions::new(client(), &base, KEY).time_limit(Duration::from_millis(500)));
    let gate = Arc::new(tokio::sync::Semaphore::new(1));
    let s = Sink { gate: Some(gate.clone()), ..sink(dir.path(), 1000, 100_000) };
    let held = gate.clone().acquire_owned().await.unwrap();
    let (g2, s2) = (g.clone(), s.clone());
    let create = tokio::spawn(async move { g2.submit(&video("x"), &s2).await });
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!create.is_finished(), "the decode waits for the gate");
    assert!(std::fs::metadata(s.body()).is_ok_and(|m| m.len() > 0), "the answer is on disk while it waits");
    drop(held);
    assert_eq!(create.await.unwrap().unwrap(), Submitted::Started { remote_id: ID.into() });
    assert_eq!(gate.available_permits(), 1, "the permit is given back");
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn a_request_that_could_not_be_built_was_never_sent_and_an_id_loses_its_prefix_once() {
    let fake = Fake::default();
    let base = fake.start().await;
    let dir = tempfile::tempdir().unwrap();
    // A key no header can carry: the request is never built, so nothing was sent and nothing counts as spent.
    let g = GeminiInteractions::new(client(), &base, "bad\nkey");
    let e = g.submit(&video("x"), &sink(dir.path(), 1000, 100_000)).await.unwrap_err();
    assert!(matches!(e, JobError::Unreachable { sent: false, .. }), "{e:?}");
    assert!(fake.seen().is_empty());
    // `interactions/` is taken off once, end to end (review 3): the create's id is kept without its first prefix, and the poll of the
    // kept id encodes it as it is (a second prefix is part of the id, its slash encoded).
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 1000, 100_000);
    fake.answer("POST", "/v1beta/interactions", "200 OK", json!({"id": "interactions/interactions/x", "status": "in_progress"}).to_string());
    let Submitted::Started { remote_id } = g.submit(&video("x"), &s).await.unwrap() else { panic!() };
    assert_eq!(remote_id, "interactions/x");
    fake.answer("GET", "/v1beta/interactions/interactions%2Fx", "200 OK", json!({"id": "interactions/interactions/x", "status": "in_progress"}).to_string());
    assert_eq!(g.poll(&remote_id, JobKind::Video, &s).await.unwrap(), Poll::Running);
    assert_eq!(fake.seen().last().map(|s| s.path.clone()).as_deref(), Some("/v1beta/interactions/interactions%2Fx"));
}
