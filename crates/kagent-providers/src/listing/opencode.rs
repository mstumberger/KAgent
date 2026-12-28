//! OpenCode's list, `GET <base>/v1/models` (public). Recorded 2026-11-28: `tests/fixtures/opencode_models.json`.

use serde_json::Value;

use super::{per_million, Fetched};
use crate::config::{ApiType, ModelDetails};

/// The families a model may be called through, by preference, when the list names no recommendation.
const PREFERENCE: [&str; 4] = ["chat-completions", "responses", "messages", "generate-content"];

fn api_of(name: &str) -> Option<ApiType> {
    match name {
        "chat-completions" => Some(ApiType::OpenaiChatCompletions),
        "responses" => Some(ApiType::OpenaiResponses),
        "messages" => Some(ApiType::AnthropicMessages),
        // `interactions` is Google's newer surface of the same service; both are called through generateContent.
        "interactions" | "generate-content" => Some(ApiType::GeminiGenerateContent),
        _ => None,
    }
}

fn recommended(m: &Value) -> Option<String> {
    if let Some(r) = m.get("recommended_api").and_then(Value::as_str) {
        return Some(r.to_string());
    }
    let families = m.get("api").and_then(Value::as_object)?;
    PREFERENCE.iter().find(|f| families.contains_key(**f)).map(|f| (*f).to_string())
}

pub fn parse(body: &Value) -> Vec<Fetched> {
    body.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(one).collect()
}

