//! Tests of the provider patch: models added, changed, removed, refused (moved from store/tests.rs).

use super::*;

#[test]
fn a_patch_adds_changes_removes_and_reorders_models() {
    let dir = tempfile::tempdir().unwrap();
    let s = small(&dir);
    s.add_from_template("t", Some("T".into()), None, Some("k".into()), Default::default(), None).unwrap();
    assert!(s.provider("t").unwrap().models[0].enabled, "a template's few models are on, as before");

    let out = s
        .patch(
            "t",
            &patch(
                r#"{"name": "Renamed", "baseUrl": "https://new.example/v1", "apiKey": "", "headers": {"x": "1"}, "enabled": true,
                    "apiType": "openai-responses",
                    "addModels": [{"id": "c"}, {"id": "models/d-live"}],
                    "models": [{"id": "a", "enabled": false}, {"id": "c", "smart": false, "config": {"contextWindow": 9, "maxOutputTokens": 5, "reasoningLevels": [], "supportsToolCall": true, "supportsImage": false}}],
                    "removeModels": ["b"],
                    "modelOrder": ["c", "a", "models/d-live"]}"#,
            ),
            &[],
        )
        .unwrap();
    assert_eq!((out.name.as_str(), out.api.base_url.as_str(), out.api.api_type), ("Renamed", "https://new.example/v1", ApiType::OpenaiResponses));
    assert_eq!(out.api_key, "k", "an empty key keeps the stored one");
    assert_eq!(out.api.headers.get("x").unwrap(), "1");
    assert_eq!(ids(&out), ["c", "a", "models/d-live"]);
    let c = &out.models[0];
    assert!(!c.enabled && !c.smart, "a new row arrives disabled; the change made it manual");
    assert_eq!((c.config.context_window, c.config.max_output_tokens), (Some(9), Some(5)));
    assert!(!out.models[1].enabled, "the change of `a` was applied");
    assert_eq!(out.models[2].roles, ["live"], "the roles come from the id");
    assert_eq!(s.provider("t").unwrap().models, out.models, "written as answered");

    // `null` clears the key; a string replaces it.
    let out = s.patch("t", &patch(r#"{"apiKey": null}"#), &[]).unwrap();
    assert_eq!(out.api_key, "");
    let out = s.patch("t", &patch(r#"{"apiKey": "new-key-value"}"#), &[]).unwrap();
    assert_eq!(out.api_key, "new-key-value");
}

#[test]
fn a_refused_patch_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.json");
    let s = ProviderStore::load(&path, small_catalog(), &[]).unwrap();
    s.add_from_template("t", None, None, None, Default::default(), None).unwrap();
    s.update("t", |p| p.models.push(row("big"))).unwrap();
    let before = s.provider("t").unwrap();
    let disk = std::fs::read_to_string(&path).unwrap();
    let named = [("fallbackModel", "t::a"), ("visionModel", "t::zzz")];

    let refused = |body: &str| s.patch("t", &patch(body), &named).unwrap_err();
    let invalid = |body: &str, part: &str| {
        let Refused::Invalid(msg) = refused(body) else { panic!("{body}") };
        assert!(msg.contains(part), "{body}: {msg}");
    };
    // addModels
    invalid(r#"{"addModels": [{"id": "a"}]}"#, "addModels: model 'a' already exists");
    invalid(r#"{"addModels": [{"id": "models/a"}]}"#, "addModels: model 'models/a' already exists (as 'a')");
    invalid(r#"{"addModels": [{"id": "with space"}]}"#, "addModels: an id is 1 to 200 characters");
    invalid(r#"{"addModels": [{"id": ""}]}"#, "addModels: an id is 1 to 200 characters");
    invalid(&format!(r#"{{"addModels": [{{"id": "{}"}}]}}"#, "x".repeat(201)), "addModels: an id is 1 to 200 characters");
    // models
    invalid(r#"{"models": [{"id": "zzz", "enabled": false}]}"#, "models: unknown model 'zzz'");
    invalid(r#"{"models": [{"id": "a", "roles": ["fast"]}]}"#, "models: 'a': role 'fast' is not one of chat, live");
    invalid(r#"{"models": [{"id": "a", "roles": ["chat", "live", "chat"]}]}"#, "models: 'a': role 'chat' is repeated");
    invalid(r#"{"models": [{"id": "a", "config": {"contextWindow": 0}}]}"#, "config.contextWindow of 'a': a whole number above 0");
    invalid(r#"{"models": [{"id": "a", "config": {"maxOutputTokens": 0}}]}"#, "config.maxOutputTokens of 'a': a whole number above 0");
    invalid(r#"{"models": [{"id": "a", "config": {"reasoningLevels": ["low", " "]}}]}"#, "config.reasoningLevels of 'a': no blank entry");
    invalid(r#"{"models": [{"id": "a", "config": {"reasoningLevels": ["low", "low"]}}]}"#, "config.reasoningLevels of 'a': 'low' is a repeat");
    // The keys of the mapping are the levels the model ends with (`big` has `low` and `high`).
    invalid(r#"{"models": [{"id": "big", "config": {"reasoningPatches": {"mid": {}}}}]}"#, "config.reasoningPatches of 'big': 'mid' is not one of the reasoning levels (low, high)");
    invalid(r#"{"models": [{"id": "big", "config": {"reasoningPatches": {"low": "none"}}}]}"#, "config.reasoningPatches of 'big': every value is an object");
    invalid(r#"{"models": [{"id": "big", "config": {"reasoningLevels": ["x"], "reasoningPatches": {"high": {}}}}]}"#, "config.reasoningPatches of 'big': 'high' is not one of the reasoning levels (x)");
    // Scenario S40 item 4: a manual model holds the six editable fields.
    invalid(r#"{"models": [{"id": "a", "smart": false, "config": {"contextWindow": 9, "reasoningLevels": [], "supportsToolCall": true, "supportsImage": false}}]}"#, "config.maxOutputTokens of 'a': required while smart is false");
    invalid(r#"{"models": [{"id": "a", "smart": false}]}"#, "config.contextWindow of 'a': required while smart is false");
    // removeModels
    assert_eq!(refused(r#"{"removeModels": ["a"]}"#), Refused::Conflict("removeModels: 't::a' is the fallbackModel".into()));
    invalid(r#"{"removeModels": ["nope"]}"#, "removeModels: unknown model 'nope'");
    // modelOrder (the rows are a, b and big)
    invalid(r#"{"modelOrder": ["a"]}"#, "modelOrder: name every model exactly once");
    invalid(r#"{"modelOrder": ["a", "a", "big"]}"#, "modelOrder: name every model exactly once");
    invalid(r#"{"modelOrder": ["a", "b", "nope"]}"#, "modelOrder: name every model exactly once");
    // The refusals come in the order of the spec.
    assert_eq!(refused(r#"{"addModels": [{"id": "a"}], "models": [{"id": "zzz"}], "removeModels": ["a"]}"#), Refused::Invalid("addModels: model 'a' already exists".into()));
    assert!(matches!(refused(r#"{"models": [{"id": "zzz"}], "removeModels": ["a"]}"#), Refused::Invalid(_)), "models before removeModels: 400, not 409");
    assert!(matches!(refused(r#"{"removeModels": ["a"], "modelOrder": ["nope"]}"#), Refused::Conflict(_)), "removeModels before modelOrder");
    assert_eq!(s.provider("t").unwrap(), before, "a refused patch changes nothing in memory");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), disk, "nor in the file");
    assert_eq!(s.patch("nope", &ProviderPatch::default(), &[]), Err(Refused::UnknownProvider));

    // A manual row keeps its rule when only its patch is replaced, and is left alone
    // by a change that names neither `smart` nor `config`.
    let six = r#""config": {"contextWindow": 9, "maxOutputTokens": 5, "reasoningLevels": [], "supportsToolCall": true, "supportsImage": false}"#;
    s.patch("t", &patch(&format!(r#"{{"models": [{{"id": "a", "smart": false, {six}}}]}}"#)), &named).unwrap();
    invalid(r#"{"models": [{"id": "a", "config": {"contextWindow": 9, "maxOutputTokens": 5}}]}"#, "config.reasoningLevels of 'a': required while smart is false");
    let manual = s.provider("t").unwrap().models[0].clone();
    s.patch("t", &patch(r#"{"models": [{"id": "a", "enabled": false}, {"id": "big", "roles": ["live"]}]}"#), &[]).unwrap();
    assert_eq!(s.provider("t").unwrap().models[0].config, manual.config, "a toggle keeps the patch of a manual row");
    assert!(!s.provider("t").unwrap().models[0].enabled);
    // A setting that names a model of another provider does not hold this one.
    s.patch("t", &patch(r#"{"removeModels": ["a"]}"#), &[("fallbackModel", "other::a")]).unwrap();
    assert_eq!(ids(&s.provider("t").unwrap()), ["b", "big"]);
    // A mapping for a level the row itself names is taken and used.
    s.patch("t", &patch(r#"{"models": [{"id": "big", "config": {"reasoningLevels": ["x"], "reasoningPatches": {"x": {"effort": 2}}}}]}"#), &named).unwrap();
    assert_eq!(s.resolve("t::big").unwrap().config.reasoning_patches["x"], json!({"effort": 2}));
}

#[test]
fn the_patch_types_refuse_what_the_spec_does_not_name() {
    assert!(serde_json::from_str::<ProviderPatch>(r#"{"bogus": 1}"#).is_err(), "an unknown key of the body");
    assert!(serde_json::from_str::<ProviderPatch>(r#"{"addModels": [{"id": "x", "enabled": true}]}"#).is_err(), "a new row has no other key");
    assert!(serde_json::from_str::<ProviderPatch>(r#"{"models": [{"id": "x", "configg": {}}]}"#).is_err());
    assert!(serde_json::from_str::<ProviderPatch>(r#"{"apiType": "soap"}"#).is_err(), "another API format");
    assert!(serde_json::from_str::<ProviderPatch>(r#"{"apiType": "ollama-native"}"#).is_ok());
    // `null` clears the key, an empty string keeps it.
    let clear = patch(r#"{"apiKey": null}"#);
    let keep = patch(r#"{"apiKey": ""}"#);
    assert_eq!((clear.api_key, keep.api_key), (Some(None), Some(Some(String::new()))));
    assert!(patch("{}").api_key.is_none());
    assert!(patch(r#"{"modelOrder": []}"#).model_order.is_some(), "an empty list is a list");
}

#[test]
fn a_patch_whose_save_fails_leaves_memory_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let p = s.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    // The file's place becomes a directory: the save fails.
    let path = dir.path().join("providers.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let r = s.patch(&p.id, &patch(r#"{"name": "Renamed"}"#), &[]);
    assert!(matches!(r, Err(Refused::NotSaved(_))), "{r:?}");
    assert_eq!(s.provider(&p.id).unwrap().name, p.name, "not saved is not changed");
    assert!(s.update(&p.id, |e| e.name = "Again".into()).is_err());
    assert_eq!(s.provider(&p.id).unwrap().name, p.name);
}

#[test]
fn a_blank_name_or_an_address_that_is_not_http_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let p = s.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    for body in [r#"{"name": "  "}"#, r#"{"baseUrl": "localhost:11434"}"#, r#"{"baseUrl": "ftp://x/v1"}"#, r#"{"baseUrl": ""}"#] {
        assert!(matches!(s.patch(&p.id, &patch(body), &[]), Err(Refused::Invalid(_))), "{body}");
    }
    assert_eq!(s.provider(&p.id).unwrap(), p, "nothing changed");
    let ok = s.patch(&p.id, &patch(r#"{"name": " Local ", "baseUrl": " http://127.0.0.1:11434 "}"#), &[]).unwrap();
    assert_eq!((ok.name.as_str(), ok.api.base_url.as_str()), ("Local", "http://127.0.0.1:11434"), "trimmed");
    let err = s.add_from_template("custom", Some("Mine".into()), Some("not a url".into()), None, Default::default(), None).unwrap_err();
    assert!(err.to_string().contains("not an http or https address"), "{err}");
}
