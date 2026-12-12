//! FIXTURES: from Google's documented formats (`generateContent` and `streamGenerateContent?alt=sse`), not recorded from
//! the real service. They must be checked against real answers.

use kagent_core::agent::notice::ErrorClass;
use kagent_core::protocol::ToolCall;

use super::*;

fn spec(name: &str, schema: Value) -> ToolSpec {
    ToolSpec { name: name.into(), description: "d".into(), input_schema: schema }
}

struct Fx {
    tools: Vec<ToolSpec>,
    options: ModelOptions,
    config: ModelConfig,
}

fn fx() -> Fx {
    Fx {
        tools: vec![
            spec("disk", json!({"$schema": "http://json-schema.org/draft-07/schema#", "type": "object", "properties": {"path": {"type": "string", "additionalProperties": false}}, "additionalProperties": false})),
            spec("uptime", json!({"type": "object", "properties": {}})),
        ],
        options: ModelOptions::default(),
        config: ModelConfig::default(),
    }
}

fn body(f: &Fx, messages: &[Message]) -> Value {
    build_body(&BodyParams { model_id: "gemini-3.5-flash", system: "be brief", messages, tools: &f.tools, options: &f.options, config: &f.config })
}

fn events(raw: &[&str]) -> Vec<SseEvent> {
    raw.iter().map(|d| SseEvent { event: None, data: d.to_string() }).collect()
}

fn run(raw: &[&str]) -> (anyhow::Result<ModelResponse>, Vec<ModelDelta>) {
    let mut r = Reducer::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    for ev in events(raw) {
        r.feed(&ev, &tx);
    }
    drop(tx);
    let mut deltas = Vec::new();
    while let Ok(d) = rx.try_recv() {
        deltas.push(d);
    }
    (r.finish(), deltas)
}

#[test]
fn the_path_of_google_and_of_a_gateway() {
    assert_eq!(stream_url("https://generativelanguage.googleapis.com/v1beta", "gemini-3.5-flash"), "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash:streamGenerateContent?alt=sse");
    assert_eq!(stream_url("https://generativelanguage.googleapis.com/v1beta/openai/", "models/gemini-3.5-flash"), "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash:streamGenerateContent?alt=sse", "the compatible base is the same service");
    assert_eq!(stream_url("https://opencode.ai/inference/google/v1beta", "gemini-3.5-flash"), "https://opencode.ai/inference/google/v1beta/models/gemini-3.5-flash:streamGenerateContent?alt=sse");
}

#[test]
fn the_request_has_a_system_instruction_tools_and_the_output_limit() {
    let f = fx();
    let b = body(&f, &[Message::user("hi")]);
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], "be brief");
    assert_eq!(b["contents"], json!([{"role": "user", "parts": [{"text": "hi"}]}]));
    assert_eq!(b["generationConfig"]["maxOutputTokens"], 8192);
    let d = &b["tools"][0]["functionDeclarations"];
    assert_eq!(d[0]["name"], "disk");
    assert_eq!(d[0]["parameters"], json!({"type": "object", "properties": {"path": {"type": "string"}}}), "$schema and additionalProperties are not sent");
    assert!(d[1].get("parameters").is_none(), "no properties: no parameters");
    let mut f = fx();
    f.tools.clear();
    assert!(body(&f, &[Message::user("hi")]).get("tools").is_none());
}

#[test]
fn calls_results_and_images_are_the_parts_of_contents() {
    let f = fx();
    let c0 = ToolCall { id: "call_0".into(), name: "disk".into(), input: json!({"path": "/"}) };
    let c1 = ToolCall { id: "call_1".into(), name: "uptime".into(), input: json!({}) };
    let mut assistant = Message::assistant("checking", vec![c0.clone(), c1.clone()]);
    assistant.provider_state = Some(json!({"thoughtSignatures": {"call_0": "SIG0"}}));
    let messages = vec![super::super::message_with_image("look"), assistant, Message::tool_result(&c0, "90% used", false), Message::tool_result(&c1, "boom", true)];
    let b = body(&f, &messages);
    let c = b["contents"].as_array().unwrap();
    assert_eq!(c.len(), 3, "user, model, user (the two results are one content)");
    assert_eq!(c[0]["parts"][1]["inlineData"], json!({"mimeType": "image/png", "data": "AQIDBA=="}));
    assert_eq!(c[1]["role"], "model");
    assert_eq!(c[1]["parts"][1], json!({"functionCall": {"name": "disk", "args": {"path": "/"}}, "thoughtSignature": "SIG0"}));
    assert_eq!(c[1]["parts"][2], json!({"functionCall": {"name": "uptime", "args": {}}}), "a call with no signature has none");
    assert_eq!(c[2]["parts"][0], json!({"functionResponse": {"name": "disk", "response": {"output": "90% used"}}}));
    assert_eq!(c[2]["parts"][1], json!({"functionResponse": {"name": "uptime", "response": {"error": "boom"}}}));
}

