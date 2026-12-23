//! A fake llama-server on loopback (the recipe of the diagnosis of 2026-12-23, section 4), and the tests of how KAgent talks to it.
//! It serves `GET /props` and `POST /v1/chat/completions`, and answers a body that breaks a rule of a strict chat template the way
//! llama.cpp does. No real server, no network beyond loopback. FIXTURES: from the diagnosis of 2026-12-23, not recorded.
use std::sync::Mutex;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::tests::request_for;
use super::*;
use crate::config::ModelConfigPatch;
use kagent_core::model::ModelRequest;
use kagent_core::protocol::Message;

/// What the fake answers to `GET /props`.
pub(super) fn props(n_ctx: u64) -> Value {
    json!({"default_generation_settings": {"n_ctx": n_ctx}, "total_slots": 1})
}

#[derive(Default)]
pub(super) struct Llama {
    /// Every chat body it got.
    pub bodies: Mutex<Vec<Value>>,
    /// The head (request line and headers) of every request, in order.
    pub heads: Mutex<Vec<String>>,
    /// The `data:` events of the answers, one list per request, in order; an empty script answers one text "done".
    pub script: Mutex<Vec<Vec<String>>>,
    /// What `/props` answers: `None` is a 404.
    pub props: Mutex<Option<Value>>,
    pub n_ctx: u64,
    /// A full-window 400 makes `/props` tell the true window (a server that was restarted with another `-c`).
    pub heal: std::sync::atomic::AtomicBool,
}

impl Llama {
    pub fn gets(&self) -> Vec<String> {
        self.heads.lock().unwrap().iter().filter(|h| h.starts_with("GET ")).cloned().collect()
    }
}

/// The error llama.cpp gives to a body that breaks a rule, or `None`. Rules 1 to 4 of the diagnosis, section 4.
fn violation(body: &Value, n_ctx: u64) -> Option<(u16, String)> {
    let msgs = body["messages"].as_array().cloned().unwrap_or_default();
    let (mut prev, mut last_calls): (&str, Vec<String>) = ("system", Vec::new());
    for m in &msgs {
        let role = m["role"].as_str().unwrap_or("");
        let calls: Vec<String> = m["tool_calls"].as_array().into_iter().flatten().filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
        match role {
            "system" => {}
            "user" if prev == "user" || prev == "assistant" && !last_calls.is_empty() => return Some((500, "Conversation roles must alternate user/assistant/user/assistant/...".into())),
            "assistant" if prev == "assistant" => return Some((500, "Conversation roles must alternate user/assistant/user/assistant/...".into())),
            "assistant" => {
                let empty = m["content"].as_str().is_none_or(|t| t.trim().is_empty());
                if empty && calls.is_empty() {
                    return Some((400, "assistant message must have content or tool_calls".into()));
                }
                last_calls = calls;
            }
            "tool" => {
                if prev != "assistant" && prev != "tool" {
                    return Some((400, "tool message must follow an assistant message with tool calls".into()));
                }
                let id = m["tool_call_id"].as_str().unwrap_or("");
                if !last_calls.iter().any(|c| c == id) {
                    return Some((400, format!("tool_call_id {id} matches no tool call")));
                }
            }
            _ => {}
        }
        prev = if role == "system" { prev } else { role };
    }
    if let Some(e) = body.get("reasoning_effort").and_then(Value::as_str) {
        if !["off", "low", "high", "xhigh"].contains(&e) {
            return Some((500, format!("Unexpected reasoning effort: {e}")));
        }
    }
    let prompt = body["messages"].to_string().len() as u64 / 4;
    let asked = body["max_tokens"].as_u64().unwrap_or(0);
    (prompt + asked > n_ctx).then(|| (400, format!("request ({prompt} tokens) exceeds the available context size ({n_ctx} tokens), try increasing it")))
}

