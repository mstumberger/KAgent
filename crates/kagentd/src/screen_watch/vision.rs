//! The vision models of a watch (screen-watch.md section 2, steps 3 and 5): which local
//! model looks, what "local" means, and the two calls. The frame goes to the local model
//! only; the cloud model gets one frame per hit and only when `cloudConfirm` is on.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use kagent_core::model::{ModelOptions, ModelRequest};
use kagent_core::protocol::{ImageRef, Message, Pixels};
use kagent_providers::{ApiType, ProviderStore};
use serde_json::{json, Value};

use crate::local_models::{ollama, LocalModels};
use crate::settings::Settings;

/// Where a request goes and how it is spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Api {
    /// Ollama's own `/api/chat` at `base`.
    Ollama,
    /// An OpenAI-compatible `/chat/completions` at `base` (LM Studio, llama.cpp on this machine).
    OpenAi { key: String },
    /// A model of KAgent's own router: its live address and key are asked for at every look (`ProviderStore::reach`), never kept here.
    KagentRouter { model_ref: String },
}

/// The local model that looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    /// `gemma3:4b`.
    pub id: String,
    pub base: String,
    pub api: Api,
}

impl LocalModel {
    /// The same server and model: two jobs that use it wait for each other.
    pub fn same_as(&self, base: &str, id: &str) -> bool {
        self.id == id && ollama::clean_base(&self.base) == ollama::clean_base(base)
    }
}

/// The rule of a local provider is one function, `kagent_providers::is_local_url` (chooser.md section 2): it lives where the provider view needs it too.
pub use kagent_providers::is_local_url;

/// The model of the `visionModel` setting when its provider is local, else the recommended installed local vision model
/// (else any installed one). `Err` is the refusal of section 4, naming the page.
pub async fn local_model(providers: &ProviderStore, settings: &std::sync::RwLock<Settings>, lm: &LocalModels) -> Result<LocalModel, String> {
    let named = settings.read().unwrap().extra.get("visionModel").and_then(Value::as_str).unwrap_or("").to_string();
    if let Ok(r) = providers.resolve(&named) {
        if r.provider.enabled && r.model.enabled && kagent_providers::is_local(&r.provider) {
            if r.provider.machine == Some(kagent_providers::config::Machine::Kagent) {
                return Ok(LocalModel { id: r.model.id, base: kagent_providers::router::UNREACHED.into(), api: Api::KagentRouter { model_ref: named } });
            }
            let api = if r.api_type() == ApiType::OllamaNative || r.provider.template_id == "ollama" { Api::Ollama } else { Api::OpenAi { key: r.provider.api_key.clone() } };
            let base = if api == Api::Ollama { ollama::clean_base(&r.provider.api.base_url) } else { r.provider.api.base_url.clone() };
            return Ok(LocalModel { id: r.model.id, base, api });
        }
    }
    let base = lm.base();
    let (installed, recommended) = lm.vision_picks().await;
    if let Some(id) = installed.into_iter().next().filter(|_| is_local_url(&base)) {
        return Ok(LocalModel { id, base, api: Api::Ollama });
    }
    // Ollama's first until stage E, then a vision row of KAgent's router (local-models.md section 13C.2).
    if let Some(model_ref) = lm.router_pick("vision", true) {
        let id = model_ref.split_once("::").map(|(_, m)| m.to_string()).unwrap_or_default();
        return Ok(LocalModel { id, base: kagent_providers::router::UNREACHED.into(), api: Api::KagentRouter { model_ref } });
    }
    Err(match recommended {
        Some(id) => format!("Screen watch needs a local vision model: Settings -> Models -> Download models recommends {id} for this machine."),
        None => "Screen watch needs a local vision model: Settings -> Models -> Download models lists what this machine can run.".into(),
    })
}

fn client(secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(secs)).build().unwrap_or_default()
}

