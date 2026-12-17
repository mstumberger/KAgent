//! ProvidersClient: implements `kagent_core::model::ModelClient` over the registry.
//! Resolves the model ref, builds the request per API type, streams SSE with retry
//! on 429/5xx before the first byte and cancellation at any point.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};

use crate::adapters::{anthropic, gemini, ollama, openai_chat, openai_responses};

mod adapter;
use adapter::Adapter;
use crate::config::{ApiType, Auth};
use crate::sse::SseParser;
use crate::store::{ResolvedModel, ProviderStore};
use crate::usage::UsageSink;

pub struct ProvidersClient {
    store: Arc<ProviderStore>,
    http: reqwest::Client,
    /// The daemon's usage module (usage.md): told about every answer. None in tests that do not count.
    usage: Option<Arc<dyn UsageSink>>,
}

impl ProvidersClient {
    pub fn new(store: Arc<ProviderStore>) -> Self {
        Self {
            store,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(600))
                .connect_timeout(Duration::from_secs(15))
                .build()
                .expect("reqwest client"),
            usage: None,
        }
    }

    /// The usage module counts every answer that ends well (usage.md section 2).
    pub fn with_usage(mut self, sink: Arc<dyn UsageSink>) -> Self {
        self.usage = Some(sink);
        self
    }

    fn endpoint(resolved: &ResolvedModel) -> String {
        let base = &crate::routing::api_base(&resolved.provider.api, resolved.api_type());
        match resolved.api_type() {
            ApiType::AnthropicMessages => anthropic::messages_url(base),
            ApiType::OpenaiChatCompletions => format!("{base}/chat/completions"),
            ApiType::OpenaiResponses => format!("{base}/responses"),
            ApiType::OllamaNative => ollama::chat_url(base),
            ApiType::GeminiGenerateContent => gemini::stream_url(base, &resolved.model.id),
        }
    }

    fn build(resolved: &ResolvedModel, req: &ModelRequest) -> (serde_json::Value, Adapter) {
        match resolved.api_type() {
            ApiType::OpenaiChatCompletions => {
                let body = openai_chat::build_body(&openai_chat::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                });
                (body, Adapter::Chat(openai_chat::Reducer::new()))
            }
            ApiType::AnthropicMessages => {
                let body = anthropic::build_body(&anthropic::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                });
                (body, Adapter::Anthropic(anthropic::Reducer::new()))
            }
            ApiType::OpenaiResponses => {
                let body = openai_responses::build_body(&openai_responses::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                });
                (body, Adapter::Responses(openai_responses::Reducer::new()))
            }
            ApiType::OllamaNative => {
                let body = ollama::build_body(&ollama::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                });
                (body, Adapter::Ollama(ollama::Reducer::new()))
            }
            ApiType::GeminiGenerateContent => {
                let body = gemini::build_body(&gemini::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                });
                (body, Adapter::Gemini(gemini::Reducer::new()))
            }
        }
    }

    fn request(&self, resolved: &ResolvedModel, body: &serde_json::Value) -> reqwest::RequestBuilder {
        let url = Self::endpoint(resolved);
        let mut r = self.http.post(url);
        let key = &resolved.provider.api_key;
        if resolved.api_type() == ApiType::AnthropicMessages {
            r = r.header("anthropic-version", "2023-06-01");
        }
        if !key.is_empty() || resolved.api_type() == ApiType::AnthropicMessages {
            r = match Auth::of(&resolved.provider.api, resolved.api_type()) {
                Auth::XApiKey => r.header("x-api-key", key),
                Auth::XGoogApiKey => r.header("x-goog-api-key", key),
                Auth::Bearer => r.bearer_auth(key),
            };
        }
        for (k, v) in &resolved.provider.api.headers {
            r = r.header(k, v);
        }
        r.json(body)
    }

    /// Tell the usage module what a response said: its limits, from the headers and (a 429) the body.
    fn observe(&self, resolved: &ResolvedModel, status: u16, headers: &crate::usage::Headers, body: &str) {
        let Some(sink) = &self.usage else { return };
        let seen = chrono::Utc::now();
        let limits = crate::usage::limits_of_response(status, headers, body, seen);
        sink.observed(&resolved.provider.id, crate::usage::Observation { status, limits, seen });
    }

    async fn complete_inner(
        &self,
        request: ModelRequest,
        deltas: mpsc::UnboundedSender<ModelDelta>,
        cancel: CancellationToken,
    ) -> anyhow::Result<ModelResponse> {
        let resolved = self.store.resolve(&request.model_ref)?;
        if !resolved.provider.enabled {
            anyhow::bail!("provider '{}' is disabled", resolved.provider.id);
        }
        let (body, mut reducer) = Self::build(&resolved, &request);

        // Retries only before the first byte (429/5xx), twice with backoff.
        let mut response = None;
        for attempt in 0..3 {
            if cancel.is_cancelled() {
                anyhow::bail!("cancelled");
            }
            match self.request(&resolved, &body).send().await {
                Ok(r) => {
                    let status = r.status();
                    let headers = crate::usage::pick_headers(r.headers());
                    if status.is_success() {
                        self.observe(&resolved, status.as_u16(), &headers, "");
                        response = Some(r);
                        break;
                    }
                    let detail = r.text().await.unwrap_or_default();
                    // The limits an answer says are read for failures too (usage.md section 3).
                    self.observe(&resolved, status.as_u16(), &headers, &detail);
                    if status.as_u16() == 403 && resolved.model.details.as_ref().is_some_and(|d| d.gated) {
                        // OpenCode's free models answer only inside its own client: the reason is that, never a bad key
                        // (and nothing here poses as that client). A model a test had unlocked is locked again: it stopped answering.
                        let _ = self.store.update(&resolved.provider.id, |p| {
                            if let Some(d) = p.models.iter_mut().find(|m| m.id == resolved.model.id).and_then(|m| m.details.as_mut()) {
                                d.free_answered = Some(false);
                            }
                        });
                        anyhow::bail!("{}: this free model answers only from OpenCode's own client, other clients get HTTP 403 (it was not tried as another product)", crate::store::FREE_LOCKED);
                    }
                    if status.as_u16() == 402 && crate::usage::credit::has_credit(&resolved.provider) {
                        // OpenRouter answers 402 when the key's credit is spent (usage.md section 10): said so, and told to the fallback as a quota.
                        anyhow::bail!("{} is out of credit (HTTP 402): {}", resolved.provider.name, util::short(&detail));
                    }
                    if (status.as_u16() == 429 || status.is_server_error()) && attempt < 2 {
                        tracing::warn!(attempt, %status, "model request failed, retrying: {}", util::short(&detail));
                        tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                    } else {
                        anyhow::bail!("provider error {status}: {}", util::short(&detail));
                    }
                }
                Err(e) => anyhow::bail!("request failed: {e:#}"),
            }
        }
        let response = response.expect("success path sets response");

        let mut stream = response.bytes_stream();
        let mut parser = SseParser::new();
        let mut lines = ollama::LineSplitter::default();
        let ndjson = resolved.api_type() == ApiType::OllamaNative;
        loop {
            let chunk = tokio::select! {
                c = stream.next() => c,
                _ = cancel.cancelled() => anyhow::bail!("cancelled"),
            };
            match chunk {
                Some(Ok(bytes)) => {
                    let events = if ndjson { lines.feed(&bytes) } else { parser.feed(&bytes) };
                    for ev in events {
                        reducer.feed(&ev, &deltas);
                    }
                }
                Some(Err(e)) => anyhow::bail!("stream error: {e:#}"),
                None => break,
            }
        }
        let rest = if ndjson { lines.finish() } else { parser.finish() };
        for ev in rest {
            reducer.feed(&ev, &deltas);
        }
        let response = reducer.finish()?;
        if let Some(sink) = &self.usage {
            sink.counted(&resolved.provider.id, &resolved.model.id, kagent_core::model::current_source(), &response.usage);
        }
        Ok(response)
    }
}

#[async_trait]
impl ModelClient for ProvidersClient {
    async fn complete(
        &self,
        request: ModelRequest,
        deltas: mpsc::UnboundedSender<ModelDelta>,
        cancel: CancellationToken,
    ) -> anyhow::Result<ModelResponse> {
        self.complete_inner(request, deltas, cancel).await
    }
}

mod util {
    pub fn short(s: &str) -> String {
        let mut out: String = s.chars().take(300).collect();
        if out.len() < s.len() {
            out.push_str("...");
        }
        out.replace('\n', " ")
    }
}

#[cfg(test)]
pub(crate) mod tests;
