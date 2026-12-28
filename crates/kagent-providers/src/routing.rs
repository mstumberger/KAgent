//! Where a provider's requests go (models.md sections 12 and 15). A plain provider's base is the API's own and each
//! API type adds its path (`client.rs`). `Routing::Opencode` has one base with a family of paths under it; the model's
//! API type picks the family, so the same base serves chat completions, responses, Anthropic messages and Gemini.

use crate::config::{ApiConfig, ApiType, Routing};

/// The base the API type of a request appends its own path to.
pub fn api_base(api: &ApiConfig, api_type: ApiType) -> String {
    let base = api.base_url.trim_end_matches('/');
    match (api.routing, api_type) {
        (Some(Routing::Opencode), ApiType::OpenaiChatCompletions | ApiType::OpenaiResponses) => format!("{base}/openai/v1"),
        (Some(Routing::Opencode), ApiType::AnthropicMessages) => format!("{base}/anthropic"),
        (Some(Routing::Opencode), ApiType::GeminiGenerateContent) => format!("{base}/google/v1beta"),
        _ => base.to_string(),
    }
}

/// `GET` of the model list when the provider's own list is not at `<base>/models`.
pub fn models_url(api: &ApiConfig) -> Option<String> {
    matches!(api.routing, Some(Routing::Opencode)).then(|| format!("{}/v1/models", api.base_url.trim_end_matches('/')))
}

/// `POST` of embeddings.
pub fn embeddings_url(api: &ApiConfig) -> String {
    format!("{}/embeddings", api_base(api, ApiType::OpenaiChatCompletions))
}

/// `POST` of the questions to a decision model (decision.md section 3).
pub fn decide_url(api: &ApiConfig) -> String {
    format!("{}/systemone", api_base(api, ApiType::OpenaiChatCompletions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(base: &str, routing: Option<Routing>) -> ApiConfig {
        ApiConfig { api_type: ApiType::OpenaiChatCompletions, base_url: base.into(), headers: Default::default(), auth: None, routing }
    }

    #[test]
    fn opencode_has_a_family_of_paths_under_one_base() {
        let a = api("https://opencode.ai/inference/", Some(Routing::Opencode));
        assert_eq!(api_base(&a, ApiType::OpenaiChatCompletions), "https://opencode.ai/inference/openai/v1");
        assert_eq!(api_base(&a, ApiType::OpenaiResponses), "https://opencode.ai/inference/openai/v1");
        assert_eq!(api_base(&a, ApiType::AnthropicMessages), "https://opencode.ai/inference/anthropic");
        assert_eq!(api_base(&a, ApiType::GeminiGenerateContent), "https://opencode.ai/inference/google/v1beta");
        assert_eq!(models_url(&a).as_deref(), Some("https://opencode.ai/inference/v1/models"));
        assert_eq!(embeddings_url(&a), "https://opencode.ai/inference/openai/v1/embeddings");
        let go = api("https://opencode.ai/inference/go", Some(Routing::Opencode));
        assert_eq!(api_base(&go, ApiType::OpenaiResponses), "https://opencode.ai/inference/go/openai/v1");
    }

    #[test]
    fn a_plain_provider_keeps_its_base() {
        let a = api("https://api.example.com/v1/", None);
        for t in [ApiType::OpenaiChatCompletions, ApiType::AnthropicMessages, ApiType::GeminiGenerateContent] {
            assert_eq!(api_base(&a, t), "https://api.example.com/v1");
        }
        assert_eq!(models_url(&a), None);
        assert_eq!(embeddings_url(&a), "https://api.example.com/v1/embeddings");
        assert_eq!(decide_url(&a), "https://api.example.com/v1/systemone");
    }
}
