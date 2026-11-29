//! A provider that does not start answering (2026-11-29: a hosted model held a request for over 100 s, answered 503, and the
//! chat said nothing for minutes while Stop did nothing): the start limit, Stop during the wait, and the line a retry says.
use super::tests::{request_for, serve, sse_answer, store_at};
use super::*;

/// A server that takes the request and never answers; the count of connections it got.
async fn silent() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = hits.clone();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            held.push(sock);
        }
    });
    (base, hits)
}

#[tokio::test]
async fn a_provider_that_does_not_start_answering_is_given_up_at_the_limit_and_not_asked_again() {
    let (base, hits) = silent().await;
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_start_limit(Duration::from_millis(300));
    let (tx, _rx) = mpsc::unbounded_channel();
    let start = std::time::Instant::now();
    let err = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("did not start answering within") && text.contains("timed out"), "{text}");
    assert!(start.elapsed() < Duration::from_secs(5), "the limit ends the wait, not the request's own 600 s: {:?}", start.elapsed());
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "a silent provider is not asked a second time");
    assert_eq!(kagent_core::agent::notice::ErrorClass::of(&text), kagent_core::agent::notice::ErrorClass::Down, "the notice says it cannot be reached");
}

#[tokio::test]
async fn stop_ends_the_wait_for_the_first_byte() {
    let (base, _) = silent().await;
    let dir = tempfile::tempdir().unwrap();
    // No start limit in play (60 s): only Stop can end this wait.
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_start_limit(Duration::from_secs(60));
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stop.cancel();
    });
    let (tx, _rx) = mpsc::unbounded_channel();
    let start = std::time::Instant::now();
    let err = client.complete(request_for("ollama::m"), tx, cancel).await.unwrap_err();
    assert_eq!(format!("{err:#}"), "cancelled");
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[tokio::test]
async fn a_local_provider_has_no_start_limit_and_a_hosted_one_has() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), "http://127.0.0.1:11434/v1");
    let client = ProvidersClient::new(store.clone());
    assert_eq!(client.start_limit(&store.resolve("ollama::m").unwrap()), None, "a local server may be loading a model");
    store.update("ollama", |p| p.api.base_url = "https://api.example.com/v1".into()).unwrap();
    assert_eq!(client.start_limit(&store.resolve("ollama::m").unwrap()), Some(START_LIMIT));
}

#[tokio::test]
async fn a_busy_provider_that_is_asked_again_says_so_to_the_owner() {
    // FIXTURE: the body is the one Gemini's OpenAI endpoint answered on 2026-11-29 (from the daemon's log).
    let body = r#"[{"error":{"code":503,"message":"This model is currently experiencing high demand. Spikes in demand are usually temporary. Please try again later.","status":"UNAVAILABLE"}}]"#;
    let (base, hits) = serve(format!("HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(store_at(dir.path(), &base));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let err = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
    assert!(format!("{err:#}").contains("high demand"), "the provider's own sentence ends the turn: {err:#}");
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
    let mut said = Vec::new();
    while let Ok(d) = rx.try_recv() {
        if let ModelDelta::Status(line) = d {
            said.push(line);
        }
    }
    assert_eq!(said.len(), 2, "one line per retry: {said:?}");
    assert!(said[0].contains("answered 503") && said[0].contains("2 of 3") && said[1].contains("3 of 3"), "{said:?}");
}

#[tokio::test]
async fn a_good_answer_says_nothing_about_retries() {
    let (base, _) = serve(sse_answer("")).await;
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_start_limit(Duration::from_secs(5));
    let (tx, mut rx) = mpsc::unbounded_channel();
    client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
    while let Ok(d) = rx.try_recv() {
        assert!(!matches!(d, ModelDelta::Status(_)));
    }
}
