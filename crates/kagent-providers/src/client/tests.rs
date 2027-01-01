//! The client's tests: the reducer/parse layer is tested per adapter with fixtures; the model_config
//! resolution is tested in rules.rs. Live Ollama round trip: tests/ollama.rs (KAGENT_IT=1).
use super::*;
use crate::config::{BuiltinCatalog, ModelConfigPatch};
use crate::store::ProviderStore;
use kagent_core::protocol::Message;

fn store_with_ollama(dir: &std::path::Path) -> Arc<ProviderStore> {
    let catalog: BuiltinCatalog =
        serde_json::from_str(include_str!("../../../../config/providers.builtin.json")).unwrap();
    let s = ProviderStore::load(dir.join("providers.json"), catalog, &[]).unwrap();
    s.add_from_template("ollama", None, Some("http://127.0.0.1:1/v1".into()), None, Default::default(), None)
        .unwrap();
    s.update("ollama", |p| {
        p.models.push(crate::config::ModelEntry {
            id: "m".into(),
            name: String::new(),
            enabled: true,
            roles: vec!["chat".into()],
            smart: true,
            config: ModelConfigPatch::default(),
            api_type: None,
            details: None,
            capabilities: Default::default(),
            roles_pinned: false, router_wrote: None, tags: Default::default(),
        })
    })
    .unwrap();
    Arc::new(s)
}

#[tokio::test]
async fn cancel_before_first_byte_returns_fast() {
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(store_with_ollama(dir.path()));
    let cancel = CancellationToken::new();
    cancel.cancel();
    let (tx, _rx) = mpsc::unbounded_channel();
    // Start timing after client construction: only the request path must be fast.
    let start = std::time::Instant::now();
    let r = client
        .complete(
            ModelRequest {
                model_ref: "ollama::m".into(),
                system: String::new(),
                messages: vec![Message::user("hi")],
                tools: vec![],
                options: Default::default(),
                layout: Default::default(),
            },
            tx,
            cancel,
        )
        .await;
    assert!(r.is_err());
    // Bound is generous: the box may be under load; what matters is that
    // cancellation returns without touching the network (no connect timeout).
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn unreachable_provider_errors_clearly() {
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(store_with_ollama(dir.path()));
    let (tx, _rx) = mpsc::unbounded_channel();
    let r = client
        .complete(
            ModelRequest {
                model_ref: "ollama::m".into(),
                system: String::new(),
                messages: vec![Message::user("hi")],
                tools: vec![],
                options: Default::default(),
                layout: Default::default(),
            },
            tx,
            CancellationToken::new(),
        )
        .await;
    assert!(r.is_err());
    let err = r.unwrap_err();
    assert!(format!("{err:#}").contains("failed"));
}

/// A server on a free local port that answers every request with `response` (a whole HTTP response) and counts them.
pub(crate) async fn serve(response: String) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let (base, hits, _) = serve_seen(response).await;
    (base, hits)
}

/// `serve`, and the requests it got (the head and the body of each, as text).
pub(crate) async fn serve_seen(response: String) -> (String, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let record = seen.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let response = response.clone();
            let record = record.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let mut got = 0;
                // Read until the whole request (headers and the body of its Content-Length) is in.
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
                record.lock().unwrap().push(String::from_utf8_lossy(&buf[..got]).to_string());
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (base, hits, seen)
}

#[tokio::test]
async fn a_local_server_cannot_send_a_prompt_on_to_another_address() {
    let (target, hits) = serve(sse_answer("")).await;
    for status in ["307 Temporary Redirect", "308 Permanent Redirect", "302 Found"] {
        let (base, first) = serve(format!("HTTP/1.1 {status}\r\nlocation: {target}/chat/completions\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")).await;
        let dir = tempfile::tempdir().unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let err = ProvidersClient::new(store_at(dir.path(), &base)).complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
        assert!(format!("{err:#}").contains("answered with a redirect (HTTP 30"), "{err:#}");
        assert_eq!((first.load(std::sync::atomic::Ordering::SeqCst), hits.load(std::sync::atomic::Ordering::SeqCst)), (1, 0), "{status}");
    }
}

pub(crate) fn request_for(model_ref: &str) -> ModelRequest {
    ModelRequest { model_ref: model_ref.into(), system: String::new(), messages: vec![Message::user("hi")], tools: vec![], options: Default::default(), layout: Default::default() }
}

