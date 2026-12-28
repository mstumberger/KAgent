//! The daemon's checks before a decision (decision.md sections 3 and 7) against fake servers on loopback. The answer is recorded
//! 2026-12-27 on the owner's router.

use std::sync::{Arc, Mutex, RwLock};

use kagent_core::model::{CallSource, CALL_PROJECT, CALL_SOURCE};
use kagent_providers::config::{ModelDetails, DECISION};
use kagent_providers::decide::{Answer, Question};
use serde_json::json;

use super::*;
use crate::project_rules::fake::{http_for, Fake};
use crate::settings::Settings;

type Row = (String, String, CallSource, Usage);

#[derive(Default)]
struct Counted(Mutex<Vec<Row>>);

impl UsageSink for Counted {
    fn counted(&self, provider: &str, model: &str, source: CallSource, usage: &Usage) {
        self.0.lock().unwrap().push((provider.into(), model.into(), source, usage.clone()));
    }
    fn observed(&self, _provider: &str, _observation: kagent_providers::usage::Observation) {}
}

struct Rig {
    _dir: tempfile::TempDir,
    acme: String,
    providers: Arc<ProviderStore>,
    settings: Arc<RwLock<Settings>>,
    usage: Arc<Counted>,
    decider: Decider,
    local: Fake,
    remote: Fake,
}

async fn server() -> Fake {
    let body = r#"{"model":"d","answers":{"dangerous":{"type":"noul","noul":0.0023}},"usage":{"input_tokens":487,"output_tokens":0}}"#;
    Fake::with_response(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await
}

/// `custom` at loopback and `custom-2` at `remote.test`, each with the decision model `d` and the chat model `m`.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("acme")).unwrap();
    let acme = std::fs::canonicalize(dir.path().join("acme")).unwrap().display().to_string();
    let (local, remote) = (server().await, server().await);
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base) in [("L", local.local()), ("R", remote.remote())] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base), Some("k-0001-secret".into()), Default::default(), None).unwrap();
        let mut d = crate::project_rules::tests::row("d");
        d.details = Some(ModelDetails { kind: DECISION.into(), ..Default::default() });
        d.refresh_roles();
        providers.update(&p.id, |p| p.models = vec![d, crate::project_rules::tests::row("m")]).unwrap();
    }
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    crate::project_rules::install(&providers, settings.clone());
    let usage = Arc::new(Counted::default());
    let decider = Decider::new(providers.clone(), usage.clone()).with_http(http_for(remote.port));
    Rig { _dir: dir, acme, providers, settings, usage, decider, local, remote }
}

fn request() -> DecisionRequest {
    DecisionRequest { state: json!({"message": "what is the uptime"}), questions: [("dangerous".to_string(), Question::YesNo { instructions: "Is it dangerous?".into(), yes: None, no: None })].into() }
}

impl Rig {
    async fn error(&self, model_ref: &str) -> String {
        let e = format!("{:#}", self.decider.decide(model_ref, &request()).await.unwrap_err());
        assert!(!e.contains("k-0001-secret"), "{e}");
        e
    }
}

#[tokio::test]
async fn an_answer_is_counted_as_one_request_with_its_input_and_no_output() {
    let r = rig().await;
    let got = CALL_SOURCE.scope(CallSource::Task, r.decider.decide("custom::d", &request())).await.unwrap();
    assert_eq!(got.answers["dangerous"], Answer::YesNo { yes: 0.0023 });
    let counted = r.usage.0.lock().unwrap();
    assert_eq!(counted.len(), 1);
    let (account, model, source, usage) = &counted[0];
    assert_eq!((account.as_str(), model.as_str(), *source), ("custom", "d", CallSource::Task));
    assert_eq!((usage.input_tokens, usage.output_tokens, usage.reasoning_tokens), (487, 0, 0));
    drop(counted);
    assert!(r.local.bodies()[0].starts_with("POST /v1/systemone "), "{:?}", r.local.bodies());
    assert_eq!((r.local.count(), r.remote.count()), (1, 0));
}

#[tokio::test]
async fn a_switched_off_provider_or_model_and_a_chat_model_are_never_asked() {
    let r = rig().await;
    assert_eq!(r.error("custom::m").await, "custom::m is not a decision model");
    r.providers.update("custom", |p| p.models[0].enabled = false).unwrap();
    assert_eq!(r.error("custom::d").await, "model 'custom::d' is switched off");
    r.providers.update("custom", |p| p.enabled = false).unwrap();
    assert_eq!(r.error("custom::d").await, "provider 'custom' is disabled");
    assert!(r.error("").await.contains("model reference"), "no setting is an error, not an answer");
    let none = DecisionRequest { state: json!("x"), questions: Default::default() };
    assert!(r.decider.decide("custom-2::d", &none).await.is_err());
    assert_eq!((r.local.count(), r.remote.count()), (0, 0), "nothing was sent");
    assert!(r.usage.0.lock().unwrap().is_empty(), "and nothing counted");
}

#[tokio::test]
async fn a_projects_rule_holds_for_a_decision() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&r.acme: {"mode": "localOnly"}}}})).unwrap();
    let e = CALL_PROJECT.scope(Some(r.acme.clone()), r.error("custom-2::d")).await;
    assert!(e.starts_with("not sent: project acme allows only local providers; d is at R"), "{e}");
    assert_eq!(r.remote.count(), 0);
    CALL_PROJECT.scope(Some(r.acme.clone()), r.decider.decide("custom::d", &request())).await.unwrap();
    // Outside the project the rule says nothing.
    r.decider.decide("custom-2::d", &request()).await.unwrap();
    assert_eq!((r.local.count(), r.remote.count()), (1, 1));
}

#[tokio::test]
async fn a_failed_call_is_an_error_and_not_counted_and_a_redirect_is_not_followed() {
    let r = rig().await;
    // Recorded 2026-12-27 on the owner's router.
    let body = r#"{"error":{"code":400,"message":"input (590 tokens) is too large to process. increase the physical batch size (current batch size: 512)","type":"invalid_request_error"}}"#;
    let full = Fake::with_response(format!("HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    r.providers.update("custom", |p| p.api.base_url = full.local()).unwrap();
    assert!(r.error("custom::d").await.contains("input (590 tokens) is too large to process"));

    let away = Fake::with_response(format!("HTTP/1.1 307 Temporary Redirect\r\nlocation: {}/systemone\r\ncontent-length: 0\r\nconnection: close\r\n\r\n", r.local.local())).await;
    r.providers.update("custom", |p| p.api.base_url = away.local()).unwrap();
    let decider = Decider::new(r.providers.clone(), r.usage.clone());
    let e = decider.decide("custom::d", &request()).await.unwrap_err().to_string();
    assert_eq!(e, "provider error 307 Temporary Redirect");
    assert_eq!((away.count(), r.local.count()), (1, 0), "the state went nowhere else");
    assert!(r.usage.0.lock().unwrap().is_empty());
}
