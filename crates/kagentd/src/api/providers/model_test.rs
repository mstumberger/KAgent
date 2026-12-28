//! `POST /api/providers/:id/test` (models.md section 17): one short call of a model. A chat model is asked for a word; a decision model
//! cannot reply one, so it gets a fixed question through the daemon's own `Decider` (decision.md section 3), and the test passes exactly
//! when a decision can be asked for.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::Json;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use kagent_core::model::ModelClient as _;
use kagent_providers::decide::{Answer, DecisionRequest, Question};

use super::{reason, remember_free_answer};
use crate::decider::Decider;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

/// One fixed question; the answer in words: `yes, 0.98`.
pub(super) async fn ask_decision(decider: &Decider, model_ref: &str) -> anyhow::Result<String> {
    let question = Question::YesNo { instructions: "Is the lamp on?".into(), yes: None, no: None };
    let request = DecisionRequest { state: json!({"note": "The lamp is on."}), questions: [("lamp".to_string(), question)].into() };
    match decider.decide(model_ref, &request).await?.answers.remove("lamp") {
        Some(Answer::YesNo { yes }) => Ok(format!("{}, {yes:.2}", if yes >= 0.5 { "yes" } else { "no" })),
        _ => anyhow::bail!("the decision model's answer for lamp is missing"),
    }
}

/// The most time a test of a model may take.
const TEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

pub async fn test_provider(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let model_id = body.get("modelId").and_then(Value::as_str).map(str::to_string);
    let provider = st.providers.provider(&id).ok_or_else(|| not_found(format!("unknown provider {id}")))?;
    let mid = model_id
        .or_else(|| provider.models.first().map(|m| m.id.clone()))
        .ok_or_else(|| bad_request("provider has no models; pass modelId"))?;
    if provider.api.base_url.trim().is_empty() {
        return Ok(crate::api::ok_json(reason::no_endpoint()));
    }
    let start = std::time::Instant::now();
    // A decision model cannot reply "OK": it is asked a question of its own kind (decision.md section 3).
    if provider.models.iter().any(|m| m.id == mid && m.is_decision()) {
        let result = tokio::time::timeout(TEST_LIMIT, ask_decision(&st.decider, &format!("{id}::{mid}"))).await;
        let latency = start.elapsed().as_millis() as u64;
        return Ok(crate::api::ok_json(match result {
            Ok(Ok(reply)) => json!({"ok": true, "latencyMs": latency, "reply": reply, "unlocked": false}),
            Ok(Err(e)) => {
                let text = format!("{e:#}");
                st.providers.set_error(&id, &text);
                reason::failure(latency, &text)
            }
            Err(_) => reason::failure(latency, "timed out after 30 s"),
        }));
    }
    let client = kagent_providers::ProvidersClient::new(st.providers.clone()).with_usage(st.usage.clone()).with_keep_alive(st.keeper.handle());
    let cancel = CancellationToken::new();
    let request = kagent_core::model::ModelRequest {
        model_ref: format!("{id}::{mid}"),
        system: String::new(),
        messages: vec![kagent_core::protocol::Message::user("Reply with exactly: OK")],
        tools: vec![],
        options: Default::default(),
        layout: Default::default(),
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let result = tokio::time::timeout(TEST_LIMIT, client.complete(request, tx, cancel)).await;
    let latency = start.elapsed().as_millis() as u64;
    let _ = st.usage.ask_quota(&id, crate::usage::schedule::Reason::Added);
    // A free model that answers only inside OpenCode's own client: the result of a test with the owner's key is remembered for it, so a
    // 200 makes it selectable and a refusal keeps it locked (models.md section 15). Any other failure says nothing about it.
    let gated = provider.models.iter().find(|m| m.id == mid).and_then(|m| m.details.as_ref()).is_some_and(|d| d.gated);
    let remember = |answered: bool| remember_free_answer(&st.providers, &id, &mid, answered);
    let body = match result {
        Ok(Ok(r)) => {
            if gated {
                remember(true);
            }
            json!({"ok": true, "latencyMs": latency, "reply": r.text, "unlocked": gated})
        }
        Ok(Err(e)) => {
            let text = format!("{e:#}");
            if gated && text.starts_with(kagent_providers::store::FREE_LOCKED) {
                remember(false);
            } else {
                st.providers.set_error(&id, &text);
            }
            reason::failure(latency, &text)
        }
        Err(_) => reason::failure(latency, "timed out after 30 s"),
    };
    Ok(crate::api::ok_json(body))
}
