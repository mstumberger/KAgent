//! OpenRouter's list, `GET https://openrouter.ai/api/v1/models` (public). Recorded 2026-11-28: `tests/fixtures/openrouter_models.json`.

use serde_json::Value;

use super::{per_million, Fetched};
use crate::config::ModelDetails;

/// The paths of a model that KAgent calls.
const CHAT_PATHS: [&str; 3] = ["/api/v1/chat/completions", "/api/v1/messages", "/api/v1/responses"];

pub fn parse(body: &Value) -> Vec<Fetched> {
    body.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(one).collect()
}

fn one(m: &Value) -> Option<Fetched> {
    let id = m.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())?.to_string();
    let strings = |pointer: &str| -> Vec<&str> { m.pointer(pointer).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let outputs = strings("/architecture/output_modalities");
    let paths = strings("/endpoints");
    // A model that answers on none of the chat paths (a batch-only one) or writes more than text (images, video, audio) is not a chat model.
    let answers = paths.is_empty() || paths.iter().any(|p| CHAT_PATHS.contains(p));
    let text_only = outputs.is_empty() || outputs == ["text"];
    let params = strings("/supported_parameters");
    let input = per_million(m.pointer("/pricing/prompt"), true);
    let output = per_million(m.pointer("/pricing/completion"), true);
    let details = ModelDetails {
        kind: if answers && text_only { "chat" } else { "other" }.to_string(),
        recommended_api: None,
        context_window: m.get("context_length").and_then(Value::as_u64).filter(|n| *n > 0),
        max_output_tokens: m.pointer("/top_provider/max_completion_tokens").and_then(Value::as_u64).filter(|n| *n > 0),
        image: strings("/architecture/input_modalities").contains(&"image"),
        tools: params.contains(&"tools"),
        reasoning: params.contains(&"reasoning"),
        inputs: crate::capabilities::media_of(strings("/architecture/input_modalities")),
        outputs: crate::capabilities::media_of(outputs.iter().copied()),
        image_price: per_million(m.pointer("/pricing/image"), false).filter(|p| *p > 0.0),
        input_price: input,
        output_price: output,
        free: input == Some(0.0) && output == Some(0.0),
        // OpenRouter's free models answer to any client: nothing is gated.
        gated: false,
        free_answered: None,
    };
    Some(Fetched { id, api_type: None, details: Some(details), tags: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ApiType;

    /// RECORDED 2026-11-28: a trimmed copy of `https://openrouter.ai/api/v1/models` (5 of 476 models).
    const RECORDED: &str = include_str!("../../tests/fixtures/openrouter_models.json");

    fn list() -> Vec<Fetched> {
        parse(&serde_json::from_str(RECORDED).unwrap())
    }

    fn details(l: &[Fetched], id: &str) -> ModelDetails {
        l.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("{id}")).details.clone().unwrap()
    }

    #[test]
    fn context_inputs_prices_and_parameters_come_from_the_list() {
        let l = list();
        assert_eq!(l.len(), 5);
        let d = details(&l, "inclusionai/lingsante-3.1-air-vl");
        assert_eq!((d.kind.as_str(), d.context_window, d.max_output_tokens, d.image, d.tools, d.reasoning), ("chat", Some(131_072), Some(32_768), true, true, true));
        assert!((d.input_price.unwrap() - 0.06).abs() < 1e-9 && (d.output_price.unwrap() - 0.18).abs() < 1e-9, "USD per million: {d:?}");
        let d = details(&l, "anthropic/claude-fable-5.2");
        assert!((d.input_price.unwrap() - 8.0).abs() < 1e-9);
        assert!(l.iter().all(|f| f.api_type.is_none()), "the API stays the provider's");
    }

    #[test]
    fn a_free_model_has_the_badge_and_is_not_gated() {
        let l = list();
        let d = details(&l, "baidu/ernie-5.5-flash-preview:free");
        assert!(d.free && !d.gated && !d.locked());
        assert_eq!((d.input_price, d.output_price), (Some(0.0), Some(0.0)));
        assert!(!details(&l, "anthropic/claude-fable-5.2").free);
    }

    #[test]
    fn what_writes_more_than_text_or_answers_on_no_chat_path_is_not_a_chat_model() {
        let l = list();
        assert_eq!(details(&l, "google/gemini-omni-1.2-flash").kind, "other", "writes video too");
        // From the shape of the recorded list: a model whose only endpoint is the batch one.
        let body = serde_json::json!({"data": [
            {"id": "x/batch-only", "endpoints": ["/api/v1/batches"], "architecture": {"output_modalities": ["text"]}, "pricing": {"prompt": "0.000001", "completion": "0.000002"}},
            {"id": "x/old", "architecture": {"output_modalities": ["text"]}, "pricing": {"prompt": "1e-6", "completion": "bad"}, "context_length": 0}]});
        let l = parse(&body);
        assert_eq!(details(&l, "x/batch-only").kind, "other");
        let old = details(&l, "x/old");
        assert_eq!(old.kind, "chat", "no endpoints listed: judged by its output");
        assert_eq!((old.context_window, old.output_price, old.free), (None, None, false), "a price that cannot be read is none, never 0");
        assert_eq!(old.patch(ApiType::AnthropicMessages).context_window, None);
    }
}
