//! Tests of the request body of the chat completions adapter.
use super::*;
use kagent_core::protocol::ToolCall;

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
        model_id: "test-model",
        system: "be brief",
        messages,
        tools: &f.tools,
        options: &f.options,
        config: &f.config,
    }
}

#[test]
fn body_shape() {
    let mut assistant = Message::assistant("thinking out loud", vec![ToolCall {
        id: "call_1".into(),
        name: "system_info".into(),
        input: json!({"x": 1}),
    }]);
    assistant.provider_state = None;
    let messages = vec![
        Message::user("hi"),
        assistant,
        Message::tool_result(&ToolCall { id: "call_1".into(), name: "system_info".into(), input: json!({}) }, "result", false),
    ];
    let f = fx();
    let body = build_body(&params(&f, &messages));
    assert_eq!(body["model"], "test-model");
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["content"], "hi");
    assert_eq!(body["messages"][2]["tool_calls"][0]["function"]["name"], "system_info");
    assert_eq!(body["messages"][2]["tool_calls"][0]["function"]["arguments"], "{\"x\":1}");
    assert_eq!(body["messages"][3]["role"], "tool");
    assert_eq!(body["messages"][3]["tool_call_id"], "call_1");
    assert_eq!(body["tools"][0]["function"]["name"], "sys");
    assert_eq!(body["stream"], true);
}

#[test]
fn an_image_is_a_data_url_part() {
    let f = fx();
    let messages = vec![super::super::message_with_image("what does it say"), super::super::message_with_image(""), Message::user("plain")];
    let body = build_body(&params(&f, &messages));
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": [
                {"type": "text", "text": "what does it say"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQIDBA=="}},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQIDBA=="}},
                {"type": "text", "text": "plain"}
            ]}
        ])
    );
    // An image without pixels (older than the last 6 messages) is not sent.
    let mut old = super::super::message_with_image("old");
    old.images[0].data = None;
    assert_eq!(build_body(&params(&f, &[old]))["messages"][1], json!({"role": "user", "content": "old"}));
}

#[test]
fn a_prompt_and_daemon_notes_go_out_as_one_user_message() {
    // The 2026-12-20 Devstral 500: the prompt and two daemon notes were three user messages in a row.
    let f = fx();
    let note = |t: &str| Message::user(format!("[note from the daemon, not from the owner; it is not an approval]\n- Local time now: {t} (UTC+01:00).")).with_via(kagent_core::protocol::Via::Note);
    let messages = vec![Message::user("review project"), note("17:05"), note("17:07")];
    let body = build_body(&params(&f, &messages));
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2, "system + one user message: {msgs:?}");
    let text = msgs[1]["content"].as_str().unwrap();
    assert!(text.starts_with("review project\n\n[note from the daemon"), "{text}");
    assert!(text.ends_with("17:07 (UTC+01:00)."), "{text}");
}

#[test]
fn roles_alternate_after_tool_turns_and_notes() {
    let f = fx();
    let call = ToolCall { id: "c1".into(), name: "sys".into(), input: json!({}) };
    let messages = vec![
        Message::user("hi"),
        Message::assistant("", vec![call.clone()]),
        Message::tool_result(&call, "ok", false),
        Message::assistant("done", vec![]),
        Message::user("next"),
        Message::user("[note from the daemon] time").with_via(kagent_core::protocol::Via::Note),
    ];
    let body = build_body(&params(&f, &messages));
    let roles: Vec<&str> = body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "assistant", "user"]);
    assert_eq!(body["messages"][5]["content"], "next\n\n[note from the daemon] time");
}

#[test]
fn reasoning_goes_back_only_where_the_server_wants_it_and_nothing_else_changes() {
    let call = ToolCall { id: "c1".into(), name: "sys".into(), input: json!({}) };
    let mut thought = Message::assistant("", vec![call.clone()]);
    thought.reasoning = Some("check disk first".into());
    let with = vec![Message::user("hi"), thought.clone(), Message::tool_result(&call, "ok", false), Message::assistant("done", vec![])];
    let without: Vec<Message> = with.iter().cloned().map(|m| Message { reasoning: None, ..m }).collect();
    // Every other provider (replay off, the default): the body is the same as for messages that carry no reasoning, byte for byte.
    let f = fx();
    assert_eq!(build_body(&params(&f, &with)), build_body(&params(&f, &without)));
    assert!(!build_body(&params(&f, &with)).to_string().contains("reasoning_content"));
    // And it is the body this adapter always made (OpenAI, Gemini's compatible API, Ollama's `/v1`, an unknown server).
    assert_eq!(
        build_body(&params(&f, &with))["messages"],
        json!([
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "sys", "arguments": "{}"}}]},
            {"role": "tool", "tool_call_id": "c1", "content": "ok", "name": "sys"},
            {"role": "assistant", "content": "done"}
        ])
    );
    // A server that keeps reasoning: `reasoning_content` on the assistant message that had it, none on the one that had none.
    let mut f = fx();
    f.config.replay_reasoning = true;
    let body = build_body(&params(&f, &with));
    assert_eq!(body["messages"][2]["reasoning_content"], "check disk first");
    assert!(body["messages"][4].get("reasoning_content").is_none());
    // An old stored message without reasoning loads and goes out as before, flag or not.
    assert_eq!(build_body(&params(&f, &without)), build_body(&params(&fx(), &without)));
}

