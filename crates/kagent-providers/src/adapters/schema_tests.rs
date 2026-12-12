//! The schema of an answer (`ModelOptions::response_schema`) per provider format: sent where the format has a field for it and the model
//! may take it, and to no other provider (a body with an unknown field is refused by some).

use kagent_core::model::ModelOptions;
use kagent_core::protocol::Message;
use serde_json::{json, Value};

use super::{anthropic, gemini, ollama, openai_chat, openai_responses};
use crate::rules::ModelConfig;

fn bodies(config: &ModelConfig, schema: Option<Value>) -> [Value; 5] {
    let options = ModelOptions { response_schema: schema, ..Default::default() };
    let msgs = vec![Message::user("plan it")];
    macro_rules! body {
        ($m:ident) => {
            $m::build_body(&$m::BodyParams { model_id: "m", system: "s", messages: &msgs, tools: &[], options: &options, config })
        };
    }
    let anthropic = anthropic::build_body(&anthropic::BodyParams { model_id: "m", system: "s", messages: &msgs, tools: &[], options: &options, config, caching: crate::config::Caching::Auto, layout: Default::default(), anthropic_api: false });
    [body!(ollama), body!(openai_chat), body!(openai_responses), anthropic, body!(gemini)]
}

#[test]
fn ollama_gets_the_schema_as_format_and_the_others_only_when_the_model_says_so() {
    let schema = json!({"type": "object", "required": ["tasks"]});
    let plain = ModelConfig::default();
    let [ollama, chat, responses, anthropic, gemini] = bodies(&plain, Some(schema.clone()));
    assert_eq!(ollama["format"], schema);
    for (name, b) in [("chat", &chat), ("responses", &responses), ("anthropic", &anthropic), ("gemini", &gemini)] {
        assert!(!b.to_string().contains("json_schema") && b.get("format").is_none() && b.get("response_format").is_none(), "{name} must not carry a schema the model did not declare: {b}");
    }
    assert!(responses.get("text").is_none());

    let capable = ModelConfig { supports_json_schema: true, ..Default::default() };
    let [_, chat, responses, anthropic, gemini] = bodies(&capable, Some(schema.clone()));
    assert_eq!(chat["response_format"], json!({"type": "json_schema", "json_schema": {"name": "answer", "schema": schema}}));
    assert_eq!(responses["text"]["format"]["type"], "json_schema");
    assert_eq!(responses["text"]["format"]["schema"], schema);
    // No field for it (yet): nothing is sent, whatever the model's flag says.
    assert!(!anthropic.to_string().contains("json_schema") && !gemini.to_string().contains("responseSchema"));
}

#[test]
fn without_a_schema_no_body_changes() {
    for b in bodies(&ModelConfig { supports_json_schema: true, ..Default::default() }, None) {
        assert!(b.get("format").is_none() && b.get("response_format").is_none() && b.get("text").is_none(), "{b}");
    }
}
