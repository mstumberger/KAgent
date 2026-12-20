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

/// A keeper that records what it was asked and answers a fixed value.
struct Keeper {
    asked: std::sync::Mutex<Vec<(String, String, Option<String>)>>,
    ended: Arc<std::sync::atomic::AtomicUsize>,
    answer: Option<String>,
}

struct EndGuard(Arc<std::sync::atomic::AtomicUsize>);
impl Drop for EndGuard {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl crate::keepalive::KeepAlive for Keeper {
    fn begin(&self, base: &str, model: &str, asked: Option<&str>, _native: bool) -> crate::keepalive::Begun {
        self.asked.lock().unwrap().push((base.into(), model.into(), asked.map(String::from)));
        crate::keepalive::Begun { send: self.answer.clone(), guard: Box::new(EndGuard(self.ended.clone())) }
    }
}

fn ndjson_answer() -> String {
    let body = "{\"message\":{\"role\":\"assistant\",\"content\":\"hello\"},\"done\":false}\n{\"message\":{\"content\":\"\"},\"done\":true,\"prompt_eval_count\":3,\"eval_count\":2}\n";
    format!("HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

#[tokio::test]
async fn a_local_ollama_request_carries_the_keepers_keep_alive_and_the_keeper_is_told_when_it_ends() {
    let (base, _, seen) = super::tests::serve_seen(ndjson_answer()).await;
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), &base);
    store.update("ollama", |p| p.api.api_type = ApiType::OllamaNative).unwrap();
    let keeper = Arc::new(Keeper { asked: Default::default(), ended: Default::default(), answer: Some("600s".into()) });
    let client = ProvidersClient::new(store).with_keep_alive(keeper.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut req = request_for("ollama::m");
    req.options.keep_alive = Some("30s".into());
    client.complete(req, tx, CancellationToken::new()).await.unwrap();
    let body: serde_json::Value = serde_json::from_str(seen.lock().unwrap()[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["keep_alive"], "600s", "the native body carries what the keeper answered");
    assert_eq!(keeper.asked.lock().unwrap()[0].2.as_deref(), Some("30s"), "the caller's own value reaches the keeper");
    assert_eq!(keeper.ended.load(std::sync::atomic::Ordering::SeqCst), 1, "the guard is dropped when the request is over");
}

#[tokio::test]
async fn the_v1_route_and_a_hosted_provider_get_no_field_and_a_hosted_one_is_not_asked_at_all() {
    let (base, _, seen) = super::tests::serve_seen(sse_answer("")).await;
    let dir = tempfile::tempdir().unwrap();
    let keeper = Arc::new(Keeper { asked: Default::default(), ended: Default::default(), answer: Some("600s".into()) });
    // The OpenAI-compatible route of a local Ollama: counted, but nothing is added to the body.
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_keep_alive(keeper.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
    assert!(!seen.lock().unwrap()[0].contains("keep_alive"));
    assert_eq!(keeper.asked.lock().unwrap().len(), 1);
    // A provider that is not on this machine or network is never the keeper's business.
    let hosted = tempfile::tempdir().unwrap();
    let store = store_at(hosted.path(), &base);
    store.update("ollama", |p| p.api.base_url = "https://api.example.com/v1".into()).unwrap();
    assert!(!ProvidersClient::is_local_ollama(&store.resolve("ollama::m").unwrap()));
}

#[tokio::test]
async fn a_router_model_never_asks_the_keeper_and_never_carries_keep_alive_whatever_its_api() {
    let keeper = Arc::new(Keeper { asked: Default::default(), ended: Default::default(), answer: Some("600s".into()) });
    // A router at a loopback address, once through the OpenAI route and once even with the native API type set on it.
    for (native, answer) in [(false, sse_answer("")), (true, ndjson_answer())] {
        let (base, _, seen) = super::tests::serve_seen(answer).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store_at(dir.path(), &base);
        store
            .update("ollama", |p| {
                p.template_id = crate::local::ROUTER_TEMPLATE.into();
                if native {
                    p.api.api_type = ApiType::OllamaNative;
                }
            })
            .unwrap();
        assert!(!ProvidersClient::is_local_ollama(&store.resolve("ollama::m").unwrap()));
        let client = ProvidersClient::new(store).with_keep_alive(keeper.clone());
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut req = request_for("ollama::m");
        req.options.keep_alive = Some("30s".into());
        client.complete(req, tx, CancellationToken::new()).await.unwrap();
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|s| s.starts_with("POST")), "native={native}: {seen:?}");
        assert!(seen.iter().all(|s| !s.contains("keep_alive")), "native={native}: {seen:?}");
    }
    assert!(keeper.asked.lock().unwrap().is_empty(), "the keeper was never asked");
    assert_eq!(keeper.ended.load(std::sync::atomic::Ordering::SeqCst), 0);
}
