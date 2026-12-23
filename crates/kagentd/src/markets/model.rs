//! The daemon's model port (markets.md section 6): a local model first, a cloud model only for the headline and only when the owner allowed it and
//! no local model is installed. The two calls are plain functions of an address, so a test can read what a fake provider received.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::model::{ModelOptions, ModelRequest};
use kagent_core::protocol::Message;
use kagent_providers::ProviderStore;
use serde_json::{json, Value};

use super::classify::ModelPort;
use super::settings::MarketsSection;
use crate::local_models::LocalModels;
use crate::settings::Settings;

pub struct RealModel {
    pub providers: Arc<ProviderStore>,
    pub settings: Arc<RwLock<Settings>>,
    pub local: Arc<LocalModels>,
}

fn client(secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(secs)).build().unwrap_or_default()
}

/// Ollama's `/api/chat` with `format: json`: the answer's text.
pub async fn ollama_chat(base: &str, model: &str, prompt: &str) -> Result<String, String> {
    let body = json!({"model": model, "stream": false, "format": "json", "options": {"temperature": 0, "num_ctx": 4096, "num_predict": 160}, "messages": [{"role": "user", "content": prompt}]});
    let v = post(&format!("{}/api/chat", crate::local_models::ollama::clean_base(base)), None, &body, 60).await?;
    Ok(v.pointer("/message/content").and_then(Value::as_str).unwrap_or("").to_string())
}

/// An OpenAI-compatible `/chat/completions`: the answer's text.
pub async fn openai_chat(base: &str, key: &str, model: &str, prompt: &str) -> Result<String, String> {
    let body = json!({"model": model.trim_start_matches("models/"), "max_tokens": 200, "temperature": 0, "messages": [{"role": "user", "content": prompt}]});
    let v = post(&format!("{}/chat/completions", base.trim_end_matches('/')), Some(key), &body, 40).await?;
    Ok(v.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").to_string())
}

/// The classification object of markets.md section 6, as a JSON schema for the router.
pub fn classification_schema() -> Value {
    json!({"type": "object", "properties": {
        "event_type": {"type": "string"}, "assets": {"type": "array", "items": {"type": "string"}},
        "direction": {"type": "string", "enum": ["negative", "positive", "unclear"]}, "scope": {"type": "string", "enum": ["asset", "sector", "market"]},
        "novelty": {"type": "string", "enum": ["new", "follow-up"]}, "confidence": {"type": "number"}
    }, "required": ["event_type", "direction"]})
}

/// A model of KAgent's router through the provider layer (local-models.md section 13C.3): the answer's text, read tolerantly by the caller.
pub async fn router_chat(providers: &Arc<ProviderStore>, model_ref: &str, prompt: &str) -> Result<String, String> {
    let request = ModelRequest {
        model_ref: model_ref.to_string(),
        system: String::new(),
        messages: vec![Message::user(prompt)],
        tools: Vec::new(),
        options: ModelOptions { max_output_tokens: Some(160), temperature: Some(0.0), response_schema: Some(classification_schema()), ..Default::default() },
        layout: Default::default(),
    };
    crate::local_models::ask::ask_router(providers, request, &tokio_util::sync::CancellationToken::new()).await
}

async fn post(url: &str, key: Option<&str>, body: &Value, secs: u64) -> Result<Value, String> {
    let mut req = client(secs).post(url).json(body);
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.map_err(|e| format!("the model did not answer: {}", e.without_url()))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("the model answered {status}"));
    }
    Ok(v)
}

#[async_trait]
impl ModelPort for RealModel {
    async fn ask(&self, prompt: &str, cfg: &MarketsSection) -> Result<Option<(String, String)>, String> {
        if cfg.local_model {
            if let Some((base, id)) = self.local.text_pick().await {
                return ollama_chat(&base, &id, prompt).await.map(|t| Some((t, "local".into())));
            }
            // Ollama's first until stage E, then a chat row of KAgent's router (local-models.md section 13C.3).
            if let Some(model_ref) = self.local.router_pick("chat", false) {
                return router_chat(&self.providers, &model_ref, prompt).await.map(|t| Some((t, "local".into())));
            }
        }
        if !cfg.cloud_headlines {
            return Ok(None);
        }
        let fast = self.settings.read().unwrap().fast_model.clone();
        let Ok(mut r) = self.providers.resolve(&fast) else { return Ok(None) };
        if !r.provider.enabled || !r.model.enabled || kagent_providers::is_local(&r.provider) {
            return Ok(None);
        }
        // A cloud model only (a local one returned above), so this reaches nothing; kept so no caller skips it (local-models.md 13.5).
        let _flight = self.providers.reach(&mut r).await.map_err(|e| format!("{e:#}"))?;
        openai_chat(&r.provider.api.base_url, &r.provider.api_key, &r.model.id, prompt).await.map(|t| Some((t, "cloud".into())))
    }
}
