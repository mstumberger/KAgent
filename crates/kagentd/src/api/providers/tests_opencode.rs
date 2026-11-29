//! OpenCode as one provider (models.md section 15) as the API shows it: the recorded list, the free models that are locked, the
//! embedding models, the cost of a list row.

use kagent_providers::listing::{parse, Source};
use serde_json::json;

use super::*;

/// RECORDED 2026-11-28 (trimmed): the list of `https://opencode.ai/inference/v1/models`.
const RECORDED: &str = include_str!("../../../../kagent-providers/tests/fixtures/opencode_models.json");

fn opencode() -> (tempfile::TempDir, ProviderStore) {
    let dir = tempfile::tempdir().unwrap();
    let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let v = add(&s, &json!({"templateId": "opencode", "apiKey": "sk-test"})).ok().expect("added");
    assert_eq!((v["id"].as_str(), v["api"]["baseUrl"].as_str(), v["api"]["routing"].as_str()), (Some("opencode"), Some("https://opencode.ai/inference"), Some("opencode")));
    assert!(v["models"].as_array().unwrap().is_empty(), "the models come from the list, not from the template");
    let fetched = parse(Source::Opencode, &serde_json::from_str(RECORDED).unwrap());
    s.update("opencode", |p| {
        *p = kagent_providers::discovery::merge_models(p, fetched);
        p.models.iter_mut().for_each(|m| m.enabled = true);
    })
    .unwrap();
    (dir, s)
}

#[test]
fn the_lists_have_the_chat_models_the_free_ones_locked_and_the_embedding_models_apart() {
    let (_d, s) = opencode();
    let lists = model_lists(&s);
    let chat: Vec<&str> = lists["chat"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(chat, ["big-pickle", "mimo-v2.6-flash-free", "deepseek-v4-pro", "claude-fable-5", "gpt-5", "gemini-3.5-flash"], "no embedding, decision, image, video, realtime or transcription model");
    let row = |id: &str| lists["chat"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone();
    let free = row("big-pickle");
    assert_eq!((free["free"].clone(), free["locked"].clone(), free["lockedReason"].clone()), (json!(true), json!(true), json!("free only inside OpenCode")));
    assert_eq!(free["price"], json!({"input": 0.0, "output": 0.0}));
    let paid = row("gpt-5");
    assert_eq!((paid["free"].clone(), paid["locked"].clone(), paid["lockedReason"].clone()), (json!(false), json!(false), Value::Null));
    assert_eq!(paid["price"], json!({"input": 1.07, "output": 8.5}));
    assert_eq!(paid["config"]["contextWindow"], 400_000, "from the list, not typed");
    assert_eq!(row("claude-fable-5")["config"]["supportsImage"], true);
    let embedding: Vec<&str> = lists["embedding"].as_array().unwrap().iter().map(|m| m["ref"].as_str().unwrap()).collect();
    assert_eq!(embedding, ["opencode::text-embedding-3-small"]);
    // Each chat model is routed by its list.
    let p = s.provider("opencode").unwrap();
    let api = |id: &str| p.models.iter().find(|m| m.id == id).unwrap().api_type.map(|t| t.as_str());
    assert_eq!((api("gpt-5"), api("claude-fable-5"), api("gemini-3.5-flash"), api("deepseek-v4-pro"), api("text-embedding-3-small")), (Some("openai-responses"), Some("anthropic-messages"), Some("gemini-generate-content"), Some("openai-chat-completions"), None));
    // The card's view carries the details and the lock.
    let view = s.view(&p);
    let big = view["models"].as_array().unwrap().iter().find(|m| m["id"] == "big-pickle").unwrap();
    assert_eq!((big["locked"].clone(), big["details"]["kind"].clone()), (json!(true), json!("chat")));
    let jev = view["models"].as_array().unwrap().iter().find(|m| m["id"] == "jev-1.13").unwrap();
    assert_eq!((jev["roles"].clone(), jev["details"]["kind"].clone()), (json!([]), json!("decision")), "listed as not used: no job");
}

#[test]
fn a_locked_free_model_cannot_be_chosen_until_a_test_with_the_key_answered() {
    let (_d, s) = opencode();
    let refuse = |model: &str| check_model_roles(&s, &json!({"chatModel": model})).err().map(|e| e.2);
    let why = refuse("opencode::big-pickle").expect("refused");
    assert!(why.contains("free only inside OpenCode"), "{why}");
    assert!(s.usable("opencode::big-pickle").is_none());
    assert_eq!(s.unusable("opencode::big-pickle"), Some("free only inside OpenCode"));
    for key in ["fastModel", "fallbackModel", "visionModel"] {
        assert!(check_model_roles(&s, &json!({key: "opencode::big-pickle"})).is_err(), "{key}");
    }
    assert!(refuse("opencode::gpt-5").is_none(), "a paid model is free to choose");
    // A refusal (403) keeps it locked; a 200 unlocks it and is remembered per model.
    remember_free_answer(&s, "opencode", "big-pickle", false);
    assert!(refuse("opencode::big-pickle").is_some());
    remember_free_answer(&s, "opencode", "big-pickle", true);
    assert!(refuse("opencode::big-pickle").is_none());
    assert!(s.usable("opencode::big-pickle").is_some() && s.unusable("opencode::big-pickle").is_none());
    assert!(refuse("opencode::mimo-v2.6-flash-free").is_some(), "the other free model is still locked");
    let lists = model_lists(&s);
    let big = lists["chat"].as_array().unwrap().iter().find(|m| m["id"] == "big-pickle").unwrap();
    assert_eq!((big["locked"].clone(), big["free"].clone()), (json!(false), json!(true)), "still free, no longer locked");
    // A fetch again keeps what the test said.
    let again = parse(Source::Opencode, &serde_json::from_str(RECORDED).unwrap());
    s.update("opencode", |p| *p = kagent_providers::discovery::merge_models(p, again)).unwrap();
    assert!(s.usable("opencode::big-pickle").is_some(), "remembered across a fetch");
}

#[test]
fn no_key_is_in_what_the_api_shows() {
    let (_d, s) = opencode();
    let text = serde_json::to_string(&json!({"providers": s.masked(), "models": model_lists(&s)})).unwrap();
    assert!(!text.contains("sk-test"), "the key never leaves the daemon");
}

#[test]
fn a_model_a_test_unlocked_is_locked_again_in_the_lists_and_the_role_check_when_it_stops_answering() {
    let (_d, s) = opencode();
    remember_free_answer(&s, "opencode", "big-pickle", true);
    assert!(check_model_roles(&s, &json!({"chatModel": "opencode::big-pickle"})).is_ok());
    // The client's 403 (a turn or a test) sets `freeAnswered: false`, which is what `remember_free_answer(.., false)` does.
    remember_free_answer(&s, "opencode", "big-pickle", false);
    let why = check_model_roles(&s, &json!({"chatModel": "opencode::big-pickle"})).err().map(|e| e.2).expect("refused again");
    assert!(why.contains("free only inside OpenCode"), "{why}");
    let lists = model_lists(&s);
    let big = lists["chat"].as_array().unwrap().iter().find(|m| m["id"] == "big-pickle").unwrap();
    assert_eq!((big["locked"].clone(), big["lockedReason"].clone()), (json!(true), json!("free only inside OpenCode")));
    // A test that answers the refusal says the same, with the code of an unavailable model.
    assert_eq!(reason::code_of(&format!("{}: this free model answers only from OpenCode's own client, other clients get HTTP 403", kagent_providers::store::FREE_LOCKED)), "model_unavailable");
}
