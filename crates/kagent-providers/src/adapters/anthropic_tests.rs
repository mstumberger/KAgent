//! The anthropic-messages adapter: the body, the reducer, thinking round trips (moved out of `anthropic.rs` to keep it under 400 lines).

use super::*;

fn one_tool() -> ToolSpec {
    ToolSpec { name: "sys".into(), description: "d".into(), input_schema: json!({"type": "object"}) }
}

struct Fx {
    tools: Vec<ToolSpec>,
    options: ModelOptions,
    config: ModelConfig,
}

fn fx() -> Fx {
    Fx { tools: vec![one_tool()], options: ModelOptions::default(), config: ModelConfig::default() }
}

fn params<'a>(f: &'a Fx, messages: &'a [Message]) -> BodyParams<'a> {
    BodyParams {
        model_id: "claude-x",
        system: "be brief",
        messages,
        tools: &f.tools,
        options: &f.options,
        config: &f.config,
        caching: Caching::Auto,
        layout: RequestLayout::default(),
        anthropic_api: false,
    }
}

#[test]
fn url_normalization() {
    assert_eq!(messages_url("https://api.anthropic.com/v1"), "https://api.anthropic.com/v1/messages");
    assert_eq!(messages_url("https://api.anthropic.com"), "https://api.anthropic.com/v1/messages");
    assert_eq!(messages_url("https://api.z.ai/api/anthropic"), "https://api.z.ai/api/anthropic/v1/messages");
}

#[test]
fn body_maps_history() {
    let call = ToolCall { id: "t1".into(), name: "sys".into(), input: json!({"a": 1}) };
    let messages = vec![
        Message::user("hi"),
        Message::assistant("let me check", vec![call.clone()]),
        Message::tool_result(&call, "done", false),
    ];
    let f = fx();
    let body = build_body(&params(&f, &messages));
    assert_eq!(body["system"], "be brief");
    assert_eq!(body["max_tokens"], 8192);
    assert_eq!(body["messages"][0]["content"][0]["text"], "hi");
    assert_eq!(body["messages"][1]["content"][0]["type"], "text");
    assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
    assert_eq!(body["messages"][1]["content"][1]["input"]["a"], 1);
    assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
    assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "t1");
    assert_eq!(body["tools"][0]["name"], "sys");
}

#[test]
fn reducer_streams_text_thinking_and_call() {
    let mut r = Reducer::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    for data in [
        r#"{"type":"message_start","message":{"usage":{"input_tokens":7}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"sys"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"a\":"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"1}"}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#,
    ] {
        r.feed(&SseEvent { event: None, data: data.into() }, &tx);
    }
    let out = r.finish();
    assert_eq!(out.text, "Hi");
    assert_eq!(out.usage.input_tokens, 7);
    assert_eq!(out.usage.output_tokens, 9);
    assert_eq!(out.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(out.tool_calls.len(), 1);
    assert_eq!(out.tool_calls[0].input, json!({"a": 1}));
}

#[test]
fn the_prompt_counts_its_cached_part_and_the_last_delta_wins() {
    let usage = |events: &[&str]| {
        let mut r = Reducer::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        for data in events {
            r.feed(&SseEvent { event: None, data: (*data).into() }, &tx);
        }
        r.finish().usage
    };
    // Anthropic: the cached part is counted apart from `input_tokens` (context.md section 4.1).
    let u = usage(&[r#"{"type":"message_start","message":{"usage":{"input_tokens":120,"cache_read_input_tokens":84000,"cache_creation_input_tokens":800}}}"#, r#"{"type":"message_delta","delta":{},"usage":{"output_tokens":40}}"#]);
    assert_eq!((u.input_tokens, u.cache_read_tokens, u.cache_write_tokens, u.output_tokens), (84_920, 84_000, 800, 40));
    // FIXTURE: from documentation, not recorded (DeepSeek's anthropic endpoint: the whole usage in the last message_delta).
    let u = usage(&[r#"{"type":"message_start","message":{"usage":{"input_tokens":0,"output_tokens":0}}}"#, r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"input_tokens":212,"cache_read_input_tokens":150016,"cache_creation_input_tokens":0,"output_tokens":321}}"#]);
    assert_eq!((u.input_tokens, u.cache_read_tokens, u.cache_write_tokens, u.output_tokens), (150_228, 150_016, 0, 321));
}

#[test]
fn thinking_round_trips_into_provider_state() {
    let mut r = Reducer::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    for data in [
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","thinking_signature":"sig1"}}"#,
    ] {
        r.feed(&SseEvent { event: None, data: data.into() }, &tx);
    }
    let out = r.finish();
    let state = out.provider_state.expect("thinking kept");
    assert_eq!(state[0]["signature"], "sig1");
    // And the body replays it.
    let messages = vec![Message { provider_state: Some(state), ..Message::assistant("answer", vec![]) }];
    let f = fx();
    let body = build_body(&params(&f, &messages));
    assert_eq!(body["messages"][0]["content"][0]["type"], "thinking");
}

#[test]
fn the_signature_field_of_the_api_and_the_old_name_both_fill_the_block() {
    let mut r = Reducer::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    for data in [
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-real"}}"#,
    ] {
        r.feed(&SseEvent { event: None, data: data.into() }, &tx);
    }
    let out = r.finish();
    assert_eq!(out.provider_state.expect("thinking kept")[0]["signature"], "sig-real");
}

#[test]
fn an_empty_thinking_block_is_never_kept() {
    // A redacted block (tool use): its start arrives, but no thinking and no signature follow.
    let mut r = Reducer::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    for data in [
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"text"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hi"}}"#,
    ] {
        r.feed(&SseEvent { event: None, data: data.into() }, &tx);
    }
    let out = r.finish();
    assert_eq!(out.text, "Hi");
    assert!(out.provider_state.is_none(), "an empty block cannot be replayed: the API refuses it");
}

#[test]
fn the_body_skips_thinking_blocks_the_api_would_refuse() {
    let f = fx();
    let state = json!([
        {"type": "thinking", "thinking": "", "signature": "sig"},
        {"type": "thinking", "thinking": "hm", "signature": ""},
        {"type": "redacted_thinking", "data": "red"},
        {"type": "thinking", "thinking": "hm", "signature": "sig"},
    ]);
    let messages = vec![Message { provider_state: Some(state), ..Message::assistant("answer", vec![]) }];
    let body = build_body(&params(&f, &messages));
    let blocks = body["messages"][0]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(blocks[0]["type"], "redacted_thinking");
    assert_eq!((blocks[1]["type"].as_str(), blocks[1]["signature"].as_str()), (Some("thinking"), Some("sig")));
    assert_eq!(blocks[2]["type"], "text");
}

#[test]
fn an_image_is_a_base64_block_before_the_text() {
    let f = fx();
    let messages = vec![super::super::message_with_image("what does it say"), super::super::message_with_image(""), Message::user("")];
    let body = build_body(&params(&f, &messages));
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQIDBA=="}},
                {"type": "text", "text": "what does it say"}
            ]},
            {"role": "user", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQIDBA=="}}]},
            {"role": "user", "content": [{"type": "text", "text": ""}]}
        ]),
        "no empty text block next to an image"
    );
}
