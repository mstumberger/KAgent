//! Schema version 3 (models.md section 15.1): the split OpenCode providers of a stored v2 file become one.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::config::Routing;

fn provider(id: &str, template: &str, key: &str, api: &str, models: &[&str]) -> Value {
    json!({"id": id, "name": id, "templateId": template, "enabled": true, "apiKey": key,
           "api": {"type": api, "baseUrl": "https://opencode.ai/zen/v1", "headers": {}},
           "models": models.iter().map(|m| json!({"id": m, "name": "", "enabled": true, "roles": ["chat"], "smart": true, "config": {"contextWindow": 1000}})).collect::<Vec<_>>()})
}

fn v2(providers: Vec<Value>) -> Value {
    let order: Vec<&str> = providers.iter().map(|p| p["id"].as_str().unwrap()).collect();
    json!({"schemaVersion": 2, "order": order, "providers": providers.iter().map(|p| (p["id"].as_str().unwrap().to_string(), p.clone())).collect::<serde_json::Map<_, _>>()})
}

fn store(dir: &tempfile::TempDir, file: &Value) -> ProviderStore {
    std::fs::write(dir.path().join("providers.json"), serde_json::to_vec_pretty(file).unwrap()).unwrap();
    ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap()
}

#[derive(Default)]
struct Sink(Mutex<Vec<String>>);
impl SecretSink for Sink {
    fn put(&self, id: &str, _key: &str) {
        self.0.lock().unwrap().push(format!("put {id}"));
    }
    fn delete(&self, id: &str) {
        self.0.lock().unwrap().push(format!("delete {id}"));
    }
}

fn owner_file() -> Value {
    v2(vec![
        provider("gemini", "gemini", "g-key", "openai-chat-completions", &["gemini-3.8-flash"]),
        provider("opencode-zen-chat", "opencode-zen-chat", "oc-key", "openai-chat-completions", &["kimi-k3", "big-pickle"]),
        provider("opencode-zen-messages", "opencode-zen-messages", "oc-key", "anthropic-messages", &["claude-fable-5"]),
        provider("opencode-zen-responses", "opencode-zen-responses", "oc-key", "openai-responses", &["gpt-5.6-sol", "kimi-k3"]),
        provider("opencode-go-chat", "opencode-go-chat", "oc-key", "openai-chat-completions", &["glm-5.3"]),
        provider("opencode-go-responses", "opencode-go-responses", "", "openai-responses", &["grok-4.6"]),
    ])
}

#[test]
fn six_providers_with_one_key_become_two_and_nothing_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, &owner_file());
    let sink = Arc::new(Sink::default());
    s.set_secret_sink(sink.clone());
    let m = s.migrate().unwrap();
    let file = s.providers();
    assert_eq!(file.schema_version, 3);
    assert_eq!(file.order, vec!["gemini", "opencode", "opencode-go"], "the new ones stand where the first old ones stood");
    let oc = &file.providers["opencode"];
    assert_eq!((oc.name.as_str(), oc.template_id.as_str(), oc.api_key.as_str()), ("OpenCode", "opencode", "oc-key"));
    assert_eq!(oc.api.base_url, "https://opencode.ai/inference");
    assert_eq!(oc.api.routing, Some(Routing::Opencode));
    let rows: Vec<(&str, Option<ApiType>)> = oc.models.iter().map(|r| (r.id.as_str(), r.api_type)).collect();
    assert_eq!(rows, vec![
        ("kimi-k3", Some(ApiType::OpenaiChatCompletions)),
        ("big-pickle", Some(ApiType::OpenaiChatCompletions)),
        ("claude-fable-5", Some(ApiType::AnthropicMessages)),
        ("gpt-5.6-sol", Some(ApiType::OpenaiResponses)),
    ], "each row keeps the API of its old provider; kimi-k3 is once");
    assert_eq!(oc.models[0].config.context_window, Some(1000), "the owner's patch stays");
    let go = &file.providers["opencode-go"];
    assert_eq!((go.name.as_str(), go.api.base_url.as_str(), go.api_key.as_str()), ("OpenCode Go", "https://opencode.ai/inference/go", "oc-key"));
    assert_eq!(go.models.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["glm-5.3", "grok-4.6"], "a provider without a key does not stop the merge");
    assert_eq!(file.providers["gemini"].models.len(), 1, "the others are not touched");
    assert_eq!(m.moved["opencode-zen-messages"], "opencode");
    assert_eq!(m.moved["opencode-go-responses"], "opencode-go");
    assert_eq!(m.removed.len(), 5);
    let log = m.notes.join("\n");
    assert!(log.contains("'kimi-k3' of opencode-zen-responses is already in opencode"), "{log}");
    // The old keyring entries go, the new provider's key is put at the save.
    let calls = sink.0.lock().unwrap().clone();
    assert!(calls.contains(&"delete opencode-zen-chat".to_string()) && calls.contains(&"put opencode".to_string()), "{calls:?}");
    // The file on disk is the migrated one, and the old one is kept.
    let disk: Value = serde_json::from_slice(&std::fs::read(dir.path().join("providers.json")).unwrap()).unwrap();
    assert_eq!(disk["schemaVersion"], 3);
    assert!(disk["providers"].get("opencode-zen-chat").is_none());
    let bak: Value = serde_json::from_slice(&std::fs::read(dir.path().join("providers.json.v2.bak")).unwrap()).unwrap();
    assert_eq!(bak, owner_file(), "the backup is the file as it was");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(dir.path().join("providers.json.v2.bak")).unwrap().permissions()) & 0o777, 0o600);
}

