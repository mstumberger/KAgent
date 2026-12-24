//! Unit tests of the provider config types (moved from config.rs).

use super::*;

#[test]
fn masking() {
    assert_eq!(mask_key("sk-ant-abcdefghijkl1234"), "sk-...1234");
    assert_eq!(mask_key("short"), "****");
    assert_eq!(mask_key(""), "****");
}

#[test]
fn overlay_precedence() {
    let base = ModelConfigPatch {
        context_window: Some(100_000),
        reasoning_levels: Some(vec!["low".into()]),
        ..Default::default()
    };
    let over = ModelConfigPatch { context_window: Some(50_000), ..Default::default() };
    let merged = base.overlay(&over);
    assert_eq!(merged.context_window, Some(50_000));
    assert_eq!(merged.reasoning_levels, Some(vec!["low".into()]));
}

#[test]
fn entry_defaults_of_a_file_written_before_s40() {
    let e: ModelEntry = serde_json::from_str(r#"{"id": "m"}"#).unwrap();
    assert!(e.enabled && e.smart, "smart is the default, also for an old file");
    assert_eq!(e.roles, vec!["chat".to_string()], "a row without roles is a chat model");
    // An empty list is no job, and a manual model is written as such.
    let e: ModelEntry = serde_json::from_str(r#"{"id": "m", "roles": [], "smart": false}"#).unwrap();
    assert!(e.roles.is_empty());
    assert!(!e.smart);
    assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"id":"m","name":"","enabled":true,"roles":[],"smart":false,"config":{}}"#);
}

#[test]
fn a_row_of_a_v2_file_loads_unchanged_and_is_written_without_the_new_fields() {
    let raw = r#"{"id":"m","name":"","enabled":true,"roles":["chat"],"smart":true,"config":{}}"#;
    let e: ModelEntry = serde_json::from_str(raw).unwrap();
    assert_eq!((e.api_type, e.details.is_none()), (None, true));
    assert_eq!(serde_json::to_string(&e).unwrap(), raw);
    let e: ModelEntry = serde_json::from_str(r#"{"id":"m","apiType":"openai-responses"}"#).unwrap();
    assert_eq!(e.api_type, Some(ApiType::OpenaiResponses));
    assert!(serde_json::to_string(&e).unwrap().contains(r#""apiType":"openai-responses""#));
}

#[test]
fn parses_generated_catalog() {
    let raw = include_str!("../../../../config/providers.builtin.json");
    let cat: BuiltinCatalog = serde_json::from_str(raw).expect("generated catalog parses");
    assert!(cat.templates.len() >= 20, "need >= 20 templates, got {}", cat.templates.len());
    for id in ["anthropic", "openai", "ollama", "gemini"] {
        assert!(cat.templates.iter().any(|t| t.id == id), "missing template {id}");
    }
    assert!(cat.templates.iter().any(|t| t.api.api_type == ApiType::AnthropicMessages));
    assert!(!cat.model_rules.is_empty());
    // The Claude prices (spend.md section 1; from documentation, not recorded) and no price in any other template.
    let anthropic = cat.templates.iter().find(|t| t.id == "anthropic").unwrap();
    let fable = &anthropic.token_prices["claude-fable-5-2"];
    assert_eq!((fable.input, fable.output, fable.cache_read, fable.cache_write, fable.currency.as_str()), (8_000_000, 40_000_000, Some(200_000), Some(10_000_000), "USD"));
    assert_eq!(anthropic.token_prices.len(), 4);
    assert!(cat.templates.iter().filter(|t| t.id != "anthropic").all(|t| t.token_prices.is_empty()));
}