/// An OpenAI-style streamed answer with a usage chunk.
pub(crate) fn sse_answer(extra_headers: &str) -> String {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: {\"choices\":[{\"delta\":{}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\ndata: [DONE]\n\n";
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n{extra_headers}content-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

pub(crate) fn store_at(dir: &std::path::Path, base: &str) -> Arc<ProviderStore> {
    let s = store_with_ollama(dir);
    s.update("ollama", |p| {
        p.api.base_url = base.to_string();
        p.api.api_type = ApiType::OpenaiChatCompletions;
    })
    .unwrap();
    s
}

#[derive(Default)]
struct Counted(std::sync::Mutex<Vec<CountedRow>>);
type CountedRow = (String, String, kagent_core::model::CallSource, u64, u64);
impl UsageSink for Counted {
    fn counted(&self, provider: &str, model: &str, source: kagent_core::model::CallSource, usage: &kagent_core::protocol::Usage) {
        self.0.lock().unwrap().push((provider.into(), model.into(), source, usage.input_tokens, usage.output_tokens));
    }
    fn observed(&self, _provider: &str, _observation: crate::usage::Observation) {}
}

#[tokio::test]
async fn an_answer_that_ends_well_is_counted_with_its_source() {
    let (base, _) = serve(sse_answer("")).await;
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Counted::default());
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let r = kagent_core::model::CALL_SOURCE.scope(kagent_core::model::CallSource::Task, client.complete(request_for("ollama::m"), tx, CancellationToken::new())).await.unwrap();
    assert_eq!(r.text, "hello");
    assert_eq!(*sink.0.lock().unwrap(), vec![("ollama".to_string(), "m".to_string(), kagent_core::model::CallSource::Task, 12, 5)]);
    let (tx, _rx) = mpsc::unbounded_channel();
    client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
    assert_eq!(sink.0.lock().unwrap()[1].2, kagent_core::model::CallSource::Other, "outside a turn the source is other");
}

#[tokio::test]
async fn a_failed_request_is_not_counted() {
    let body = "{\"error\":{\"message\":\"bad\"}}";
    let (base, _) = serve(format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Counted::default());
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    assert!(client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.is_err());
    assert!(sink.0.lock().unwrap().is_empty());
}

#[derive(Default)]
struct Seen(std::sync::Mutex<Vec<(String, crate::usage::Observation)>>);
impl UsageSink for Seen {
    fn counted(&self, _p: &str, _m: &str, _s: kagent_core::model::CallSource, _u: &kagent_core::protocol::Usage) {}
    fn observed(&self, provider: &str, observation: crate::usage::Observation) {
        self.0.lock().unwrap().push((provider.into(), observation));
    }
}

#[tokio::test]
async fn the_limits_of_a_good_answer_are_read_from_its_headers() {
    // FIXTURE: from documentation, not recorded (OpenAI-style rate-limit headers).
    let (base, _) = serve(sse_answer("x-ratelimit-limit-requests: 60\r\nx-ratelimit-remaining-requests: 59\r\nx-ratelimit-reset-requests: 1s\r\nset-cookie: session=SECRET\r\n")).await;
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Seen::default());
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
    let seen = sink.0.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].0.as_str(), seen[0].1.status), ("ollama", 200));
    assert_eq!(seen[0].1.limits.len(), 1);
    assert_eq!((seen[0].1.limits[0].used, seen[0].1.limits[0].total), (Some(1), Some(60)));
    assert!(!format!("{:?}", seen[0].1).contains("SECRET"), "only the rate-limit headers are kept");
}

#[tokio::test]
async fn the_limits_of_a_429_are_read_from_its_headers_and_body_on_every_try() {
    // FIXTURE: from documentation, not recorded (OpenAI's rate_limit_exceeded message, retry-after).
    let body = r#"{"error":{"message":"Rate limit reached for gpt-4 on requests per min (RPM): Limit 3, Used 3, Requested 1. Please try again in 20s.","type":"requests","code":"rate_limit_exceeded"}}"#;
    let (base, hits) = serve(format!("HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\nretry-after: 20\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Seen::default());
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
    assert!(format!("{err:#}").contains("429"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3, "the retries are unchanged");
    let seen = sink.0.lock().unwrap();
    assert_eq!(seen.len(), 3, "every response is seen, failures too");
    assert!(seen.iter().all(|(_, o)| o.status == 429 && o.limits.len() == 1 && o.limits[0].id == "rpm" && o.limits[0].level == crate::usage::Level::Out));
}


#[test]
fn the_adapter_and_the_path_follow_the_model_not_the_provider() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), "http://127.0.0.1:1/v1");
    let url = |s: &ProviderStore| ProvidersClient::endpoint(&s.resolve("ollama::m").unwrap());
    assert_eq!(url(&store), "http://127.0.0.1:1/v1/chat/completions");
    for (api, tail) in [(ApiType::OpenaiResponses, "/v1/responses"), (ApiType::AnthropicMessages, "/v1/messages")] {
        store.update("ollama", |p| p.models[0].api_type = Some(api)).unwrap();
        assert!(url(&store).ends_with(tail), "{}", url(&store));
        let r = store.resolve("ollama::m").unwrap();
        let (body, _) = ProvidersClient::build(&r, &request_for("ollama::m"));
        assert_eq!(body["model"], "m");
        assert_eq!(body.get("input").is_some(), api == ApiType::OpenaiResponses, "the body is the responses body only for that type");
        assert_eq!(body.get("max_tokens").is_some(), api == ApiType::AnthropicMessages);
    }
    assert_eq!(store.provider("ollama").unwrap().api.api_type, ApiType::OpenaiChatCompletions, "the provider keeps its own");
}

