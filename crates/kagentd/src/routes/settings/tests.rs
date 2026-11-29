use super::*;
use serde_json::json;

fn patch(s: &mut Settings, routes: Value) -> Result<(), String> {
    s.patch(json!({"routing": {"routes": routes}}))
}

#[test]
fn a_route_is_read_and_its_structure_checked() {
    let mut s = Settings::defaults();
    assert!(s.routing_config().routes.is_empty());
    patch(&mut s, json!({"main": {"job": "chat", "entries": [{"model": "a::m", "credential": "work"}, {"model": "b::m"}]}})).unwrap();
    let r = &s.routing_config().routes["main"];
    assert_eq!((r.job, r.entries.len(), r.entries[0].concrete(), r.entries[1].concrete()), (Job::Chat, 2, "a#work::m".to_string(), "b::m".to_string()));
    for (bad, why) in [
        (json!({"a b": {"job": "chat", "entries": [{"model": "a::m"}]}}), "a name with a space"),
        (json!({"x": {"job": "chat", "entries": []}}), "no entries"),
        (json!({"x": {"job": "chat", "entries": (0..9).map(|i| json!({"model": format!("a::m{i}")})).collect::<Vec<_>>()}}), "nine entries"),
        (json!({"x": {"job": "chat", "entries": [{"model": "route::main"}]}}), "a route in a route"),
        (json!({"x": {"job": "chat", "entries": [{"model": "model-only"}]}}), "not a ref"),
        (json!({"x": {"job": "chat", "entries": [{"model": "a::m"}, {"model": "a::m"}]}}), "twice"),
        (json!({"x": {"job": "chat", "entries": [{"model": "a::m", "credential": "a b"}]}}), "a bad credential name"),
        (json!({"x": {"job": "live", "entries": [{"model": "a::m"}]}}), "an unknown job"),
        (json!({"x": {"job": "chat", "entries": [{"model": "a::m", "key": "k"}]}}), "an unknown field"),
    ] {
        assert!(patch(&mut Settings::defaults(), bad).is_err(), "{why}");
    }
    // The same model with another credential is another entry.
    assert!(patch(&mut Settings::defaults(), json!({"x": {"job": "chat", "entries": [{"model": "a::m"}, {"model": "a::m", "credential": "work"}]}})).is_ok());
    assert!(Settings::defaults().patch(json!({"routing": {"routez": {}}})).is_err(), "a typo in the section fails loudly");
}

#[test]
fn a_route_can_be_removed_with_null_and_a_setting_that_names_it_stops_that() {
    let mut s = Settings::defaults();
    patch(&mut s, json!({"main": {"job": "chat", "entries": [{"model": "a::m"}]}, "other": {"job": "chat", "entries": [{"model": "b::m"}]}})).unwrap();
    s.patch(json!({"chatModel": "route::main"})).unwrap();
    assert!(patch(&mut s, json!({"main": null})).is_err(), "the Brain names it");
    assert!(s.routing_config().routes.contains_key("main"), "refused: nothing changed");
    patch(&mut s, json!({"other": null})).unwrap();
    assert_eq!(s.routing_config().routes.keys().collect::<Vec<_>>(), ["main"]);
    assert!(s.patch(json!({"fallbackModel": "route::nope"})).is_err(), "no such route");
    assert!(s.patch(json!({"visionModel": "route::main"})).is_err(), "a chat route is not a vision one");
    assert!(s.patch(json!({"liveModel": "route::main"})).is_err(), "the live model cannot be a route");
    s.patch(json!({"fastModel": "route::main"})).unwrap();
    // A change that does not touch the models is not held up by them.
    s.patch(json!({"persona": {"name": "K"}})).unwrap();
}

#[test]
fn credentials_in_use_are_found_by_provider_and_name() {
    let mut s = Settings::defaults();
    patch(&mut s, json!({"main": {"job": "chat", "entries": [{"model": "a::m", "credential": "work"}]}, "night": {"job": "chat", "entries": [{"model": "a::m", "credential": "work"}, {"model": "a::m"}]}, "x": {"job": "chat", "entries": [{"model": "b::m", "credential": "work"}]}})).unwrap();
    assert_eq!(using(&s, "a", "work"), ["main", "night"]);
    assert!(using(&s, "a", "other").is_empty());
}

#[test]
fn the_models_of_a_patch_are_checked_against_the_providers() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let p = store.add_from_template("gemini", None, None, Some("k".into()), Default::default(), None).unwrap();
    let model = format!("{}::{}", p.id, p.models[0].id);
    let ok = json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": model}]}}}});
    assert!(check_models(&store, &ok).is_ok());
    assert!(check_models(&store, &json!({"persona": {}})).is_ok(), "a patch without routes");
    let err = check_models(&store, &json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": "gemini::nope"}]}}}})).unwrap_err();
    assert!(err.contains("unknown model"), "{err}");
    let err = check_models(&store, &json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": model, "credential": "work"}]}}}})).unwrap_err();
    assert!(err.contains("no credential 'work'"), "{err}");
    store.add_credential("gemini", "work", "k2").unwrap();
    assert!(check_models(&store, &json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": model, "credential": "work"}]}}}})).is_ok());
    assert!(check_models(&store, &json!({"routing": {"routes": {"gone": null}}})).is_ok(), "a removal needs no model");
}
