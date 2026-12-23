//! API type adapters. Each adapter has a pure `build_body` + `Reducer` (unit tested
//! against SSE fixtures) and a small streaming entry used by `client.rs`.

pub mod anthropic;
pub mod anthropic_cache;
pub mod anthropic_thinking;
pub mod gemini;
pub mod ollama;
pub mod openai_chat;
mod openai_chat_body;
pub mod openai_responses;
#[cfg(test)]
mod schema_tests;

use serde_json::Value;

use kagent_core::model::ModelOptions;

use crate::rules::ModelConfig;

/// Deep-merge `over` into `base` (objects recursively, everything else replaced).
pub fn deep_merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(k) {
                    Some(slot) if slot.is_object() && v.is_object() => deep_merge(slot, v),
                    Some(slot) => *slot = v.clone(),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

/// The request fragment for a reasoning level: the model's explicit patch when
/// present, else the per-API default (config.md section 3).
pub fn reasoning_patch(config: &ModelConfig, api: crate::config::ApiType, options: &ModelOptions) -> Option<Value> {
    let level = options.reasoning_level.as_deref()?;
    if let Some(patch) = config.reasoning_patches.get(level) {
        return Some(patch.clone());
    }
    match api {
        crate::config::ApiType::OpenaiChatCompletions => {
            if level == "disabled" {
                None
            } else {
                Some(serde_json::json!({ "reasoning_effort": level }))
            }
        }
        crate::config::ApiType::AnthropicMessages => match level {
            "disabled" => Some(serde_json::json!({"thinking": {"type": "disabled"}})),
            "enabled" => Some(serde_json::json!({"thinking": {"type": "adaptive"}})),
            other => Some(
                serde_json::json!({"thinking": {"type": "adaptive"}, "output_config": {"effort": other}}),
            ),
        },
        crate::config::ApiType::OpenaiResponses => Some(serde_json::json!({"reasoning": {"effort": level}})),
        crate::config::ApiType::GeminiGenerateContent => Some(match level {
            "disabled" => serde_json::json!({"generationConfig": {"thinkingConfig": {"thinkingBudget": 0}}}),
            "enabled" => serde_json::json!({"generationConfig": {"thinkingConfig": {"includeThoughts": true}}}),
            other => serde_json::json!({"generationConfig": {"thinkingConfig": {"thinkingLevel": other, "includeThoughts": true}}}),
        }),
        // ollama::build_body maps the level to `think` itself.
        crate::config::ApiType::OllamaNative => None,
    }
}

/// The pixels of a message as `(mime, base64)`, in order: only the images the request carries
/// (`ImageRef::data`, set by the agent for the last messages, vision.md section 2).
pub fn image_payloads(m: &kagent_core::protocol::Message) -> Vec<(String, String)> {
    use base64::Engine as _;
    m.images
        .iter()
        .filter_map(|i| i.data.as_ref().map(|d| (i.mime.clone(), base64::engine::general_purpose::STANDARD.encode(d.0.as_slice()))))
        .collect()
}

/// What an answer's `usage` object says it cost (usage.md section 9): `cost` in USD, and for OpenCode `opencode.billing_source` and
/// `opencode.allowance`. Only what is there: a missing, negative or non-numeric cost is no cost, and nothing is ever estimated.
pub fn read_cost(usage: &Value, into: &mut kagent_core::protocol::Usage) {
    let number = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0);
    if let Some(cost) = number(usage.get("cost")) {
        into.cost = Some(cost);
    }
    let Some(oc) = usage.get("opencode") else { return };
    if let Some(source) = oc.get("billing_source").and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 64) {
        into.billing_source = Some(source.to_string());
    }
    // The shape is not documented in what was read: an object with a total and what is left (`remaining` or `left`).
    if let Some(a) = oc.get("allowance").filter(|a| a.is_object()) {
        let (total, left) = (number(a.get("total").or_else(|| a.get("limit"))), number(a.get("remaining").or_else(|| a.get("left"))));
        if let (Some(total), Some(left)) = (total, left) {
            if total > 0.0 && left <= total {
                into.allowance = Some(kagent_core::protocol::Allowance { total, left });
            }
        }
    }
}