/// Ask the local model the look's question about `jpeg`: its raw reply.
pub async fn ask_local(model: &LocalModel, jpeg: &[u8], goal: &str) -> Result<String, String> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
    let prompt = super::look::prompt(goal);
    match &model.api {
        Api::Ollama => {
            let body = json!({
                "model": model.id, "stream": false, "format": "json",
                "options": {"temperature": 0, "num_ctx": 4096, "num_predict": 160},
                "messages": [{"role": "user", "content": prompt, "images": [b64]}],
            });
            let v = post(&format!("{}/api/chat", ollama::clean_base(&model.base)), None, &body, 90).await?;
            Ok(v.pointer("/message/content").and_then(Value::as_str).unwrap_or("").to_string())
        }
        Api::OpenAi { key } => openai(&model.base, key, &model.id, &prompt, &b64, 90).await,
        // Fail closed: a look at KAgent's router goes through `look_router`, the provider layer, which reaches it first.
        Api::KagentRouter { .. } => Err("KAgent's local router was not reached for this look".into()),
    }
}

/// What a look's answer must be (screen-watch.md section 2, step 3), as a JSON schema for the router.
pub fn look_schema() -> Value {
    json!({"type": "object", "properties": {"met": {"type": "boolean"}, "note": {"type": "string"}, "confidence": {"type": "number"}}, "required": ["met"]})
}

/// A look at a model of KAgent's router, through the provider layer (local-models.md section 13C.2): the frame is an image part of one
/// request, the answer follows the schema. Security work: checked again here, at execution, that the model is local; the frame is never
/// sent otherwise, and never to a row without `supportsImage`. `cancel` ends the look in flight.
pub async fn look_router(providers: &Arc<ProviderStore>, model_ref: &str, jpeg: &[u8], goal: &str, cancel: &tokio_util::sync::CancellationToken) -> Result<String, String> {
    let not_local = || format!("Screen watch sends frames to a local model only: {model_ref} is not local");
    let r = providers.resolve(model_ref).map_err(|_| not_local())?;
    if !r.provider.enabled || !r.model.enabled || !kagent_providers::is_local(&r.provider) {
        return Err(not_local());
    }
    // Checked again at execution: no image goes to a row that does not read images (no projector), whatever a setting names.
    if r.model.config.supports_image != Some(true) {
        return Err(format!("{model_ref} does not read images (its projector is missing): pick another vision model in Settings"));
    }
    let frame = ImageRef { id: "frame".into(), mime: "image/jpeg".into(), width: 0, height: 0, bytes: jpeg.len() as u64, description: None, read_by: None, data: Some(Pixels(Arc::new(jpeg.to_vec()))) };
    let request = ModelRequest {
        model_ref: model_ref.to_string(),
        system: String::new(),
        messages: vec![Message::user(super::look::prompt(goal)).with_images(vec![frame])],
        tools: Vec::new(),
        options: ModelOptions { max_output_tokens: Some(160), temperature: Some(0.0), response_schema: Some(look_schema()), ..Default::default() },
        layout: Default::default(),
    };
    crate::local_models::ask::ask_router(providers, request, cancel).await
}

/// Ask a cloud model the same question about the same frame.
pub async fn ask_cloud(base: &str, key: &str, model_id: &str, jpeg: &[u8], goal: &str) -> Result<String, String> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
    openai(base, key, model_id, &super::look::prompt(goal), &b64, 60).await
}

async fn openai(base: &str, key: &str, model_id: &str, prompt: &str, b64: &str, secs: u64) -> Result<String, String> {
    let body = json!({
        "model": model_id.trim_start_matches("models/"), "max_tokens": 200, "temperature": 0,
        "messages": [{"role": "user", "content": [
            {"type": "text", "text": prompt},
            {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{b64}")}}
        ]}],
    });
    let v = post(&format!("{}/chat/completions", base.trim_end_matches('/')), Some(key), &body, secs).await?;
    Ok(v.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").to_string())
}

async fn post(url: &str, key: Option<&str>, body: &Value, secs: u64) -> Result<Value, String> {
    let mut req = client(secs).post(url).json(body);
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.map_err(|e| format!("the vision model did not answer: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("the vision model answered {status}: {}", kagent_core::util::truncate_str(&v.to_string(), 200)));
    }
    Ok(v)
}

#[cfg(test)]
mod tests;
