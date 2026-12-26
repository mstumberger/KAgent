//! Tests of the reasoning replay and the template shapes against the fake llama.cpp server (moved from tests_llama.rs).

use super::*;

/// The two steps of a tool loop: step 1 streams reasoning and a call, step 2 text. FIXTURES: from the diagnosis of 2026-12-23, not recorded.
fn tool_loop_script() -> Vec<Vec<String>> {
    vec![
        vec![
            r#"{"choices":[{"delta":{"reasoning_content":"check disk first"}}]}"#.into(),
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"disk_info","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#.into(),
        ],
        vec![r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#.into()],
    ]
}

/// Run the loop of `tool_loop_script` against a fake whose template does (`wants`) or does not keep reasoning; the bodies it got.
async fn run_tool_loop(wants: bool) -> (ModelResponse, Vec<Value>) {
    let mut p = props(16_384);
    p["chat_template_caps"] = json!({"supports_preserve_reasoning": wants});
    let (base, f) = fake(16_384, Some(p)).await;
    *f.script.lock().unwrap() = tool_loop_script();
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(owner_store(dir.path(), &base, "", Default::default())).with_server_facts();
    let first = ask(&client, request_for("custom::m")).await.unwrap();
    let mut assistant = Message::assistant(first.text.clone(), first.tool_calls.clone());
    assistant.reasoning = first.reasoning.clone();
    let mut second = request_for("custom::m");
    second.messages = vec![Message::user("hi"), assistant.clone(), Message::tool_result(&first.tool_calls[0], "disk ok", false)];
    ask(&client, second).await.unwrap();
    let bodies = f.bodies.lock().unwrap().clone();
    (first, bodies)
}

#[tokio::test]
async fn a_server_whose_template_keeps_reasoning_gets_it_back_on_the_next_step() {
    // Sequence C of the diagnosis: before, the second body had no `reasoning_content` and the template showed an empty think for the step.
    let (first, bodies) = run_tool_loop(true).await;
    assert_eq!(first.reasoning.as_deref(), Some("check disk first"));
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[1]["messages"][1]["role"], "assistant");
    assert_eq!(bodies[1]["messages"][1]["reasoning_content"], "check disk first");
    assert!(bodies[0].to_string().find("reasoning_content").is_none(), "nothing to send back on the first request");
}

#[tokio::test]
async fn a_server_that_does_not_say_it_wants_reasoning_gets_the_body_it_always_got() {
    let (first, bodies) = run_tool_loop(false).await;
    assert_eq!(first.reasoning, None, "not stored: it would only be counted and never sent");
    assert!(!bodies[1].to_string().contains("reasoning_content"));
}

#[tokio::test]
async fn the_levels_are_the_ones_the_template_takes_and_off_is_sent_as_off() {
    // Sequence D of the diagnosis. FIXTURE: from the diagnosis of 2026-12-23, not recorded (`/props` of the owner's Qwen4 router).
    let mut p = props(16_384);
    p["chat_template_caps"] = json!({"reasoning_effort_levels": ["low", "high", "xhigh"], "reasoning_effort_rejected": ["minimal", "medium", "max"]});
    let (base, f) = fake(16_384, Some(p)).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    assert_eq!(store.resolve("custom::m").unwrap().config.reasoning_levels, ["disabled", "enabled"], "before the server is read: today's levels");
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    ask(&client, request_for("custom::m")).await.unwrap();
    let config = store.resolve("custom::m").unwrap().config;
    assert_eq!(config.reasoning_levels, ["off", "low", "high", "xhigh"], "what the server reports, off first, never `enabled`");
    for (level, sent) in [("off", Some("off")), ("high", Some("high")), ("xhigh", Some("xhigh"))] {
        let mut request = request_for("custom::m");
        request.options.reasoning_level = Some(level.into());
        ask(&client, request).await.unwrap();
        let bodies = f.bodies.lock().unwrap().clone();
        assert_eq!(bodies.last().unwrap()["reasoning_effort"].as_str(), sent, "{level}");
    }
    // Today's `enabled` is a word the template refuses: this is why it is not offered.
    let mut request = request_for("custom::m");
    request.options.reasoning_level = Some("enabled".into());
    let err = format!("{:#}", ask(&client, request).await.unwrap_err());
    assert!(err.contains("Unexpected reasoning effort"), "{err}");

    // The owner's own levels on the row win; a server that reports none keeps the catch-all's.
    let dir2 = tempfile::tempdir().unwrap();
    let own = ModelConfigPatch { reasoning_levels: Some(vec!["low".into()]), ..Default::default() };
    let store2 = owner_store(dir2.path(), &base, "", own);
    ask(&ProvidersClient::new(store2.clone()).with_server_facts(), request_for("custom::m")).await.unwrap();
    assert_eq!(store2.resolve("custom::m").unwrap().config.reasoning_levels, ["low"]);
    let (plain_base, _f) = fake(16_384, Some(props(16_384))).await;
    let dir3 = tempfile::tempdir().unwrap();
    let store3 = owner_store(dir3.path(), &plain_base, "", Default::default());
    ask(&ProvidersClient::new(store3.clone()).with_server_facts(), request_for("custom::m")).await.unwrap();
    assert_eq!(store3.resolve("custom::m").unwrap().config.reasoning_levels, ["disabled", "enabled"]);
}

#[tokio::test]
async fn a_strict_template_takes_the_notes_and_the_voice_shape_of_the_stored_sessions() {
    // Sequences A and B of the diagnosis; the fake refuses any body that breaks a role rule with llama.cpp's own 500 / 400.
    let (base, f) = fake(16_384, None).await;
    let dir = tempfile::tempdir().unwrap();
    let client = ProvidersClient::new(owner_store(dir.path(), &base, "", Default::default()));
    let note = |t: &str| Message::user(format!("[note from the daemon] {t}")).with_via(kagent_core::protocol::Via::Note);
    let c1 = kagent_core::protocol::ToolCall { id: "c1".into(), name: "disk_info".into(), input: json!({}) };
    let mut a = request_for("custom::m");
    a.messages = vec![Message::user("review the project"), note("17:05"), note("17:07")];
    assert_eq!(ask(&client, a).await.unwrap().text, "done");
    // The shape of session d2469339 at positions 9 to 11: spoken text, then the same step's call in a message of its own, its result, the owner's prompt.
    let mut b = request_for("custom::m");
    b.messages = vec![Message::user("hello"), Message::assistant("let me look", vec![]), Message::assistant("", vec![c1.clone()]), Message::tool_result(&c1, "disk ok", false), note("17:09"), Message::user("and now?")];
    assert_eq!(ask(&client, b).await.unwrap().text, "done");
    let bodies = f.bodies.lock().unwrap().clone();
    assert_eq!(bodies[1]["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect::<Vec<_>>(), ["user", "assistant", "tool", "user"]);
}
