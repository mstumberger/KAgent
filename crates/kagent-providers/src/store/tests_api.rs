//! The API type of a model (models.md section 11).

use serde_json::json;

use super::*;

fn store(dir: &tempfile::TempDir) -> ProviderStore {
    let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    s.add_from_template("ollama", None, Some("http://127.0.0.1:1/v1".into()), None, Default::default(), None).unwrap();
    s.update("ollama", |p| {
        p.api.api_type = ApiType::OpenaiChatCompletions;
        p.models = vec![ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }];
    })
    .unwrap();
    s
}

fn patch(body: serde_json::Value) -> ProviderPatch {
    serde_json::from_value(body).unwrap()
}

#[test]
fn a_v2_file_loads_unchanged_and_a_model_follows_its_provider() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.json");
    let v2 = json!({"schemaVersion": 2, "order": ["x"], "providers": {"x": {
        "id": "x", "name": "X", "templateId": "custom", "enabled": true, "api": {"type": "openai-responses", "baseUrl": "https://x.example/v1", "headers": {}},
        "models": [{"id": "m", "name": "", "enabled": true, "roles": ["chat"], "smart": true, "config": {}}]}}});
    std::fs::write(&path, serde_json::to_vec(&v2).unwrap()).unwrap();
    let s = ProviderStore::load(&path, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let r = s.resolve("x::m").unwrap();
    assert_eq!((r.model.api_type, r.api_type()), (None, ApiType::OpenaiResponses), "the provider's type, as before");
    s.save().unwrap();
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(after["providers"]["x"]["models"][0].get("apiType").is_none(), "nothing new is written for a row that has none");
}

#[test]
fn a_model_may_name_its_api_and_go_back_to_the_providers() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let p = s.patch("ollama", &patch(json!({"models": [{"id": "m", "apiType": "openai-responses"}]})), &[]).unwrap();
    assert_eq!(p.models[0].api_type, Some(ApiType::OpenaiResponses));
    let r = s.resolve("ollama::m").unwrap();
    assert_eq!(r.api_type(), ApiType::OpenaiResponses);
    assert_eq!(r.provider.api.api_type, ApiType::OpenaiChatCompletions, "the provider is not touched");
    let view = &s.masked()[0]["models"][0];
    assert_eq!((view["apiType"].as_str(), view["effectiveApiType"].as_str()), (Some("openai-responses"), Some("openai-responses")));
    // A change of another key keeps it; null clears it.
    s.patch("ollama", &patch(json!({"models": [{"id": "m", "enabled": false}]})), &[]).unwrap();
    assert_eq!(s.provider("ollama").unwrap().models[0].api_type, Some(ApiType::OpenaiResponses));
    s.patch("ollama", &patch(json!({"models": [{"id": "m", "apiType": null}]})), &[]).unwrap();
    let view = &s.masked()[0]["models"][0];
    assert!(view["apiType"].is_null());
    assert_eq!(view["effectiveApiType"], "openai-chat-completions");
}

#[test]
fn the_rules_read_the_effective_type() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = ProviderStore::builtin_catalog().unwrap();
    catalog.model_rules = vec![crate::config::ModelRule {
        match_: crate::config::RuleMatch { model: Some("m".into()), api_type: Some("anthropic-messages".into()), ..Default::default() },
        config: ModelConfigPatch { context_window: Some(4242), ..Default::default() },
        ..Default::default()
    }];
    let s = ProviderStore::load(dir.path().join("providers.json"), catalog, &[]).unwrap();
    s.add_from_template("ollama", None, Some("http://127.0.0.1:1/v1".into()), None, Default::default(), None).unwrap();
    s.update("ollama", |p| {
        p.api.api_type = ApiType::OpenaiChatCompletions;
        p.models = vec![ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }];
    })
    .unwrap();
    let before = s.resolve("ollama::m").unwrap().config.context_window;
    assert_ne!(before, 4242, "the provider's type does not match the rule");
    s.patch("ollama", &patch(json!({"models": [{"id": "m", "apiType": "anthropic-messages"}]})), &[]).unwrap();
    assert_eq!(s.resolve("ollama::m").unwrap().config.context_window, 4242, "the model's own type does");
}

#[test]
fn another_value_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let bad: Result<ProviderPatch, _> = serde_json::from_value(json!({"models": [{"id": "m", "apiType": "soap"}]}));
    assert!(bad.is_err(), "a format the client does not speak");
    let before = s.providers();
    assert!(s.patch("ollama", &patch(json!({"models": [{"id": "nope", "apiType": "openai-responses"}]})), &[]).is_err());
    assert_eq!(s.providers(), before);
}
