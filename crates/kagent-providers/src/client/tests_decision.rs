//! A decision model is refused as a chat model where the request is made (decision.md section 2), not only hidden from the lists.
use super::tests::{request_for, serve, sse_answer, store_at};
use super::*;
use crate::config::{ModelDetails, DECISION};
use crate::store::{ProviderPatch, Refused};

#[tokio::test]
async fn a_chat_request_to_a_decision_model_sends_nothing() {
    let (base, hits) = serve(sse_answer("")).await;
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), &base);
    // The roles still say chat (pinned): the kind decides.
    store
        .update("ollama", |p| {
            p.models[0].details = Some(ModelDetails { kind: DECISION.into(), ..Default::default() });
            p.models[0].roles_pinned = true;
        })
        .unwrap();
    let client = ProvidersClient::new(store.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let e = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
    assert_eq!(e.to_string(), "ollama::m is a decision model: it cannot chat");
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing was sent");
    assert!(store.usable("ollama::m").is_none());
    assert_eq!(store.unusable("ollama::m"), Some("not a chat model"));
    assert!(!store.resolve("ollama::m").unwrap().is_live());
    // Nor can the role be given to it by hand.
    let patch: ProviderPatch = serde_json::from_value(serde_json::json!({"models": [{"id": "m", "roles": ["chat"]}]})).unwrap();
    assert_eq!(store.patch("ollama", &patch, &[]).unwrap_err(), Refused::Invalid("models: 'm' is a decision model: it cannot have the role chat".into()));
}

#[test]
fn the_decision_model_of_a_reference_is_an_enabled_one_and_no_route() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), "http://127.0.0.1:1/v1");
    let why = |r: &str| store.decision_model(r).err().map(|e| e.to_string());
    assert_eq!(why("ollama::m").as_deref(), Some("ollama::m is not a decision model"));
    let set = |kind: &str, own_api: Option<&str>, enabled: bool| {
        store
            .update("ollama", |p| {
                p.models[0].details = Some(ModelDetails { kind: kind.into(), recommended_api: own_api.map(str::to_string), ..Default::default() });
                p.models[0].enabled = enabled;
            })
            .unwrap()
    };
    set(DECISION, None, true);
    assert_eq!(why("ollama::m"), None);
    set(DECISION, None, false);
    assert_eq!(why("ollama::m").as_deref(), Some("model 'ollama::m' is switched off"));
    set(DECISION, Some("systemone"), true);
    assert_eq!(why("ollama::m").as_deref(), Some("ollama::m is not a decision model"), "a provider with an API of its own for it is not asked");
    set(DECISION, None, true);
    store.update("ollama", |p| p.enabled = false).unwrap();
    assert_eq!(why("ollama::m").as_deref(), Some("provider 'ollama' is disabled"));
    store.update("ollama", |p| p.enabled = true).unwrap();
    store.set_route_source(Arc::new(|name| (name == "r").then(|| vec!["ollama::m".to_string()])));
    assert_eq!(why("route::r").as_deref(), Some("route::r is not a decision model"));
    assert!(why("nobody::x").is_some());
}