#[test]
fn a_reasoning_level_and_the_request_patch_are_merged() {
    let mut f = fx();
    f.options.reasoning_level = Some("low".into());
    f.config.request_patch = json!({"safetySettings": []});
    let b = body(&f, &[Message::user("hi")]);
    assert_eq!(b["generationConfig"]["thinkingConfig"], json!({"thinkingLevel": "low", "includeThoughts": true}));
    assert_eq!(b["generationConfig"]["maxOutputTokens"], 8192, "merged, not replaced");
    assert_eq!(b["safetySettings"], json!([]));
    f.options.reasoning_level = Some("disabled".into());
    assert_eq!(body(&f, &[Message::user("hi")])["generationConfig"]["thinkingConfig"], json!({"thinkingBudget": 0}));
}

#[test]
fn a_streamed_answer_with_text_thoughts_two_calls_and_usage() {
    let (r, deltas) = run(&[
        r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Let me look","thought":true}]}}]}"#,
        r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Checking "}]}}]}"#,
        r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"both."},{"functionCall":{"name":"disk","args":{"path":"/"}},"thoughtSignature":"SIG0"},{"functionCall":{"name":"uptime","args":{}}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":120,"candidatesTokenCount":15,"thoughtsTokenCount":30,"totalTokenCount":165}}"#,
    ]);
    let r = r.unwrap();
    assert_eq!(r.text, "Checking both.");
    assert_eq!(r.tool_calls.len(), 2, "several calls in one answer");
    assert_eq!((r.tool_calls[0].name.as_str(), &r.tool_calls[0].input), ("disk", &json!({"path": "/"})));
    assert_eq!(r.tool_calls[1].name, "uptime");
    assert_ne!(r.tool_calls[0].id, r.tool_calls[1].id);
    assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (120, 45), "thoughts count as output");
    assert_eq!((r.usage.reasoning_tokens, r.usage.cache_read_tokens), (30, 0), "and are the reasoning part; nothing cached was said");
    assert_eq!(r.stop_reason.as_deref(), Some("STOP"));
    assert_eq!(r.provider_state.unwrap()["thoughtSignatures"][&r.tool_calls[0].id], "SIG0");
    assert!(matches!(&deltas[0], ModelDelta::Reasoning(t) if t == "Let me look"));
    assert!(matches!(&deltas[1], ModelDelta::Text(t) if t == "Checking "));
}

#[test]
fn what_the_stream_says_went_wrong_has_the_words_the_loop_knows() {
    for (error, class) in [
        (r#"{"error":{"code":429,"message":"Resource has been exhausted (e.g. check quota).","status":"RESOURCE_EXHAUSTED"}}"#, ErrorClass::Quota),
        (r#"{"error":{"code":401,"message":"API keys are not supported by this API.","status":"UNAUTHENTICATED"}}"#, ErrorClass::Key),
        (r#"{"error":{"code":403,"message":"Method doesn't allow unregistered callers.","status":"PERMISSION_DENIED"}}"#, ErrorClass::Key),
        (r#"{"error":{"code":503,"message":"The model is overloaded.","status":"UNAVAILABLE"}}"#, ErrorClass::Busy),
    ] {
        let text = format!("{:#}", run(&[error]).0.unwrap_err());
        assert!(text.starts_with("provider error "), "{text}");
        assert_eq!(ErrorClass::of(&text), class, "{text}");
        assert!(kagent_core::compact::is_capacity_error(&text), "{text}");
    }
    let text = format!("{:#}", run(&[r#"{"error":{"code":400,"message":"The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).","status":"INVALID_ARGUMENT"}}"#]).0.unwrap_err());
    assert!(text.contains("400 INVALID_ARGUMENT (context too long)"), "{text}");
    assert!(!kagent_core::compact::is_capacity_error(&text), "bad input: the fallback would fail the same way");
}

#[test]
fn a_blocked_prompt_is_an_answer_with_a_reason_and_noise_is_ignored() {
    let (r, _) = run(&["not json", r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#, r#"{"candidates":[{"finishReason":"SAFETY"}]}"#]);
    let r = r.unwrap();
    assert_eq!((r.text.as_str(), r.tool_calls.len(), r.stop_reason.as_deref()), ("", 0, Some("SAFETY")));
    assert!(r.provider_state.is_none());
}
