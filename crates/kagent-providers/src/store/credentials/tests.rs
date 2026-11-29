use super::*;
use crate::store::SecretSink;

#[derive(Default)]
struct Sink(std::sync::Mutex<Vec<(String, String)>>);
impl SecretSink for Sink {
    fn put(&self, id: &str, key: &str) {
        self.0.lock().unwrap().push((id.into(), key.into()));
    }
    fn delete(&self, id: &str) {
        self.0.lock().unwrap().push((id.into(), String::new()));
    }
}

fn store(dir: &tempfile::TempDir) -> ProviderStore {
    ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap()
}

fn with_gemini(dir: &tempfile::TempDir) -> (ProviderStore, String) {
    let s = store(dir);
    let p = s.add_from_template("gemini", None, None, Some("default-key-AAAA-1111".into()), Default::default(), None).unwrap();
    let model = p.models[0].id.clone();
    (s, format!("{}::{model}", p.id))
}

#[test]
fn names_are_checked() {
    assert!(valid_name("work") && valid_name("my.key_2-b"));
    assert!(!valid_name("") && !valid_name("a b") && !valid_name("a#b") && !valid_name("a::b") && !valid_name(&"x".repeat(33)));
    assert_eq!(split_account("gemini#work"), ("gemini", Some("work")));
    assert_eq!(split_account("gemini"), ("gemini", None));
    assert_eq!(split_account("gemini#"), ("gemini#", None));
}

#[test]
fn a_named_credential_is_picked_by_the_ref_and_the_default_stays() {
    let dir = tempfile::tempdir().unwrap();
    let (s, plain) = with_gemini(&dir);
    s.add_credential("gemini", "work", "work-key-BBBB-2222").unwrap();
    let (provider, model) = plain.split_once("::").unwrap();
    let named = s.resolve(&format!("{provider}#work::{model}")).unwrap();
    assert_eq!((named.provider.api_key.as_str(), named.credential.as_deref(), named.account().as_str()), ("work-key-BBBB-2222", Some("work"), "gemini#work"));
    let default = s.resolve(&plain).unwrap();
    assert_eq!((default.provider.api_key.as_str(), default.credential.clone(), default.account().as_str()), ("default-key-AAAA-1111", None, "gemini"));
    assert!(s.resolve(&format!("{provider}#nope::{model}")).is_err(), "a credential that does not exist");
    assert!(s.usable(&format!("{provider}#work::{model}")).is_some());
}

#[test]
fn a_credential_is_never_shown_and_never_printed() {
    let dir = tempfile::tempdir().unwrap();
    let (s, plain) = with_gemini(&dir);
    s.add_credential("gemini", "work", "work-key-BBBB-2222").unwrap();
    let view = s.masked().iter().find(|v| v["id"] == "gemini").cloned().unwrap();
    assert_eq!(view["credentials"], serde_json::json!([{"name": "work", "hasKey": true}]));
    let shown = view.to_string();
    for secret in ["work-key", "BBBB-2222", "BBBB"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert_eq!(format!("{:?}", s.providers().credentials), r#"{"gemini": [Credential { name: "work", has_key: true }]}"#);
    let (provider, model) = plain.split_once("::").unwrap();
    let resolved = s.resolve(&format!("{provider}#work::{model}")).unwrap();
    assert!(!format!("{:?}", resolved.credential).contains("work-key"));
}

#[test]
fn the_key_goes_to_the_keyring_under_provider_hash_name_and_not_to_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = with_gemini(&dir);
    let sink = std::sync::Arc::new(Sink::default());
    s.set_secret_sink(sink.clone());
    s.add_credential("gemini", "work", "work-key-BBBB-2222").unwrap();
    let disk = std::fs::read_to_string(dir.path().join("providers.json")).unwrap();
    assert!(!disk.contains("work-key-BBBB") && !disk.contains("default-key"), "{disk}");
    assert!(disk.contains("\"credentials\"") && disk.contains("\"name\": \"work\""), "{disk}");
    assert!(sink.0.lock().unwrap().contains(&("gemini#work".to_string(), "work-key-BBBB-2222".to_string())));
    // A load puts the key back from the keyring; without it the credential has no key.
    let again = store(&dir);
    assert_eq!(again.credentials("gemini"), vec![serde_json::json!({"name": "work", "hasKey": false})]);
    again.restore_credential_key("gemini", "work", "work-key-BBBB-2222".into());
    assert_eq!(again.credentials("gemini"), vec![serde_json::json!({"name": "work", "hasKey": true})]);
    // Removing one removes its keyring entry; deleting the provider removes the rest.
    assert!(s.remove_credential("gemini", "work").unwrap());
    assert!(!s.remove_credential("gemini", "work").unwrap());
    assert!(sink.0.lock().unwrap().contains(&("gemini#work".to_string(), String::new())));
    s.add_credential("gemini", "second", "second-key-CCCC-3333").unwrap();
    sink.0.lock().unwrap().clear();
    s.delete("gemini").unwrap();
    assert!(sink.0.lock().unwrap().contains(&("gemini#second".to_string(), String::new())));
    assert!(s.providers().credentials.is_empty());
}

#[test]
fn credentials_are_checked_when_added() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = with_gemini(&dir);
    assert!(s.add_credential("gemini", "bad name", "k").is_err());
    assert!(s.add_credential("gemini", "work", "  ").is_err());
    assert!(s.add_credential("nope", "work", "k").is_err());
    s.add_credential("gemini", "work", "k1").unwrap();
    assert!(s.add_credential("gemini", "work", "k2").is_err(), "one name once");
    assert_eq!(s.credential_names("gemini"), ["work"]);
}

#[test]
fn a_route_ref_resolves_through_the_source_and_an_unknown_one_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let (s, plain) = with_gemini(&dir);
    assert!(s.resolve("route::main").is_err() && s.usable("route::main").is_none(), "no source: unknown");
    let first = plain.clone();
    s.set_route_source(std::sync::Arc::new(move |name| (name == "main").then(|| vec!["gemini::missing".to_string(), first.clone()])));
    assert_eq!(s.resolve("route::main").unwrap().model.id, plain.split_once("::").unwrap().1, "the first entry that resolves");
    assert!(s.usable("route::main").is_some() && s.unusable("route::main").is_none());
    assert!(s.resolve("route::other").is_err() && s.unusable("route::other") == Some("unknown model"));
}