/// FIXTURE: from documentation, not recorded: a streamed `generateContent` answer.
fn gemini_answer() -> String {
    let body = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"hel\"}]}}]}\r\n\r\ndata: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"lo\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":7,\"candidatesTokenCount\":2}}\r\n\r\n";
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

#[tokio::test]
async fn a_gemini_model_is_called_on_its_path_with_the_key_the_provider_says() {
    let (base, _, seen) = serve_seen(gemini_answer()).await;
    for (auth, header) in [(None, "authorization: bearer sekret-key"), (Some(Auth::XGoogApiKey), "x-goog-api-key: sekret-key")] {
        let dir = tempfile::tempdir().unwrap();
        let store = store_at(dir.path(), &base);
        store.update("ollama", |p| {
            p.api_key = "sekret-key".into();
            p.api.auth = auth;
            p.models[0].api_type = Some(ApiType::GeminiGenerateContent);
        })
        .unwrap();
        let client = ProvidersClient::new(store);
        let (tx, _rx) = mpsc::unbounded_channel();
        let r = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
        assert_eq!((r.text.as_str(), r.usage.input_tokens, r.usage.output_tokens), ("hello", 7, 2));
        let req = seen.lock().unwrap().last().unwrap().to_lowercase();
        assert!(req.starts_with("post /v1/models/m:streamgeneratecontent?alt=sse "), "{req}");
        assert!(req.contains(header), "{header}: {req}");
        assert_eq!(req.contains("x-goog-api-key"), auth.is_some() && header.starts_with("x-goog"), "only the chosen header carries the key");
    }
}

/// FIXTURE: from documentation, not recorded: OpenCode's and OpenRouter's usage chunk with `cost` and `opencode.billing_source`.
fn costed_answer() -> String {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[{\"delta\":{}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5,\"cost\":0.00042,\"opencode\":{\"billing_source\":\"balance\"}}}\n\ndata: [DONE]\n\n";
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

#[derive(Default)]
struct Costs(std::sync::Mutex<Vec<kagent_core::protocol::Usage>>);
impl UsageSink for Costs {
    fn counted(&self, _p: &str, _m: &str, _s: kagent_core::model::CallSource, usage: &kagent_core::protocol::Usage) {
        self.0.lock().unwrap().push(usage.clone());
    }
    fn observed(&self, _p: &str, _o: crate::usage::Observation) {}
}

#[tokio::test]
async fn the_cost_an_answer_reports_reaches_the_counters_and_none_is_made_up() {
    for (answer, cost, billed) in [(costed_answer(), Some(0.00042), Some("balance")), (sse_answer(""), None, None)] {
        let (base, _) = serve(answer).await;
        let dir = tempfile::tempdir().unwrap();
        let sink = Arc::new(Costs::default());
        let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
        let (tx, _rx) = mpsc::unbounded_channel();
        client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap();
        let u = sink.0.lock().unwrap()[0].clone();
        assert_eq!((u.input_tokens, u.cost, u.billing_source.as_deref()), (12, cost, billed));
    }
}

#[test]
fn the_default_auth_follows_the_api_and_the_address() {
    let api = |t, url: &str, auth| (crate::config::ApiConfig { api_type: t, base_url: url.into(), headers: Default::default(), auth, routing: None }, t);
    for (t, url, auth, want) in [
        (ApiType::GeminiGenerateContent, "https://generativelanguage.googleapis.com/v1beta", None, Auth::XGoogApiKey),
        (ApiType::GeminiGenerateContent, "https://opencode.ai/inference/google/v1beta", None, Auth::Bearer),
        (ApiType::GeminiGenerateContent, "https://gw.example/v1beta", Some(Auth::XGoogApiKey), Auth::XGoogApiKey),
        (ApiType::AnthropicMessages, "https://api.anthropic.com", None, Auth::XApiKey),
        (ApiType::OpenaiChatCompletions, "https://generativelanguage.googleapis.com/v1beta/openai", None, Auth::Bearer),
    ] {
        let (a, t) = api(t, url, auth);
        assert_eq!(Auth::of(&a, t), want, "{url}");
    }
}

#[tokio::test]
async fn a_403_on_a_free_model_of_opencode_is_that_reason_and_not_a_bad_key() {
    use kagent_core::agent::notice::ErrorClass;
    let body = r#"{"error":{"message":"forbidden"}}"#;
    let (base, hits, seen) = serve_seen(format!("HTTP/1.1 403 Forbidden\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), &base);
    store.update("ollama", |p| {
        p.api_key = "sekret-key".into();
        p.models[0].details = Some(crate::config::ModelDetails { kind: "chat".into(), free: true, gated: true, ..Default::default() });
    })
    .unwrap();
    let client = ProvidersClient::new(store.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.starts_with("free only inside OpenCode"), "{err}");
    assert_eq!(ErrorClass::of(&err), ErrorClass::Other, "not a rejected key: {err}");
    assert!(!kagent_core::compact::is_capacity_error(&err), "{err}");
    assert!(!err.contains("sekret-key"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "not retried");
    // Nothing of another product is sent: no user agent that names one, no client headers.
    let req = seen.lock().unwrap()[0].to_lowercase();
    assert!(!req.contains("opencode") && !req.contains("x-opencode") && !req.contains("user-agent: opencode"), "{req}");
    // The same 403 on a paid model is what it says.
    store.update("ollama", |p| p.models[0].details = None).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = format!("{:#}", client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err());
    assert!(err.starts_with("provider error 403"), "{err}");
}

/// A free model that a Test unlocked and that later answers 403 is locked again, in a turn as in a test (models.md section 15).
#[tokio::test]
async fn an_unlocked_free_model_that_answers_403_is_locked_again_and_another_failure_does_not_lock_it() {
    let gated = |free_answered| Some(crate::config::ModelDetails { kind: "chat".into(), free: true, gated: true, free_answered: Some(free_answered), ..Default::default() });
    let status_of = |store: &ProviderStore| store.resolve("ollama::m").unwrap();
    for (answer, locked_after) in [("403 Forbidden", true), ("400 Bad Request", false)] {
        let body = r#"{"error":{"message":"no"}}"#;
        let (base, _) = serve(format!("HTTP/1.1 {answer}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store_at(dir.path(), &base);
        store.update("ollama", |p| p.models[0].details = gated(true)).unwrap();
        assert_eq!(store.unusable("ollama::m"), None, "unlocked by an earlier test");
        let client = ProvidersClient::new(store.clone());
        let (tx, _rx) = mpsc::unbounded_channel();
        let err = format!("{:#}", client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err());
        assert_eq!(err.starts_with("free only inside OpenCode"), locked_after, "{answer}: {err}");
        assert_eq!(store.unusable("ollama::m"), locked_after.then_some(crate::store::FREE_LOCKED), "{answer}");
        let d = status_of(&store).model.details.unwrap();
        assert_eq!(d.free_answered, Some(!locked_after), "{answer}");
    }
}

#[test]
fn only_a_checking_model_of_anthropics_own_api_takes_no_edit_of_the_history() {
    // context.md section 6.6: the history-editing check runs on Anthropic's API for the models the documentation names (from
    // documentation, not recorded); DeepSeek's anthropic endpoint and a local model keep every edit of context.md section 4.
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_ollama(dir.path());
    store.add_from_template("anthropic", None, None, Some("sk-ant-test-0000".into()), Default::default(), None).unwrap();
    let deepseek = store.add_from_template("deepseek", None, None, Some("sk-test-0000".into()), Default::default(), None).unwrap().id;
    let row = |id: &str| crate::config::ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() };
    store.update("anthropic", |p| p.models.extend([row("claude-fable-5-2"), row("claude-opus-4-8")])).unwrap();
    let client = ProvidersClient::new(store.clone());
    assert!(client.history_rules("anthropic::claude-fable-5-2").append_only);
    assert!(!client.history_rules("anthropic::claude-opus-4-8").append_only, "a model without the check");
    assert!(!client.history_rules("ollama::m").append_only);
    assert!(!client.history_rules("nobody::x").append_only, "a reference that does not resolve");
    store.update(&deepseek, |p| p.models.push(row("claude-fable-5-2"))).unwrap();
    assert!(!client.history_rules(&format!("{deepseek}::claude-fable-5-2")).append_only, "the same id on DeepSeek's endpoint keeps today's behaviour");
}
