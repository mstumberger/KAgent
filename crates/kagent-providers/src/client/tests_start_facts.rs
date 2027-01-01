//! The facts of a server on this machine are read when the daemon starts (local-models.md section 13E.2a). Fakes on loopback only; a provider at
//! any other address is checked through `start_targets` (nothing is sent there, no test touches the network). FIXTURES: from the diagnosis of
//! 2026-12-23, not recorded.
use super::tests::request_for;
use super::tests_llama::{fake, owner_store, props};
use super::*;
use crate::config::Machine;

async fn ask(client: &ProvidersClient, model_ref: &str) -> anyhow::Result<ModelResponse> {
    let (tx, _rx) = mpsc::unbounded_channel();
    client.complete(request_for(model_ref), tx, CancellationToken::new()).await
}

#[tokio::test]
async fn the_first_request_after_a_start_already_uses_the_servers_window_and_output_limit() {
    let (base, f) = fake(16_384, Some(props(16_384))).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "k", Default::default());
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 32_768, "before the read: the default rule");
    client.read_facts_at_start().await;
    let c = store.resolve("custom::m").unwrap().config;
    assert_eq!((c.context_window, c.max_output_tokens), (16_384, 4_096), "read at start, before any chat request");
    assert!(f.bodies.lock().unwrap().is_empty(), "no chat request was sent by the read");
    ask(&client, "custom::m").await.unwrap();
    assert_eq!(f.bodies.lock().unwrap()[0]["max_tokens"], 4_096, "the first request is sized by the server's word");
    let gets = f.gets();
    assert_eq!(gets.len(), 1, "one GET in all: the first use finds the answer fresh: {gets:?}");
    assert!(gets[0].starts_with("GET /props ") && !gets[0].contains("model=") && gets[0].to_ascii_lowercase().contains("authorization: bearer k"), "the start read names no model, same key as on first use: {}", gets[0]);
}

#[tokio::test]
async fn a_client_that_was_not_asked_for_facts_reads_nothing_at_start() {
    let (base, f) = fake(16_384, Some(props(16_384))).await;
    let dir = tempfile::tempdir().unwrap();
    ProvidersClient::new(owner_store(dir.path(), &base, "", Default::default())).read_facts_at_start().await;
    assert!(f.gets().is_empty());
}

#[tokio::test]
async fn a_server_that_is_down_at_start_fails_nothing_and_is_read_on_first_use() {
    // Not up at all: a closed port.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}/v1", closed.local_addr().unwrap());
    drop(closed);
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &dead, "", Default::default());
    ProvidersClient::new(store.clone()).with_server_facts().read_facts_at_start().await;
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 32_768, "the default rule stays");
    // Up but not answering `/props` yet (a 404), then answering: the read at start left nothing behind, so the first request reads it at once.
    let (base, f) = fake(16_384, None).await;
    let dir2 = tempfile::tempdir().unwrap();
    let store2 = owner_store(dir2.path(), &base, "", Default::default());
    let client = ProvidersClient::new(store2.clone()).with_server_facts();
    client.read_facts_at_start().await;
    assert_eq!(f.gets().len(), 1);
    assert_eq!(store2.resolve("custom::m").unwrap().config.context_window, 32_768);
    *f.props.lock().unwrap() = Some(props(16_384));
    ask(&client, "custom::m").await.unwrap();
    assert_eq!(f.gets().len(), 2, "the failed read at start did not hold the first use back for a minute");
    assert_eq!(store2.resolve("custom::m").unwrap().config.context_window, 16_384);
}

