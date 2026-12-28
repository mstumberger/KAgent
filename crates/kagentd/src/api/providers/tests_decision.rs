//! The decision model in the API (decision.md sections 2 and 5): what refuses it, the setting `decisionModel`, the lists, the test call.
use super::*;
use kagent_providers::listing::{parse, Source};
use serde_json::json;

const D: &str = "custom::nemotron-decision-8b";
const CHAT: &str = "custom::qwen";

/// A plain provider at `base` whose list was fetched: a chat model and a decision model (its `architecture` is recorded 2026-12-27 on the
/// owner's router), both on.
fn store_at(base: &str) -> (tempfile::TempDir, Arc<ProviderStore>) {
    let dir = tempfile::tempdir().unwrap();
    let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    s.add_from_template("custom", Some("Router".into()), Some(base.into()), None, Default::default(), None).unwrap();
    let list = json!({"data": [{"id": "qwen"}, {"id": "nemotron-decision-8b", "architecture": {"input_modalities": ["text"], "output_modalities": ["decisions"]}}]});
    s.update("custom", |p| {
        *p = kagent_providers::discovery::merge_models(p, parse(Source::Plain, &list));
        p.models.iter_mut().for_each(|m| m.enabled = true);
    })
    .unwrap();
    (dir, Arc::new(s))
}

fn store() -> (tempfile::TempDir, Arc<ProviderStore>) {
    store_at("http://127.0.0.1:9/v1")
}

/// The owner had pinned `chat` on it before the list said what it is.
fn pin_as_chat(s: &ProviderStore) {
    s.update("custom", |p| {
        let m = p.models.iter_mut().find(|m| m.id == "nemotron-decision-8b").unwrap();
        m.roles = vec!["chat".into(), "live".into()];
        m.roles_pinned = true;
    })
    .unwrap();
}

#[test]
fn every_other_model_setting_and_a_route_refuse_a_decision_model() {
    let (_d, s) = store();
    for pinned in [false, true] {
        if pinned {
            pin_as_chat(&s);
        }
        for (key, said) in [
            ("chatModel", "is not a chat model (its roles: decision)"),
            ("fastModel", "is not a chat model (its roles: decision)"),
            ("fallbackModel", "is not a chat model (its roles: decision)"),
            ("visionModel", "is not a chat model (its roles: decision)"),
            ("liveModel", "is not a live voice model"),
            ("imageModel", "cannot make images"),
            ("videoModel", "cannot make video"),
            ("musicModel", "cannot make music"),
        ] {
            let e = check_model_roles(&s, &json!({key: D})).expect_err(key);
            assert!(e.0 == StatusCode::BAD_REQUEST && e.2.contains(said), "{key}, pinned {pinned}: {}", e.2);
        }
        for job in ["chat", "vision"] {
            let e = crate::routes::settings::check_models(&s, &json!({"routing": {"routes": {"main": {"job": job, "entries": [{"model": CHAT}, {"model": D}]}}}})).unwrap_err();
            assert!(e.contains(&format!("{D} is not a chat model (its roles: decision)")) || job == "vision", "{e}");
        }
        assert!(crate::agent_api::settings::check_worker_model(&s, &json!({"agents": {"workerModel": D}})).unwrap_err().contains("is not a chat model (its roles: decision)"));
    }
}

#[test]
fn the_decision_setting_takes_an_enabled_decision_model_and_nothing_else() {
    let (dir, s) = store();
    let settings = std::sync::RwLock::new(Settings::defaults());
    let path = dir.path().join("settings.json");
    let put = |v: Value| crate::settings_apply::patch_and_save(&settings, &s, &path, json!({"decisionModel": v}), |_| {}).map_err(|e| (e.0, e.2));
    let bad = |r: &str| Err((StatusCode::BAD_REQUEST, format!("{r} is not a decision model")));
    for r in [CHAT, "custom::nobody", "nobody::x", "route::main", "text"] {
        assert_eq!(put(json!(r)).map(|_| ()), bad(r));
    }
    assert!(put(json!(5)).unwrap_err().1.starts_with("decisionModel:"));
    assert_eq!(settings.read().unwrap().extra.get("decisionModel"), None, "nothing was stored");
    assert_eq!(put(json!(D)).unwrap().extra["decisionModel"], json!(D));
    assert!(std::fs::read_to_string(&path).unwrap().contains(D), "saved");
    put(json!("")).unwrap();
    // A pinned row is a decision model by its kind; one that is switched off is none to pick.
    pin_as_chat(&s);
    put(json!(D)).unwrap();
    s.update("custom", |p| p.models[1].enabled = false).unwrap();
    assert_eq!(put(json!(D)).map(|_| ()), bad(D));
}

#[test]
fn the_setting_goes_with_its_provider_and_holds_its_model() {
    let (_d, s) = store();
    let mut settings = Settings::defaults();
    settings.extra.insert("decisionModel".into(), json!(D));
    assert_eq!(named_models(&settings), vec![("decisionModel", D.to_string())]);
    let e = update(&s, &settings, "custom", &json!({"removeModels": ["nemotron-decision-8b"]})).expect_err("a setting names it");
    assert_eq!((e.0, e.2.contains("is the decisionModel")), (StatusCode::CONFLICT, true));
    assert!(!clear_provider_refs(&mut settings, "another"));
    assert!(clear_provider_refs(&mut settings, "custom"));
    assert_eq!(settings.extra["decisionModel"], json!(""));
}

#[test]
fn the_lists_offer_it_for_decisions_only() {
    let (_d, s) = store();
    for pinned in [false, true] {
        if pinned {
            pin_as_chat(&s);
        }
        let lists = model_lists(&s);
        for (list, rows) in lists.as_object().unwrap() {
            let refs: Vec<&str> = rows.as_array().unwrap().iter().map(|m| m["ref"].as_str().unwrap()).collect();
            let want: &[&str] = match list.as_str() {
                "decision" => &[D],
                "chat" | "fast" | "vision" => &[CHAT],
                _ => &[],
            };
            assert_eq!(refs, want, "{list}, pinned {pinned}");
        }
        assert_eq!((lists["decision"][0]["decision"].clone(), lists["decision"][0]["makes"].clone()), (json!(true), json!([])));
        assert!(lists["chat"][0].get("decision").is_none());
    }
}

#[tokio::test]
async fn the_test_of_a_decision_model_asks_it_a_question() {
    let body = r#"{"model":"d","answers":{"lamp":{"type":"noul","noul":0.9812}},"usage":{"input_tokens":61,"output_tokens":0}}"#;
    let fake = crate::project_rules::fake::Fake::with_response(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let (dir, s) = store_at(&fake.local());
    let (events, _) = tokio::sync::broadcast::channel(8);
    let usage = crate::usage::UsageHub::open(dir.path(), s.clone(), Arc::new(std::sync::RwLock::new(Settings::defaults())), events);
    let decider = crate::decider::Decider::new(s.clone(), usage);
    assert_eq!(model_test::ask_decision(&decider, D).await.unwrap(), "yes, 0.98");
    assert!(fake.bodies()[0].starts_with("POST /v1/systemone "));
    assert_eq!(model_test::ask_decision(&decider, CHAT).await.unwrap_err().to_string(), format!("{CHAT} is not a decision model"));
    assert_eq!(fake.count(), 1);
}