fn http(status: u16, content_type: &str, body: &str) -> String {
    let reason = if status == 200 { "OK" } else { "Error" };
    format!("HTTP/1.1 {status} {reason}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    loop {
        let mut chunk = [0u8; 8192];
        let n = sock.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let len = text[..end].to_ascii_lowercase().split("content-length:").nth(1).and_then(|r| r.lines().next()).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            if buf.len() >= end + 4 + len {
                return (text[..end].to_string(), text[end + 4..].to_string());
            }
        }
    }
    (String::from_utf8_lossy(&buf).to_string(), String::new())
}

/// The fake on a free loopback port; its base URL (with `/v1`).
pub(super) async fn fake(n_ctx: u64, answer_props: Option<Value>) -> (String, Arc<Llama>) {
    let f = Arc::new(Llama { n_ctx, props: Mutex::new(answer_props), ..Default::default() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let state = f.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let f = state.clone();
            tokio::spawn(async move {
                let (head, body) = read_request(&mut sock).await;
                f.heads.lock().unwrap().push(head.clone());
                let raw = if head.starts_with("GET /props") {
                    match f.props.lock().unwrap().clone() {
                        Some(p) => http(200, "application/json", &p.to_string()),
                        None => http(404, "application/json", r#"{"error":{"code":404,"message":"File Not Found"}}"#),
                    }
                } else {
                    let body: Value = serde_json::from_str(&body).unwrap_or_default();
                    f.bodies.lock().unwrap().push(body.clone());
                    let broken = violation(&body, f.n_ctx);
                    if broken.is_some() && f.heal.load(std::sync::atomic::Ordering::SeqCst) {
                        *f.props.lock().unwrap() = Some(props(f.n_ctx));
                    }
                    match broken {
                        Some((status, message)) => http(status, "application/json", &json!({"error": {"code": status, "message": message, "type": "exceed_context_size_error"}}).to_string()),
                        None => {
                            let events = { let mut s = f.script.lock().unwrap(); if s.is_empty() { vec![r#"{"choices":[{"delta":{"content":"done"}}]}"#.to_string()] } else { s.remove(0) } };
                            let sse: String = events.iter().map(|e| format!("data: {e}\n\n")).collect::<String>() + "data: [DONE]\n\n";
                            http(200, "text/event-stream", &sse)
                        }
                    }
                };
                let _ = sock.write_all(raw.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (base, f)
}

/// The owner's setup: provider `custom` (named lamma) at `base`, model `m` with `patch` as the owner's own values.
pub(super) fn owner_store(dir: &std::path::Path, base: &str, key: &str, patch: ModelConfigPatch) -> Arc<ProviderStore> {
    let s = ProviderStore::load(dir.join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    s.add_from_template("custom", Some("lamma".into()), Some(base.to_string()), Some(key.to_string()), Default::default(), Some(ApiType::OpenaiChatCompletions)).unwrap();
    s.update("custom", |p| {
        p.models.push(crate::config::ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: patch, api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None })
    })
    .unwrap();
    Arc::new(s)
}

async fn ask(client: &ProvidersClient, request: ModelRequest) -> anyhow::Result<ModelResponse> {
    let (tx, _rx) = mpsc::unbounded_channel();
    client.complete(request, tx, CancellationToken::new()).await
}

#[tokio::test]
async fn a_server_on_this_machine_gives_its_window_after_a_request_and_the_owner_still_wins() {
    let (base, f) = fake(16_384, Some(props(16_384))).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "k", Default::default());
    let before = store.resolve("custom::m").unwrap().config;
    assert_eq!((before.context_window, before.max_output_tokens), (32_768, 8_192), "the modest rule of a server on this machine, not 1,000,000 / 128,000");
    // Switched off (the default): no read.
    let plain = ProvidersClient::new(store.clone());
    assert_eq!(ask(&plain, request_for("custom::m")).await.unwrap().text, "done");
    assert!(f.gets().is_empty(), "a client that was not asked sends no GET /props");
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 32_768);

    let client = ProvidersClient::new(store.clone()).with_server_facts();
    ask(&client, request_for("custom::m")).await.unwrap();
    let after = store.resolve("custom::m").unwrap().config;
    assert_eq!((after.context_window, after.max_output_tokens), (16_384, 4_096), "the server's window, and a quarter of it for the output");
    let gets = f.gets();
    assert_eq!(gets.len(), 1, "one read, then it is fresh: {gets:?}");
    assert!(gets[0].starts_with("GET /props?model=m ") && gets[0].to_ascii_lowercase().contains("authorization: bearer k"), "{}", gets[0]);

    // The owner's own values win over the server's word.
    let dir2 = tempfile::tempdir().unwrap();
    let own = ModelConfigPatch { context_window: Some(5_000), max_output_tokens: Some(700), ..Default::default() };
    let store2 = owner_store(dir2.path(), &base, "", own);
    ask(&ProvidersClient::new(store2.clone()).with_server_facts(), request_for("custom::m")).await.unwrap();
    let c = store2.resolve("custom::m").unwrap().config;
    assert_eq!((c.context_window, c.max_output_tokens), (5_000, 700));
}

#[tokio::test]
async fn a_prompt_over_the_window_is_the_servers_400_and_teaches_the_window() {
    // Sequence E of the diagnosis: 40 tool results of 1,000 characters against a window of 8,192 tokens.
    let (base, _f) = fake(8192, Some(props(8192))).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    let mut request = request_for("custom::m");
    request.messages = (0..40).flat_map(|i| {
        let call = kagent_core::protocol::ToolCall { id: format!("c{i}"), name: "t".into(), input: json!({}) };
        [Message::user(format!("q{i}")), Message::assistant("", vec![call.clone()]), Message::tool_result(&call, "x".repeat(1_000), false), Message::assistant("ok", vec![])]
    }).collect();
    let err = format!("{:#}", ask(&client, request).await.unwrap_err());
    assert!(err.contains("exceeds the available context size"), "{err}");
    assert!(kagent_core::compact::is_capacity_error(&err), "the loop compacts and retries on this text: {err}");
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 8_192, "the 400 taught the window for the next turn");
}

#[tokio::test]
async fn a_server_that_does_not_answer_props_leaves_the_default_rule_and_is_not_asked_every_turn() {
    let (base, f) = fake(16_384, None).await;
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    ask(&client, request_for("custom::m")).await.unwrap();
    ask(&client, request_for("custom::m")).await.unwrap();
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 32_768);
    assert_eq!(f.gets().len(), 1, "a failed read waits a minute before the next");
}

#[tokio::test]
async fn props_is_untrusted_data_numbers_in_range_only_and_never_to_another_address() {
    use crate::server_facts::{read, ServerFacts};
    for (answer, window) in [(props(65_536), Some(65_536)), (props(512), None), (props(99_999_999_999), None), (json!({"default_generation_settings": {"n_ctx": "big"}}), None), (json!({"default_generation_settings": {"n_ctx": 0}, "role": "router"}), None), (json!(["x"]), None)] {
        let (base, _f) = fake(8192, Some(answer.clone())).await;
        assert_eq!(read(&base, "", "m").await.and_then(|f| f.n_ctx), window, "{answer}");
    }
    // Over 1 MiB is not read at all.
    let mut big = props(8192);
    big["chat_template"] = json!("x".repeat(2 << 20));
    let (base, _f) = fake(8192, Some(big)).await;
    assert_eq!(read(&base, "", "m").await, None::<ServerFacts>);
    // `*.localhost` names are refused by this read (they are resolved through DNS): no request is made.
    let (base, f) = fake(8192, Some(props(8192))).await;
    let named = base.replace("127.0.0.1", "foo.localhost");
    assert_eq!(read(&named, "", "m").await, None);
    assert!(f.gets().is_empty(), "no request was made");
    // A host that is not this machine is never asked, whatever the key (this returns before any connection).
    for base in ["http://192.0.2.7:8080/v1", "http://localhost.example.com:8080/v1", "https://api.example.com/v1"] {
        assert_eq!(read(base, "secret-key", "m").await, None, "{base}");
    }
}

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

#[tokio::test]
async fn an_empty_or_thinking_only_200_is_an_empty_answer_and_the_next_request_answers() {
    // What the loop sees: `Ok` with no text and no call (it asks once more, agent/mod.rs), then the real answer. Two requests in all.
    for (first, reason) in [
        (vec![r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#.to_string()], "empty"),
        (vec![r#"{"choices":[{"delta":{"reasoning_content":"hmm"}}]}"#.to_string(), r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#.to_string()], "reasoning_only"),
    ] {
        let (base, f) = fake(16_384, None).await;
        *f.script.lock().unwrap() = vec![first, vec![r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#.into()]];
        let dir = tempfile::tempdir().unwrap();
        let client = ProvidersClient::new(owner_store(dir.path(), &base, "", Default::default()));
        let empty = ask(&client, request_for("custom::m")).await.unwrap();
        assert_eq!((empty.text.as_str(), empty.tool_calls.len(), empty.stop_reason.as_deref()), ("", 0, Some(reason)));
        assert_eq!(ask(&client, request_for("custom::m")).await.unwrap().text, "done");
        assert_eq!(f.bodies.lock().unwrap().len(), 2, "{reason}");
    }
}

#[tokio::test]
async fn an_answer_cut_at_the_output_limit_names_the_limit_and_the_setting() {
    let (base, f) = fake(16_384, None).await;
    *f.script.lock().unwrap() = vec![vec![r#"{"choices":[{"delta":{"reasoning_content":"hmm"},"finish_reason":"length"}]}"#.into()]];
    let dir = tempfile::tempdir().unwrap();
    let own = ModelConfigPatch { max_output_tokens: Some(700), ..Default::default() };
    let client = ProvidersClient::new(owner_store(dir.path(), &base, "", own));
    let err = format!("{:#}", ask(&client, request_for("custom::m")).await.unwrap_err());
    assert!(err.contains("700 tokens") && err.contains("maxOutputTokens"), "{err}");
    assert_eq!(f.bodies.lock().unwrap().len(), 1, "no retry");
}

#[tokio::test]
async fn a_redirect_from_props_is_a_failed_read_and_the_target_is_never_asked() {
    // The target would answer a window; the server on the first port redirects to it.
    let (target, t) = fake(8192, Some(props(65_536))).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let location = target.trim_end_matches("/v1").to_string();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let _ = read_request(&mut sock).await;
            let _ = sock.write_all(format!("HTTP/1.1 302 Found\r\nlocation: {location}/props\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    assert_eq!(crate::server_facts::read(&base, "k", "m").await, None);
    assert!(t.gets().is_empty(), "the redirect was not followed: {:?}", t.gets());
}

#[tokio::test]
async fn a_full_window_makes_the_next_request_read_the_server_again() {
    // The server said 65,536 once; it was restarted with 8,192. The first request (sized by the old word) is a 400; the read after it
    // learns the true window, so the retry after compaction is sized by it.
    let (base, f) = fake(8192, Some(props(65_536))).await;
    f.heal.store(true, std::sync::atomic::Ordering::SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    let client = ProvidersClient::new(store.clone()).with_server_facts();
    let err = format!("{:#}", ask(&client, request_for("custom::m")).await.unwrap_err());
    assert!(kagent_core::compact::is_capacity_error(&err), "{err}");
    assert_eq!(ask(&client, request_for("custom::m")).await.unwrap().text, "done");
    let bodies = f.bodies.lock().unwrap().clone();
    assert_eq!((bodies[0]["max_tokens"].as_u64(), bodies[1]["max_tokens"].as_u64()), (Some(16_384), Some(2_048)), "the retry is sized by 8,192");
    assert_eq!(store.resolve("custom::m").unwrap().config.context_window, 8_192);
}