/// Parse tool-call arguments that accumulated as a string; invalid JSON becomes
/// `{"_raw": "..."}` so schema validation reports it back to the model.
pub fn parse_tool_arguments(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::Object(Default::default());
    }
    match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => serde_json::json!({ "_raw": raw }),
    }
}

/// A user message with one PNG of the bytes 1, 2, 3, 4 in the request (`AQIDBA==`), for the adapters' tests.
#[cfg(test)]
pub(crate) fn message_with_image(text: &str) -> kagent_core::protocol::Message {
    use kagent_core::protocol::{ImageRef, Message, Pixels};
    let image = ImageRef { id: "i1".into(), mime: "image/png".into(), width: 2, height: 2, bytes: 4, description: None, read_by: None, data: Some(Pixels(std::sync::Arc::new(vec![1, 2, 3, 4]))) };
    Message::user(text).with_images(vec![image])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cost_is_read_only_when_the_answer_says_it() {
        // FIXTURES: from OpenCode's and OpenRouter's documentation of `usage.cost`, not recorded; the allowance object is a guess at its
        // shape (not seen in what was read), so only a total with what is left is believed.
        let read = |v: Value| {
            let mut u = kagent_core::protocol::Usage::default();
            read_cost(&v, &mut u);
            u
        };
        let u = read(serde_json::json!({"prompt_tokens": 10, "cost": 0.0042, "opencode": {"billing_source": "allowance", "allowance": {"total": 10.0, "remaining": 7.5}}}));
        assert_eq!((u.cost, u.billing_source.as_deref(), u.allowance), (Some(0.0042), Some("allowance"), Some(kagent_core::protocol::Allowance { total: 10.0, left: 7.5 })));
        assert_eq!(read(serde_json::json!({"cost": 0})).cost, Some(0.0), "a free answer says 0: that is a cost of 0, shown as such");
        for bad in [serde_json::json!({}), serde_json::json!({"cost": -1}), serde_json::json!({"cost": "0.5"}), serde_json::json!({"cost": null}), serde_json::json!({"cost": f64::NAN})] {
            assert_eq!(read(bad.clone()).cost, None, "{bad}");
        }
        let u = read(serde_json::json!({"opencode": {"billing_source": "balance", "allowance": {"total": 10, "remaining": 12}}}));
        assert_eq!((u.billing_source.as_deref(), u.allowance, u.cost), (Some("balance"), None, None), "more left than the total: not believed");
        assert_eq!(read(serde_json::json!({"opencode": {"allowance": 5}})).allowance, None);
    }

    #[test]
    fn deep_merge_objects() {
        let mut base = serde_json::json!({"a": 1, "nested": {"x": 1, "y": 2}, "keep": true});
        deep_merge(&mut base, &serde_json::json!({"nested": {"y": 9, "z": 3}, "b": 2}));
        assert_eq!(base, serde_json::json!({"a": 1, "nested": {"x": 1, "y": 9, "z": 3}, "keep": true, "b": 2}));
    }

    #[test]
    fn invalid_arguments_become_raw() {
        assert_eq!(parse_tool_arguments("{\"a\": 1}"), serde_json::json!({"a": 1}));
        assert_eq!(parse_tool_arguments("not json"), serde_json::json!({"_raw": "not json"}));
        assert_eq!(parse_tool_arguments(""), serde_json::json!({}));
    }

    #[test]
    fn reasoning_defaults_per_api() {
        use crate::config::ApiType;
        let cfg = ModelConfig::default();
        let mut o = ModelOptions { reasoning_level: Some("low".into()), ..Default::default() };
        assert_eq!(
            reasoning_patch(&cfg, ApiType::OpenaiChatCompletions, &o),
            Some(serde_json::json!({"reasoning_effort": "low"}))
        );
        o.reasoning_level = Some("disabled".into());
        assert_eq!(reasoning_patch(&cfg, ApiType::OpenaiChatCompletions, &o), None);
        assert_eq!(
            reasoning_patch(&cfg, ApiType::AnthropicMessages, &o),
            Some(serde_json::json!({"thinking": {"type": "disabled"}}))
        );
    }
}