#[tokio::test]
async fn only_loopback_servers_are_read_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), "http://127.0.0.1:9/v1", "", Default::default());
    let add = |name: &str, base: &str| {
        let p = store.add_from_template("custom", Some(name.into()), Some(base.to_string()), Some(String::new()), Default::default(), Some(ApiType::OpenaiChatCompletions)).unwrap();
        store.update(&p.id, |p| p.models.push(crate::config::ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() })).unwrap();
        p.id
    };
    let loopback_id = "custom".to_string();
    let others: Vec<String> = ["http://192.0.2.7:8080/v1", "http://10.1.2.3:1234/v1", "http://llama.localhost:8080/v1", "https://api.example.com/v1", "http://0.0.0.0:8080/v1", "http://[2001:db8::1]:8080/v1"].iter().enumerate().map(|(i, b)| add(&format!("other{i}"), b)).collect();
    let v6 = add("v6", "http://[::1]:8080/v1");
    let named = add("named", "http://localhost:8080/v1");
    let disabled = add("off", "http://127.0.0.2:8080/v1");
    store.update(&disabled, |p| p.enabled = false).unwrap();
    let router = add("router", "http://127.0.0.3:8080/v1");
    store.update(&router, |p| p.machine = Some(Machine::Kagent)).unwrap();
    let tmpl = add("tmpl", "http://127.0.0.5:8080/v1");
    store.update(&tmpl, |p| p.template_id = crate::local::ROUTER_TEMPLATE.into()).unwrap();
    let ollama = add("ollama", "http://127.0.0.4:11434");
    store.update(&ollama, |p| p.api.api_type = ApiType::OllamaNative).unwrap();
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    let targets = client.start_targets();
    let mut want = vec![format!("{loopback_id}::m"), format!("{v6}::m"), format!("{named}::m")];
    want.sort();
    let mut got = targets.clone();
    got.sort();
    assert_eq!(got, want, "loopback literals and localhost only; not a LAN or documentation address, a *.localhost name, 0.0.0.0, a router, a disabled provider or the native Ollama API; others: {others:?}");
}

#[tokio::test]
async fn a_model_is_local_chat_when_its_server_is_on_this_machine_or_kagents_own_router() {
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), "http://127.0.0.1:9/v1", "", Default::default());
    assert!(store.is_local_chat("custom::m"), "a chat completions server at a loopback address");
    assert!(!store.is_local_chat("custom::nope") && !store.is_local_chat("nobody::m"), "a ref that does not resolve");
    let far = store.add_from_template("custom", Some("far".into()), Some("https://api.example.com/v1".into()), Some(String::new()), Default::default(), Some(ApiType::OpenaiChatCompletions)).unwrap();
    store.update(&far.id, |p| p.models.push(crate::config::ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() })).unwrap();
    assert!(!store.is_local_chat(&format!("{}::m", far.id)), "a hosted provider keeps the time note as before");
    store.update("custom", |p| p.api.api_type = ApiType::OllamaNative).unwrap();
    assert!(!store.is_local_chat("custom::m"), "the native Ollama API is not chat completions");
    store.update("custom", |p| {
        p.api.api_type = ApiType::OpenaiChatCompletions;
        p.api.base_url = "https://example.invalid/v1".into();
        p.machine = Some(Machine::Kagent);
    })
    .unwrap();
    assert!(store.is_local_chat("custom::m"), "KAgent's own llama.cpp router, whatever address it has now");
}

#[tokio::test]
async fn the_read_at_start_never_names_a_model_so_a_router_cannot_load_one() {
    // A router: its own `/props` says window 0 (and a template fact); `/props?model=m` is the model's.
    let (base, f) = fake(16_384, Some(serde_json::json!({"default_generation_settings": {"n_ctx": 0}, "chat_template_caps": {"reasoning_effort_levels": ["low"]}}))).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    client.read_facts_at_start().await;
    let gets = f.gets();
    assert_eq!(gets.len(), 1, "{gets:?}");
    assert!(!gets.iter().any(|g| g.contains("model=")), "no GET names a model at start: {gets:?}");
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 32_768, "an answer without a window records nothing");
    assert!(client.store.facts.due("custom", "m"), "nothing is held back for the model's own read");
    *f.props.lock().unwrap() = Some(props(16_384));
    ask(&client, "custom::m").await.unwrap();
    assert!(f.gets()[1].starts_with("GET /props?model=m&autoload=false "), "the first request reads per model: {:?}", f.gets());
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 16_384);
}