fn one(m: &Value) -> Option<Fetched> {
    let id = m.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())?.to_string();
    let kind_of_list = m.get("type").and_then(Value::as_str).unwrap_or("chat");
    let rec = recommended(m);
    let api_type = rec.as_deref().and_then(api_of);
    let kind = match kind_of_list {
        "chat" if api_type.is_some() => "chat",
        // A chat model with no API KAgent speaks is not used.
        "chat" => "other",
        "embedding" => "embedding",
        other => other,
    };
    let strings = |pointer: &str| -> Vec<&str> { m.pointer(pointer).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let tool = |name: &str| m.pointer(&format!("/capabilities/{name}/supported")).and_then(Value::as_bool).unwrap_or(false);
    let limit = |name: &str| m.pointer(&format!("/limit/{name}")).and_then(Value::as_u64).filter(|n| *n > 0);
    let input = per_million(m.pointer("/cost/text/input/price"), false);
    let output = per_million(m.pointer("/cost/text/output/price"), false);
    let free = kind == "chat" && input == Some(0.0) && output == Some(0.0);
    let details = ModelDetails {
        kind: kind.to_string(),
        recommended_api: rec,
        context_window: limit("context"),
        max_output_tokens: limit("output"),
        image: m.pointer("/modalities/input").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str().is_some_and(|s| s.starts_with("image/")))),
        tools: tool("tools"),
        reasoning: tool("reasoning"),
        inputs: crate::capabilities::media_of(strings("/modalities/input")),
        outputs: crate::capabilities::media_of(strings("/modalities/output")),
        image_price: (m.pointer("/cost/image/output/unit").and_then(Value::as_str) == Some("image")).then(|| per_million(m.pointer("/cost/image/output/price"), false)).flatten(),
        input_price: input,
        output_price: output,
        free,
        // OpenCode's free chat models answer only inside its own client (models.md section 15).
        gated: free,
        free_answered: None,
    };
    Some(Fetched { id, api_type: if kind == "chat" { api_type } else { None }, details: Some(details), tags: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RECORDED 2026-11-28: a trimmed copy of `https://opencode.ai/inference/v1/models` (12 of 110 models, every `recommended_api`).
    const RECORDED: &str = include_str!("../../tests/fixtures/opencode_models.json");

    fn list() -> Vec<Fetched> {
        parse(&serde_json::from_str(RECORDED).unwrap())
    }

    fn by<'a>(l: &'a [Fetched], id: &str) -> &'a Fetched {
        l.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("{id} is not in the list"))
    }

    #[test]
    fn every_recommended_api_is_routed_or_not_used() {
        let l = list();
        assert_eq!(l.len(), 12);
        for (id, api, kind) in [
            ("deepseek-v4-pro", Some(ApiType::OpenaiChatCompletions), "chat"),
            ("gpt-5", Some(ApiType::OpenaiResponses), "chat"),
            ("claude-fable-5", Some(ApiType::AnthropicMessages), "chat"),
            ("gemini-3.5-flash", Some(ApiType::GeminiGenerateContent), "chat"),
            ("text-embedding-3-small", None, "embedding"),
            ("jev-1.13", None, "decision"),
            ("gpt-image-2.5-sunburst", None, "image"),
            ("gemini-omni-1.2-flash", None, "video"),
            ("gpt-live-1", None, "realtime"),
            ("gpt-transcribe", None, "transcription"),
        ] {
            let f = by(&l, id);
            assert_eq!((f.api_type, f.details.as_ref().unwrap().kind.as_str()), (api, kind), "{id}");
        }
        assert_eq!(by(&l, "gpt-5").details.as_ref().unwrap().recommended_api.as_deref(), Some("responses"));
        assert_eq!(by(&l, "gemini-3.5-flash").details.as_ref().unwrap().recommended_api.as_deref(), Some("interactions"));
        // Only chat models have a job.
        assert_eq!(by(&l, "gpt-5").roles(), Some(vec!["chat".to_string()]));
        for id in ["text-embedding-3-small", "jev-1.13", "gpt-live-1"] {
            assert_eq!(by(&l, id).roles(), Some(Vec::new()), "{id}");
        }
    }

    #[test]
    fn limits_images_tools_reasoning_and_prices_come_from_the_list() {
        let l = list();
        let d = by(&l, "claude-fable-5").details.clone().unwrap();
        assert_eq!((d.context_window, d.max_output_tokens), (Some(1_000_000), Some(128_000)));
        assert_eq!((d.image, d.tools), (true, true));
        assert_eq!((d.input_price, d.output_price, d.free, d.gated), (Some(10.0), Some(50.0), false, false));
        let d = by(&l, "gpt-5").details.clone().unwrap();
        assert_eq!((d.context_window, d.max_output_tokens, d.input_price, d.output_price), (Some(400_000), Some(128_000), Some(1.07), Some(8.5)));
        let d = by(&l, "text-embedding-3-small").details.clone().unwrap();
        assert_eq!((d.context_window, d.max_output_tokens, d.input_price), (Some(8192), None, Some(0.02)), "an output limit of 0 is none");
        assert!(!d.free, "only chat models are free ones");
        let d = by(&l, "gpt-image-2.5-sunburst").details.clone().unwrap();
        assert_eq!(d.context_window, None, "0 is none");
    }

    #[test]
    fn a_free_chat_model_is_gated_and_a_paid_one_is_not() {
        let l = list();
        let free: Vec<&str> = l.iter().filter(|f| f.details.as_ref().unwrap().free).map(|f| f.id.as_str()).collect();
        assert_eq!(free, vec!["big-pickle", "mimo-v2.6-flash-free"]);
        for id in free {
            let d = by(&l, id).details.clone().unwrap();
            assert!(d.gated && d.locked() && d.free_answered.is_none(), "{id}");
            assert_eq!((d.input_price, d.output_price), (Some(0.0), Some(0.0)));
        }
        assert!(!by(&l, "deepseek-v4-pro").details.as_ref().unwrap().locked());
        let mut d = by(&l, "big-pickle").details.clone().unwrap();
        d.free_answered = Some(true);
        assert!(!d.locked(), "a test call that answered 200 unlocks it");
        d.free_answered = Some(false);
        assert!(d.locked());
    }

    #[test]
    fn without_a_recommendation_the_families_decide_and_a_chat_model_with_none_is_not_used() {
        // From the shape of the recorded list (the `api` object of a model), with the recommendation taken out.
        let body = serde_json::json!({"data": [
            {"id": "a", "type": "chat", "api": {"messages": {}, "responses": {}}},
            {"id": "b", "type": "chat", "api": {"generate-content": {}}},
            {"id": "c", "type": "chat", "api": {"something-new": {}}},
            {"id": "", "type": "chat"}]});
        let l = parse(&body);
        assert_eq!(l.len(), 3, "a row with no id is dropped");
        assert_eq!(l[0].api_type, Some(ApiType::OpenaiResponses), "responses before messages");
        assert_eq!(l[1].api_type, Some(ApiType::GeminiGenerateContent));
        assert_eq!((l[2].api_type, l[2].details.as_ref().unwrap().kind.as_str()), (None, "other"));
    }

    #[test]
    fn the_details_layer_gives_the_config_what_the_list_says() {
        let l = list();
        let p = by(&l, "claude-fable-5").details.as_ref().unwrap().patch(ApiType::AnthropicMessages);
        assert_eq!((p.context_window, p.max_output_tokens, p.supports_image, p.supports_tool_call), (Some(1_000_000), Some(128_000), Some(true), Some(true)));
        let reasoning = by(&l, "big-pickle").details.as_ref().unwrap();
        assert_eq!(reasoning.patch(ApiType::OpenaiChatCompletions).reasoning_levels, None, "no level 'enabled' for chat completions: it would be sent as reasoning_effort");
        assert_eq!(reasoning.patch(ApiType::GeminiGenerateContent).reasoning_levels, Some(vec!["disabled".to_string(), "enabled".to_string()]));
    }
}