#[test]
fn the_references_of_the_settings_follow_and_a_missing_model_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, &owner_file());
    let m = s.migrate().unwrap();
    let file = s.providers();
    assert_eq!(m.new_ref(&file, "opencode-zen-responses::gpt-5.6-sol").as_deref(), Some("opencode::gpt-5.6-sol"));
    assert_eq!(m.new_ref(&file, "opencode-go-chat::glm-5.3").as_deref(), Some("opencode-go::glm-5.3"));
    assert_eq!(m.new_ref(&file, "opencode-zen-chat::kimi-k3").as_deref(), Some("opencode::kimi-k3"));
    assert_eq!(m.new_ref(&file, "opencode-zen-chat::gone-model"), None, "no such model: the reference stays as it is");
    assert_eq!(m.new_ref(&file, "gemini::gemini-3.8-flash"), None, "not a moved provider");
    assert_eq!(m.new_ref(&file, "no-colons"), None);
}

#[test]
fn two_different_keys_are_not_merged_and_a_second_run_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = owner_file();
    file["providers"]["opencode-zen-messages"]["apiKey"] = json!("another-key");
    let s = store(&dir, &file);
    let m = s.migrate().unwrap();
    let after = s.providers();
    assert!(after.providers.contains_key("opencode-zen-chat") && !after.providers.contains_key("opencode"), "the zen group stays as it is");
    assert!(after.providers.contains_key("opencode-go") && !after.providers.contains_key("opencode-go-chat"), "the go group still merges");
    assert!(m.notes.iter().any(|n| n.contains("2 different keys")), "{:?}", m.notes);
    assert!(!m.moved.contains_key("opencode-zen-chat"));
    let again = s.migrate().unwrap();
    assert_eq!(again, Migrated::default());
    assert_eq!(s.providers(), after);
}

#[test]
fn a_file_without_opencode_is_only_stamped_and_a_new_file_starts_at_three() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, &v2(vec![provider("gemini", "gemini", "k", "openai-chat-completions", &["a"])]));
    let m = s.migrate().unwrap();
    assert_eq!((m, s.providers().schema_version), (Migrated::default(), 3));
    let fresh = tempfile::tempdir().unwrap();
    let s = ProviderStore::load(fresh.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    assert_eq!(s.providers().schema_version, 3);
    assert_eq!(s.migrate().unwrap(), Migrated::default());
    assert!(!fresh.path().join("providers.json.v2.bak").exists(), "nothing to back up");
}

#[test]
fn an_old_backup_is_never_overwritten_and_a_taken_id_is_not_reused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("providers.json.v2.bak"), b"older").unwrap();
    let mut file = owner_file();
    file["providers"]["opencode"] = provider("opencode", "custom", "x", "openai-chat-completions", &["mine"]);
    file["order"].as_array_mut().unwrap().push(json!("opencode"));
    let s = store(&dir, &file);
    let m = s.migrate().unwrap();
    assert_eq!(std::fs::read(dir.path().join("providers.json.v2.bak")).unwrap(), b"older");
    assert_eq!(m.moved["opencode-zen-chat"], "opencode-2", "a provider the owner called opencode is theirs");
    assert!(s.providers().providers.contains_key("opencode"));
}
