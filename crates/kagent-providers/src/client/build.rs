//! The body of a request and the reducer of its answer, per API type.

use kagent_core::model::ModelRequest;

use super::adapter::Adapter;
use super::ProvidersClient;
use crate::adapters::{anthropic, gemini, ollama, openai_chat, openai_responses};
use crate::config::ApiType;
use crate::store::ResolvedModel;

impl ProvidersClient {
    pub(super) fn build(resolved: &ResolvedModel, req: &ModelRequest) -> (serde_json::Value, Adapter) {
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
}
