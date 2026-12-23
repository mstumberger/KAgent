//! ProvidersClient: implements `kagent_core::model::ModelClient` over the registry.
//! Resolves the model ref, builds the request per API type, streams SSE with retry
//! on 429/5xx before the first byte and cancellation at any point.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use kagent_core::model::{HistoryRules, ModelClient, ModelDelta, ModelRequest, ModelResponse};

use crate::adapters::{anthropic, gemini, ollama, openai_chat, openai_responses};

mod adapter;
mod facts;
mod router_turn;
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
    /// A test's own limit for the start of an answer; None is the rule of `start_limit`.
    start_limit: Option<Duration>,
    /// The daemon's keeper of local Ollama models (footprint.md section 7.4). None in tests that do not keep.
    keep: Option<crate::keepalive::SharedKeepAlive>,
    /// Read what a llama.cpp server on this machine says about itself after a request to it (`server_facts`). Off in tests that do not ask.
    server_facts: bool,
}

/// How long a hosted provider may take to START answering (its response headers). A provider that holds a request longer is
/// treated as not reachable: the turn goes on with the next model of its route or fails with that sentence, instead of
/// leaving the owner in front of a silent chat. A local server may be loading a model and keeps the long limit.
const START_LIMIT: Duration = Duration::from_secs(75);
/// A busy provider (429, 5xx) is asked again only while this much time has not gone by since the first request.
const RETRY_WINDOW: Duration = Duration::from_secs(30);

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
            start_limit: None,
            keep: None,
            server_facts: false,
        }
    }

    /// Another HTTP client: a test's, one that resolves a test host name to a loopback fake.
    pub fn with_http(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    /// A test's limit for the start of an answer, whatever the provider's address.
    pub fn with_start_limit(mut self, limit: Duration) -> Self {
        self.start_limit = Some(limit);
        self
    }

    /// The limit for the start of an answer: `START_LIMIT` for a hosted provider, none (the request's own 600 s) for a local one.
    /// A llama.cpp router may be loading the model: never less than `router::START_LIMIT` (local-models.md section 13.6).
    fn start_limit(&self, resolved: &ResolvedModel) -> Option<Duration> {
        let limit = self.start_limit.or_else(|| (!crate::local::is_local_url(&resolved.provider.api.base_url)).then_some(START_LIMIT))?;
        Some(if crate::local::is_router(&resolved.provider) { limit.max(crate::router::START_LIMIT) } else { limit })
    }

    /// Every request to a local Ollama model asks this which `keep_alive` to send (and is told when the request ends).
    pub fn with_keep_alive(mut self, keep: crate::keepalive::SharedKeepAlive) -> Self {
        self.keep = Some(keep);
        self
    }

    /// A request to a model of an Ollama on this machine or network: the native API type, or a provider made from the `ollama` template.
    /// A router model (KAgent's own or one at another address) is never the keeper's, whatever its API type: its models sleep by the
    /// router's own idle time (local-models.md section 13C.4).
    fn is_local_ollama(resolved: &ResolvedModel) -> bool {
        !crate::local::is_router(&resolved.provider)
            && (resolved.api_type() == ApiType::OllamaNative || resolved.provider.template_id == "ollama")
            && crate::local::is_local_url(&resolved.provider.api.base_url)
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
                let limit = body.get("max_tokens").and_then(serde_json::Value::as_u64);
                (body, Adapter::Chat(openai_chat::Reducer::with_limit(limit)))
            }
            ApiType::AnthropicMessages => {
                let (body, prefix) = anthropic::build_body_bound(&anthropic::BodyParams {
                    model_id: &resolved.model.id,
                    system: &req.system,
                    messages: &req.messages,
                    tools: &req.tools,
                    options: &req.options,
                    config: &resolved.config,
                    caching: resolved.provider.caching(),
                    layout: req.layout,
                    anthropic_api: resolved.provider.is_anthropic_api(),
                });
                (body, Adapter::Anthropic(anthropic::Reducer::bound(prefix)))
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
        sink.observed(&resolved.account(), crate::usage::Observation { status, limits, seen });
    }

    async fn complete_inner(
        &self,
        request: ModelRequest,
        deltas: mpsc::UnboundedSender<ModelDelta>,
        cancel: CancellationToken,
    ) -> anyhow::Result<ModelResponse> {
        let mut resolved = self.store.resolve(&request.model_ref)?;
        if !resolved.provider.enabled {
            anyhow::bail!("provider '{}' is disabled", resolved.provider.id);
        }
        // A provider rule per project (routes.md section 12.5): a request of a project whose provider the rule refuses is not built,
        // not counted and not sent. The refusal is the sentence the turn ends with.
        if let Some(project) = kagent_core::model::current_project() {
            if let Some(why) = self.store.refusal_of(&project, &resolved) {
                tracing::info!(target: "routes", project = project.as_str(), model = request.model_ref.as_str(), "{why}");
                anyhow::bail!(why);
            }
        }
        // KAgent's own llama.cpp router is started when needed and reached where it answers now (local-models.md section 13.5).
        let flight = tokio::select! {
            r = self.store.reach(&mut resolved) => r?,
            _ = cancel.cancelled() => anyhow::bail!("cancelled"),
        };
        crate::router::ensure_reached(&resolved.provider)?;
        let router = crate::local::is_router(&resolved.provider);
        // A server on this machine that is not a router is asked for its window before the first request, so that the request is sized by
        // it; a router's model is loaded by the request first (a read would not start it), so a router is read after (local-models.md section 13D.2).
        if !router && resolved.api_type() == ApiType::OpenaiChatCompletions && self.learn((&resolved.provider.id, &resolved.model.id), &resolved.provider.api.base_url, &resolved.provider.api_key).await {
            resolved.config = self.store.configs(&resolved.provider, &resolved.model).1;
        }
        let mut turn = router_turn::RouterTurn { flight, retried: false, deltas: deltas.clone(), cancel: cancel.clone() };
        let (mut body, mut reducer) = Self::build(&resolved, &request);
        // The keeper says how long a local Ollama model stays loaded; the native API takes it in the body, the `/v1` route does not (it
        // still counts the use, so that the model is let go after idle). The guard is held until this request is over.
        let _in_flight = match (&self.keep, Self::is_local_ollama(&resolved)) {
            (Some(keep), true) => {
                let native = resolved.api_type() == ApiType::OllamaNative;
                let begun = keep.begin(&resolved.provider.api.base_url, &resolved.model.id, request.options.keep_alive.as_deref(), native);
                if let (Some(v), true) = (&begun.send, native) {
                    body["keep_alive"] = serde_json::json!(v);
                }
                Some(begun.guard)
            }
            _ => None,
        };

        // Retries only before the first byte (429/5xx), twice with backoff.
        let mut response = None;
        let started = std::time::Instant::now();
        let start_limit = self.start_limit(&resolved);
        for attempt in 0..3 {
            if cancel.is_cancelled() {
                anyhow::bail!("cancelled");
            }
            // The wait for the first byte ends at the owner's Stop and at the start limit, not only at the request's own 600 s.
            let sent = tokio::select! {
                r = async {
                    match start_limit {
                        Some(limit) => tokio::time::timeout(limit, self.request(&resolved, &body).send()).await.ok(),
                        None => Some(self.request(&resolved, &body).send().await),
                    }
                } => r,
                _ = cancel.cancelled() => anyhow::bail!("cancelled"),
                _ = self.watch_loading(router, &resolved, &deltas) => unreachable!("the watch never ends"),
            };
            let Some(sent) = sent else {
                anyhow::bail!("{} did not start answering within {} s (timed out)", resolved.provider.name, start_limit.unwrap_or_default().as_secs());
            };
            match sent {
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
                    if let Some(src) = crate::usage::quota::openrouter::limit_source(status.as_u16(), &detail) {
                        // OpenRouter says which limit was hit: one sentence for the owner, and a quota error for the fallback.
                        anyhow::bail!("{}", src.sentence);
                    }
                    if status.as_u16() == 402 && crate::listing::source_of(&resolved.provider.api) == crate::listing::Source::Openrouter {
                        // OpenRouter answers 402 when the key's credit is spent (usage.md section 10): said so, and told to the fallback as a quota.
                        anyhow::bail!("{} is out of credit (HTTP 402): {}", resolved.provider.name, util::short(&detail));
                    }
                    if router {
                        if let router_turn::Next::Again = self.after_router_failure(&mut resolved, &mut turn, status, &detail).await? {
                            continue;
                        }
                    }
                    if (status.as_u16() == 429 || status.is_server_error()) && attempt < 2 && started.elapsed() < RETRY_WINDOW {
                        tracing::warn!(attempt, %status, "model request failed, retrying: {}", util::short(&detail));
                        // The owner is told: a retry is otherwise a chat that says nothing.
                        let _ = deltas.send(ModelDelta::Status(format!("{} answered {}: asking again ({} of 3)", resolved.provider.name, status.as_u16(), attempt + 2)));
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))) => {}
                            _ = cancel.cancelled() => anyhow::bail!("cancelled"),
                        }
                        // A router may answer elsewhere after the pause (a crash): never resent to an address nobody proved.
                        if router {
                            self.reach_again(&mut resolved, &mut turn).await?;
                        }
                    } else {
                        // A full window is a 400: the server's own window is read now, so the next turn is sized by it.
                        if status.as_u16() == 400 && resolved.api_type() == ApiType::OpenaiChatCompletions {
                            if kagent_core::compact::is_capacity_error(&detail) {
                                self.forget_facts((&resolved.provider.id, &resolved.model.id));
                            }
                            self.learn((&resolved.provider.id, &resolved.model.id), &resolved.provider.api.base_url, &resolved.provider.api_key).await;
                        }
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
        if resolved.api_type() == ApiType::OpenaiChatCompletions && self.learn((&resolved.provider.id, &resolved.model.id), &resolved.provider.api.base_url, &resolved.provider.api_key).await {
            resolved.config = self.store.configs(&resolved.provider, &resolved.model).1;
        }
        let response = match reducer {
            // The OpenAI-compatible chat family reports a failure inside a 200 stream (an `error` event, or a stream
            // that holds nothing usable): name the provider, so the owner knows where the failure came from.
            Adapter::Chat(r) => {
                let mut out = r.finish().map_err(|e| anyhow::anyhow!("{}: {e}", resolved.provider.name))?;
                // The reasoning is stored with the answer only for a server that wants it back (a router's wish is known after its first answer).
                out.reasoning = openai_chat::kept_reasoning(out.reasoning, resolved.config.replay_reasoning);
                out
            }
            other => other.finish()?,
        };
        if let Some(sink) = &self.usage {
            sink.counted(&resolved.account(), &resolved.model.id, kagent_core::model::current_source(), &response.usage);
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

    /// A model of Anthropic's own API that runs the history-editing check takes no edit of earlier messages (context.md section 6.6).
    /// A reference that does not resolve (a route before its walk) has no rule.
    fn history_rules(&self, model_ref: &str) -> HistoryRules {
        let Ok(resolved) = self.store.resolve(model_ref) else { return HistoryRules::default() };
        let append_only = resolved.api_type() == ApiType::AnthropicMessages && resolved.provider.is_anthropic_api() && crate::adapters::anthropic_thinking::checks_history(&resolved.model.id);
        HistoryRules { append_only }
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
#[cfg(test)]
mod tests_source;
#[cfg(test)]
mod tests_start;
#[cfg(test)]
mod tests_router;
#[cfg(test)]
mod tests_llama;
