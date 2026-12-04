//! The image job and the capabilities in the API (media.md section 1).
use super::*;
use serde_json::json;

fn store() -> (tempfile::TempDir, ProviderStore) {
    let dir = tempfile::tempdir().unwrap();
    let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    (dir, s)
}

fn patch(s: &ProviderStore, id: &str, body: Value) -> Value {
    let p = s.patch(id, &serde_json::from_value::<ProviderPatch>(body).unwrap(), &[]).unwrap();
    s.view(&p)
}

fn local_with_models(s: &ProviderStore) {
    s.add_from_template("custom", Some("Local images".into()), Some("http://127.0.0.1:9/v1".into()), None, Default::default(), None).unwrap();
    patch(s, "custom", json!({"addModels": [{"id": "flux-schnell"}, {"id": "llama-chat"}]}));
    patch(s, "custom", json!({"models": [{"id": "flux-schnell", "enabled": true}, {"id": "llama-chat", "enabled": true}]}));
}

#[test]
fn the_image_job_takes_only_a_model_that_makes_images() {
    let (_d, s) = store();
    local_with_models(&s);
    let e = check_model_roles(&s, &json!({"imageModel": "custom::flux-schnell"})).err().expect("a text model cannot make images");
    assert!(e.2.contains("cannot make images"), "{}", e.2);
    // The owner says it makes images in the dialog: the job opens, and it is no chat model any more when it makes only images.
    let v = patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {"output": ["image"]}}]}));
    let row = &v["models"][0];
    assert_eq!((row["roles"].clone(), row["effectiveCapabilities"]["output"].clone(), row["capabilitiesFrom"]["output"].clone()), (json!(["image"]), json!(["image"]), json!("owner")));
    assert!(check_model_roles(&s, &json!({"imageModel": "custom::flux-schnell"})).is_ok());
    assert!(check_model_roles(&s, &json!({"imageModel": ""})).is_ok());
    assert!(check_model_roles(&s, &json!({"imageModel": "custom::llama-chat"})).is_err());
    assert!(check_model_roles(&s, &json!({"imageModel": "route::images"})).is_err(), "a route is for text turns");
    // The lists: the image list holds it, the chat lists do not.
    let lists = model_lists(&s);
    let refs = |k: &str| lists[k].as_array().unwrap().iter().map(|m| m["ref"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(refs("image"), ["custom::flux-schnell"]);
    assert_eq!(refs("chat"), ["custom::llama-chat"]);
    assert_eq!(lists["image"][0]["makes"], json!(["image"]));
    assert_eq!(lists["chat"][0]["makes"], json!(["text"]));
}

#[test]
fn a_provider_that_goes_clears_the_image_model_and_a_model_named_cannot_be_removed() {
    let (_d, s) = store();
    local_with_models(&s);
    patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {"output": ["image"]}}]}));
    let mut settings = Settings::defaults();
    settings.extra.insert("imageModel".into(), json!("custom::flux-schnell"));
    assert_eq!(named_models(&settings), vec![("imageModel", "custom::flux-schnell".to_string())]);
    assert!(clear_provider_refs(&mut settings, "custom"));
    assert_eq!(settings.extra["imageModel"], json!(""));
}

#[test]
fn capabilities_are_checked_like_the_rest_of_a_model_change() {
    let (_d, s) = store();
    local_with_models(&s);
    let bad = serde_json::from_value::<ProviderPatch>(json!({"models": [{"id": "flux-schnell", "capabilities": {"output": ["smell"]}}]}));
    assert!(bad.is_err(), "a kind outside text, image, audio, video is refused");
    let bad = serde_json::from_value::<ProviderPatch>(json!({"models": [{"id": "flux-schnell", "capabilities": {"speaks": true}}]}));
    assert!(bad.is_err(), "an unknown key is refused");
    // `{}` clears the override and the roles are derived again.
    patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {"output": ["image"]}}]}));
    let v = patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {}}]}));
    assert_eq!(v["models"][0]["roles"], json!(["chat"]), "the id says nothing, so it is text to text again");
}

#[test]
fn the_owners_price_of_a_model_is_kept_with_it_and_a_unit_an_image_model_cannot_use_is_refused() {
    let (_d, s) = store();
    local_with_models(&s);
    let v = patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {"output": ["image"], "price": {"unit": "image", "amount": "0.04", "currency": "USD"}}}]}));
    assert_eq!(v["models"][0]["capabilities"]["price"], json!({"unit": "image", "amount": "0.04", "currency": "USD"}));
    assert_eq!(v["models"][0]["roles"], json!(["image"]), "a price changes no job");
    let bad = s.patch("custom", &serde_json::from_value::<ProviderPatch>(json!({"models": [{"id": "flux-schnell", "capabilities": {"price": {"unit": "second", "amount": "0.04", "currency": "USD"}}}]})).unwrap(), &[]);
    assert!(bad.err().is_some_and(|e| format!("{e:?}").contains("per image or per megapixel")));
    for wrong in [json!({"unit": "image", "amount": "0.04", "currency": "usd"}), json!({"unit": "image", "amount": 0.04, "currency": "USD"}), json!({"unit": "image", "amount": "0.04", "currency": "USD", "x": 1})] {
        assert!(serde_json::from_value::<ProviderPatch>(json!({"models": [{"id": "flux-schnell", "capabilities": {"price": wrong}}]})).is_err());
    }
    // Cleared with the rest of the owner's word.
    let v = patch(&s, "custom", json!({"models": [{"id": "flux-schnell", "capabilities": {}}]}));
    assert!(v["models"][0]["capabilities"].get("price").is_none());
}
