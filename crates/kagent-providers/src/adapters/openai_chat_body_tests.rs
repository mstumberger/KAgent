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

fn roles(body: &Value) -> Vec<String> {
    body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().to_string()).collect()
}

fn call(id: &str) -> ToolCall {
    ToolCall { id: id.into(), name: "sys".into(), input: json!({}) }
}

#[test]
fn two_assistant_messages_in_a_row_are_one_with_the_text_and_the_call() {
    // The voice shape of session d2469339 (diagnosis F4): an answer spoken, then the same step's call in a message of its own.
    let f = fx();
    let c1 = call("c1");
    let messages = vec![Message::user("hi"), Message::assistant("let me look", vec![]), Message::assistant("", vec![c1.clone()]), Message::tool_result(&c1, "ok", false), Message::user("next")];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user", "assistant", "tool", "user"]);
    assert_eq!(body["messages"][2]["content"], "let me look");
    assert_eq!(body["messages"][2]["tool_calls"][0]["id"], "c1");
    // Texts join, calls and reasoning follow each other.
    let mut a = Message::assistant("one", vec![call("a")]);
    a.reasoning = Some("r1".into());
    let mut b = Message::assistant("two", vec![call("b")]);
    b.reasoning = Some("r2".into());
    let mut f = fx();
    f.config.replay_reasoning = true;
    let body = build_body(&params(&f, &[Message::user("go"), a, b]));
    let m = &body["messages"][2];
    assert_eq!((m["content"].as_str(), m["reasoning_content"].as_str()), (Some("one\n\ntwo"), Some("r1\n\nr2")));
    assert_eq!(m["tool_calls"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn a_message_with_nothing_in_it_is_not_sent_and_the_neighbours_join() {
    let f = fx();
    let messages = vec![Message::user("a"), Message::assistant("", vec![]), Message::user(""), Message::user("b"), Message::assistant("  ", vec![]), Message::assistant("answer", vec![])];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user", "assistant"]);
    assert_eq!(body["messages"][1]["content"], "a\n\nb");
    assert_eq!(body["messages"][2]["content"], "answer");
}

#[test]
fn a_note_between_the_calls_and_their_last_result_waits_for_the_results() {
    let f = fx();
    let (c1, c2) = (call("c1"), call("c2"));
    let note = Message::user("[note from the daemon] time").with_via(kagent_core::protocol::Via::Note);
    let messages = vec![Message::user("go"), Message::assistant("", vec![c1.clone(), c2.clone()]), Message::tool_result(&c1, "r1", false), note, Message::tool_result(&c2, "r2", false), Message::assistant("done", vec![])];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user", "assistant", "tool", "tool", "user", "assistant"], "both results follow their calls, the note follows the results");
    assert_eq!((body["messages"][3]["tool_call_id"].as_str(), body["messages"][4]["tool_call_id"].as_str()), (Some("c1"), Some("c2")));
    assert_eq!(body["messages"][5]["content"], "[note from the daemon] time");
    // After the results, notes stay where they are and join the user message that follows.
    let messages = vec![Message::user("go"), Message::assistant("", vec![c1.clone()]), Message::tool_result(&c1, "r1", false), Message::user("[note from the daemon] a").with_via(kagent_core::protocol::Via::Note), Message::user("[note from the daemon] b").with_via(kagent_core::protocol::Via::Note)];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user", "assistant", "tool", "user"]);
    assert_eq!(body["messages"][4]["content"], "[note from the daemon] a\n\n[note from the daemon] b");
}

#[test]
fn a_call_without_a_result_loses_nothing_and_the_order_stays() {
    // An interrupted turn the loop did not repair: the call stays, the owner's next message follows it, nothing is dropped or moved past another message.
    let f = fx();
    let messages = vec![Message::user("go"), Message::assistant("", vec![call("c1")]), Message::user("again"), Message::assistant("ok", vec![])];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user", "assistant", "user", "assistant"]);
    assert_eq!(body["messages"][2]["tool_calls"][0]["id"], "c1");
    assert_eq!(body["messages"][3]["content"], "again");
}

#[test]
fn an_image_survives_the_merge_of_user_messages() {
    let f = fx();
    let messages = vec![Message::user("before"), Message::assistant("", vec![]), super::super::message_with_image(""), Message::assistant(" ", vec![]), Message::user("after")];
    let body = build_body(&params(&f, &messages));
    assert_eq!(roles(&body), ["system", "user"], "the empty assistant messages are gone, the three user messages are one");
    assert_eq!(
        body["messages"][1]["content"],
        json!([
            {"type": "text", "text": "before"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQIDBA=="}},
            {"type": "text", "text": "after"}
        ])
    );
}


fn tool_call(id: &str, name: &str, input: Value) -> ToolCall {
    ToolCall { id: id.into(), name: name.into(), input }
}

/// What the builder of master (e7e16d60) wrote for an already well-ordered conversation, written out by hand from its code: the system message first,
/// each user message as plain text (or as parts when it has an image), an assistant message with no text as `content: null` with its calls, a tool
/// result with its `name`. Another provider than a llama.cpp server on this machine gets exactly this (local-models.md section 13E.3).
#[test]
fn a_well_ordered_conversation_gives_other_providers_the_body_master_gave() {
    let c1 = tool_call("c1", "disk_info", json!({}));
    let c2 = tool_call("c2", "sys", json!({"a": 1}));
    let messages = vec![
        Message::user("hi"),
        Message::assistant("hello", vec![]),
        Message::user("check the disk"),
        Message::assistant("", vec![c1.clone(), c2.clone()]),
        Message::tool_result(&c1, "disk ok", false),
        Message::tool_result(&c2, "fine", false),
        super::super::message_with_image("what is this"),
        Message::assistant("a square", vec![]),
    ];
    // A cloud provider: replay of reasoning off (the default), even where a message carries stored reasoning.
    let mut with_reasoning = messages.clone();
    with_reasoning[3].reasoning = Some("thought".into());
    let f = fx();
    let expected = json!({
        "model": "test-model",
        "messages": [
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": "hello"},
            {"role": "user", "content": "check the disk"},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "disk_info", "arguments": "{}"}},
                {"id": "c2", "type": "function", "function": {"name": "sys", "arguments": "{\"a\":1}"}}
            ]},
            {"role": "tool", "tool_call_id": "c1", "content": "disk ok", "name": "disk_info"},
            {"role": "tool", "tool_call_id": "c2", "content": "fine", "name": "sys"},
            {"role": "user", "content": [
                {"type": "text", "text": "what is this"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQIDBA=="}}
            ]},
            {"role": "assistant", "content": "a square"}
        ],
        "stream": true,
        "stream_options": {"include_usage": true},
        "tools": [{"type": "function", "function": {"name": "sys", "description": "d", "parameters": {"type": "object"}}}],
        "max_tokens": f.config.max_output_tokens
    });
    assert_eq!(build_body(&params(&f, &messages)), expected);
    assert_eq!(build_body(&params(&f, &with_reasoning)), expected, "stored reasoning is never sent where it is not wanted");
}

/// The intended difference from master, for every chat completions provider: two assistant messages in a row (the voice shape: spoken text, then the
/// same step's call) are one message, and an empty message is not sent. Master sent two assistant messages, which a strict template refuses.
#[test]
fn two_assistant_messages_in_a_row_are_one_for_every_provider() {
    let c1 = tool_call("c1", "disk_info", json!({}));
    let messages = vec![
        Message::user("hello"),
        Message::assistant("let me look", vec![]),
        Message::assistant("", vec![c1.clone()]),
        Message::tool_result(&c1, "disk ok", false),
        Message::assistant("   ", vec![]),
    ];
    let f = fx();
    let body = build_body(&params(&f, &messages));
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": "hello"},
            {"role": "assistant", "content": "let me look", "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "disk_info", "arguments": "{}"}}]},
            {"role": "tool", "tool_call_id": "c1", "content": "disk ok", "name": "disk_info"}
        ])
    );
}
