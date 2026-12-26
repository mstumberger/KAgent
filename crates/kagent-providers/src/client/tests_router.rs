//! A request to KAgent's own llama.cpp router (local-models.md section 13.6) against a loopback fake that speaks what the router was
//! observed to answer: `GET /models` with a status per model, a chat request that blocks while the model loads, `500 proxy error` once
//! after a model process died, `400 model 'Z' not found`. The hook stands in for the daemon. No real router, no network.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::tests::{request_for, sse_answer};
use super::*;
use crate::router::{Access, InFlight, LocalRouter};
use crate::store::RouterModel;

/// One scripted answer to a chat request: how long the model loads first, then the raw response.
struct Answer {
    load: Duration,
    raw: String,
}

#[derive(Default)]
struct Fake {
    status: Mutex<String>,
    answers: Mutex<Vec<Answer>>,
    chats: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

fn error(status: &str, message: &str) -> String {
    let body = serde_json::json!({"error": {"code": 500, "message": message, "type": "server_error"}}).to_string();
    format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = vec![0u8; 65536];
    let mut got = 0;
    loop {
        let n = sock.read(&mut buf[got..]).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        got += n;
        let text = String::from_utf8_lossy(&buf[..got]).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let len = text[..end].to_ascii_lowercase().split("content-length:").nth(1).and_then(|r| r.lines().next()).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            if got >= end + 4 + len {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf[..got]).to_string()
}

/// The fake router; its root (without `/v1`).
async fn fake(answers: Vec<Answer>) -> (String, Arc<Fake>) {
    let f = Arc::new(Fake { status: Mutex::new("unloaded".into()), answers: Mutex::new(answers), ..Default::default() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    let state = f.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let f = state.clone();
            tokio::spawn(async move {
                let req = read_request(&mut sock).await;
                f.seen.lock().unwrap().push(req.clone());
                let raw = if req.starts_with("GET /v1/models") {
                    let body = r#"{"data":[{"id":"m"}]}"#;
                    format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else if req.starts_with("GET /models") {
                    let body = serde_json::json!({"data": [{"id": "m", "status": {"value": *f.status.lock().unwrap()}}]}).to_string();
                    format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else {
                    f.chats.fetch_add(1, Ordering::SeqCst);
                    let a = { f.answers.lock().unwrap().remove(0) };
                    if !a.load.is_zero() {
                        *f.status.lock().unwrap() = "loading".into();
                        tokio::time::sleep(a.load).await;
                    }
                    *f.status.lock().unwrap() = "loaded".into();
                    a.raw
                };
                let _ = sock.write_all(raw.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (root, f)
}

/// The daemon's side: where the router answers, its key, and the requests in flight.
struct Hook {
    access: Access,
    begun: AtomicUsize,
    in_flight: Arc<AtomicUsize>,
    /// From the second `ensure` on: where a router started again (after a crash) answers.
    then: std::sync::Mutex<Option<Access>>,
    ensured: AtomicUsize,
}

struct Guard(Arc<AtomicUsize>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl LocalRouter for Hook {
    async fn ensure(&self) -> anyhow::Result<Access> {
        let later = self.ensured.fetch_add(1, Ordering::SeqCst) > 0;
        Ok(later.then(|| self.then.lock().unwrap().clone()).flatten().unwrap_or_else(|| self.access.clone()))
    }

    async fn begin(&self) -> anyhow::Result<InFlight> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        Ok(InFlight(Box::new(Guard(self.in_flight.clone()))))
    }

    /// The daemon's presets here: `m` only.
    fn admits(&self, model: &str) -> anyhow::Result<()> {
        if model == "m" { Ok(()) } else { anyhow::bail!("{model} is not a model of KAgent's router") }
    }
}

/// A store with KAgent's router provider (its stored address is stale: the hook's is used) and the hook set.
fn store_with_router(dir: &std::path::Path, root: &str) -> (Arc<ProviderStore>, Arc<Hook>) {
    let store = Arc::new(ProviderStore::load(dir.join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let p = store.put_kagent_router(&[RouterModel { id: "m".into(), roles: vec!["chat".into()], context: 65536 }]).unwrap();
    assert_eq!(p.id, "local");
    let hook = Arc::new(Hook { access: Access { base_url: format!("{root}/v1"), key: "router-test-key".into() }, begun: AtomicUsize::new(0), in_flight: Arc::new(AtomicUsize::new(0)), then: Default::default(), ensured: AtomicUsize::new(0) });
    store.set_local_router(hook.clone());
    (store, hook)
}

fn statuses(rx: &mut mpsc::UnboundedReceiver<ModelDelta>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(d) = rx.try_recv() {
        if let ModelDelta::Status(s) = d {
            out.push(s);
        }
    }
    out
}

#[tokio::test]
async fn the_first_request_waits_while_the_model_loads_and_says_loading_once() {
    let (root, f) = fake(vec![Answer { load: Duration::from_millis(4500), raw: sse_answer("") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, hook) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let answer = client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap();
    assert_eq!(answer.text, "hello");
    assert_eq!(statuses(&mut rx), vec!["loading m".to_string()], "said once, not at every poll");
    assert_eq!(f.chats.load(Ordering::SeqCst), 1, "a load is waited for, never asked again");
    let seen = f.seen.lock().unwrap().clone();
    assert!(seen.iter().filter(|r| r.starts_with("POST /v1/chat/completions")).all(|r| r.to_ascii_lowercase().contains("authorization: bearer router-test-key")), "the key comes from the daemon at request time");
    assert!(seen.iter().any(|r| r.starts_with("GET /models")), "the status is read from /models");
    assert!(!seen.iter().any(|r| r.contains("/slots")), "never /slots: it keeps a model awake");
    assert_eq!((hook.begun.load(Ordering::SeqCst), hook.in_flight.load(Ordering::SeqCst)), (1, 0), "in flight while it ran, not after");
}

#[tokio::test]
async fn a_model_that_was_not_ready_is_asked_once_more_and_a_second_failure_ends_the_request() {
    let (root, f) = fake(vec![Answer { load: Duration::ZERO, raw: error("500 Internal Server Error", "proxy error: Could not establish connection") }, Answer { load: Duration::ZERO, raw: sse_answer("") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, mut rx) = mpsc::unbounded_channel();
    assert_eq!(client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap().text, "hello");
    assert_eq!(statuses(&mut rx), vec!["the local model was not ready: asking again".to_string()]);
    assert_eq!(f.chats.load(Ordering::SeqCst), 2);

    let (root, f) = fake(vec![Answer { load: Duration::ZERO, raw: error("500 Internal Server Error", "model name=m failed to load") }, Answer { load: Duration::ZERO, raw: error("500 Internal Server Error", "model name=m failed to load") }, Answer { load: Duration::ZERO, raw: sse_answer("") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.contains("provider error 500") && err.contains("failed to load"), "{err}");
    assert_eq!(f.chats.load(Ordering::SeqCst), 2, "once more, not three times");
}

#[tokio::test]
async fn a_model_the_router_does_not_have_is_named_and_not_asked_again() {
    let (root, f) = fake(vec![Answer { load: Duration::ZERO, raw: error("400 Bad Request", "model 'm' not found") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert_eq!(err, "m is not in the library of Local (llama.cpp) (HTTP 400)");
    assert_eq!(f.chats.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_router_waits_at_least_three_minutes_for_the_start_and_without_the_daemon_it_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    store.put_kagent_router(&[RouterModel { id: "m".into(), roles: vec!["chat".into()], context: 8192 }]).unwrap();
    let client = ProvidersClient::new(store.clone()).with_start_limit(Duration::from_millis(300));
    assert_eq!(client.start_limit(&store.resolve("local::m").unwrap()), Some(crate::router::START_LIMIT), "a load takes 25 to 40 s, a big one longer");
    let id = store.add_from_template("llama-router", Some("Box".into()), Some("https://box.example.net/v1".into()), None, Default::default(), None).unwrap().id;
    let row = store.kagent_router().unwrap().models[0].clone();
    store.update(&id, |p| p.models.push(row)).unwrap();
    let remote = ProvidersClient::new(store.clone());
    assert_eq!(remote.start_limit(&store.resolve(&format!("{id}::m")).unwrap()), Some(crate::router::START_LIMIT), "a remote router too");
    // No hook (a process without the daemon's router): refused before anything is sent.
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.contains("KAgent's local router is not available"), "{err}");
}

/// A listener that only counts the connections it gets.
async fn counting() -> (u16, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(sock);
        }
    });
    (port, hits)
}

#[tokio::test]
async fn a_saved_router_address_is_never_dialled_and_every_provider_call_reaches_the_live_one() {
    // A providers.json an older build wrote: KAgent's router with the port it had then. Another program listens there now.
    let (stale, stale_hits) = counting().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("providers.json");
    {
        let s = ProviderStore::load(&file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        s.put_kagent_router(&[RouterModel { id: "m".into(), roles: vec!["embedding".into()], context: 8192 }]).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap().replace("http://127.0.0.1:0/v1", &format!("http://127.0.0.1:{stale}/v1"));
    std::fs::write(&file, text).unwrap();
    let store = Arc::new(ProviderStore::load(&file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let saved = store.kagent_router().unwrap();
    assert_eq!(saved.api.base_url, crate::router::UNREACHED, "the stale port is read as the placeholder");
    // Unreached: refused before anything is sent.
    let http = reqwest::Client::new();
    let e = format!("{:#}", crate::embeddings::embed(&http, &saved, "m", &["memory text".into()]).await.unwrap_err());
    assert!(e.contains("was not reached"), "{e}");
    let e = format!("{:#}", crate::discovery::fetch_models(&saved).await.unwrap_err());
    assert!(e.contains("was not reached"), "{e}");
    let mut resolved = store.resolve("local::m").unwrap();
    assert!(store.reach(&mut resolved).await.is_err(), "no daemon hook: refused");
    assert_eq!(stale_hits.load(Ordering::SeqCst), 0, "the program on the old port got nothing");
    // With the daemon's hook: the live address and the key, for the model and for the provider's own list.
    let (root, f) = fake(vec![]).await;
    let hook = Arc::new(Hook { access: Access { base_url: format!("{root}/v1"), key: "router-test-key".into() }, begun: AtomicUsize::new(0), in_flight: Arc::new(AtomicUsize::new(0)), then: Default::default(), ensured: AtomicUsize::new(0) });
    store.set_local_router(hook.clone());
    let mut resolved = store.resolve("local::m").unwrap();
    let flight = store.reach(&mut resolved).await.unwrap();
    assert!(flight.is_some() && resolved.provider.api.base_url == format!("{root}/v1") && resolved.provider.api_key == "router-test-key");
    let mut p = store.kagent_router().unwrap();
    let _f = store.reach_provider(&mut p).await.unwrap();
    let _ = crate::discovery::fetch_models(&p).await;
    assert!(f.seen.lock().unwrap().iter().any(|r| r.starts_with("GET /v1/models") && r.to_ascii_lowercase().contains("authorization: bearer router-test-key")));
    assert_eq!(store.kagent_router().unwrap().api.base_url, crate::router::UNREACHED, "the live address is not saved");
    assert_eq!(stale_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_one_retry_goes_to_the_address_the_router_answers_at_after_a_crash() {
    // The old address: its model process died (a proxy error). The router was started again at a new address with a new key.
    let (old, f_old) = fake(vec![Answer { load: Duration::ZERO, raw: error("500 Internal Server Error", "proxy error: Could not establish connection") }]).await;
    let (new, f_new) = fake(vec![Answer { load: Duration::ZERO, raw: sse_answer("") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, hook) = store_with_router(dir.path(), &old);
    *hook.then.lock().unwrap() = Some(Access { base_url: format!("{new}/v1"), key: "the-new-key".into() });
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    assert_eq!(client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap().text, "hello");
    assert_eq!((f_old.chats.load(Ordering::SeqCst), f_new.chats.load(Ordering::SeqCst)), (1, 1), "the retry went to the new address");
    assert!(f_new.seen.lock().unwrap().iter().filter(|r| r.starts_with("POST /v1/chat/completions")).all(|r| r.to_ascii_lowercase().contains("authorization: bearer the-new-key")));
    assert_eq!(hook.in_flight.load(Ordering::SeqCst), 0, "both flights ended");
}

#[tokio::test]
async fn a_busy_router_is_reached_again_before_it_is_asked_again() {
    // A general 503 (not one of the router's own answers) is asked again after a pause: by then the router may answer elsewhere.
    let (old, f_old) = fake(vec![Answer { load: Duration::ZERO, raw: error("503 Service Unavailable", "busy") }]).await;
    let (new, f_new) = fake(vec![Answer { load: Duration::ZERO, raw: sse_answer("") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, hook) = store_with_router(dir.path(), &old);
    *hook.then.lock().unwrap() = Some(Access { base_url: format!("{new}/v1"), key: "the-new-key".into() });
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    assert_eq!(client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap().text, "hello");
    assert_eq!((f_old.chats.load(Ordering::SeqCst), f_new.chats.load(Ordering::SeqCst)), (1, 1), "the resend went to the address reached again");
    assert_eq!((hook.begun.load(Ordering::SeqCst), hook.in_flight.load(Ordering::SeqCst)), (2, 0), "one flight at a time, both ended");
}

/// A streamed answer with a chosen body (the failing shapes of the router: 200 with an empty or an error stream).
fn sse_body(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

#[tokio::test]
async fn a_200_with_an_empty_stream_is_an_empty_answer_the_loop_asks_again() {
    // The observed failure: the router answers 200 and closes the stream with nothing in it. As on master, this is `Ok` with an
    // empty answer (the loop asks once more, and names the reason if the second answer is empty too).
    let (root, f) = fake(vec![Answer { load: Duration::ZERO, raw: sse_body("200 OK", "") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let out = client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap();
    assert_eq!((out.text.as_str(), out.tool_calls.len(), out.stop_reason.as_deref()), ("", 0, Some("empty")));
    assert_eq!(f.chats.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_error_event_inside_the_stream_is_surfaced_not_swallowed() {
    // A 200 stream whose only event is `{"error": ...}`: the message must reach the owner, not become an empty answer.
    let body = "data: {\"error\": {\"message\": \"cuda error: out of memory\", \"type\": \"server_error\"}}\n\n";
    let (root, f) = fake(vec![Answer { load: Duration::ZERO, raw: sse_body("200 OK", body) }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.contains("cuda error: out of memory"), "{err}");
    assert!(err.contains("Local (llama.cpp)"), "{err}");
    assert_eq!(f.chats.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_stream_that_ends_without_done_and_content_is_an_empty_answer() {
    // Headers and events that carry nothing usable, then the connection closes: the same shape, the same `Ok`.
    let body = "data: {\"choices\":[{\"delta\":{}}]}\n\n";
    let (root, _f) = fake(vec![Answer { load: Duration::ZERO, raw: sse_body("200 OK", body) }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let out = client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap();
    assert_eq!((out.text.as_str(), out.stop_reason.as_deref()), ("", Some("empty")));
}

#[tokio::test]
async fn a_404_from_the_address_is_not_called_a_missing_model() {
    let (root, _f) = fake(vec![Answer { load: Duration::ZERO, raw: error("404 Not Found", "model 'm' not found") }]).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = store_with_router(dir.path(), &root);
    let client = ProvidersClient::new(store);
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("local::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.contains("the address answered 404") && !err.contains("not in the library"), "{err}");
}

#[tokio::test]
async fn an_id_that_is_not_a_preset_of_kagents_router_is_refused_before_a_request_leaves() {
    // models-folder.md section 3: a model the router found in a cache (or anywhere but the presets) is never asked for.
    let dir = tempfile::tempdir().unwrap();
    let (root, f) = fake(vec![]).await;
    let (store, hook) = store_with_router(dir.path(), &root);
    store.update("local", |p| {
        let mut row = p.models[0].clone();
        row.id = "from-the-cache".into();
        p.models.push(row);
    }).unwrap();
    let mut resolved = store.resolve("local::from-the-cache").unwrap();
    let e = format!("{:#}", store.reach(&mut resolved).await.err().expect("refused"));
    assert!(e.contains("from-the-cache is not a model of KAgent's router"), "{e}");
    assert_eq!(hook.in_flight.load(Ordering::SeqCst), 0, "the flight ended with the refusal");
    let client = ProvidersClient::new(store.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let e = format!("{:#}", client.complete(request_for("local::from-the-cache"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(e.contains("is not a model of KAgent's router"), "{e}");
    assert_eq!(f.chats.load(Ordering::SeqCst), 0);
    assert!(f.seen.lock().unwrap().is_empty(), "nothing was sent to the router: {:?}", f.seen.lock().unwrap());
    // The preset itself is reached.
    let mut ok = store.resolve("local::m").unwrap();
    assert!(store.reach(&mut ok).await.unwrap().is_some());
}
