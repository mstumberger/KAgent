//! openai-chat-completions adapter (`POST {base}/chat/completions`).

use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelOptions, ModelResponse};
use kagent_core::protocol::{Message, Role, ToolCall, Usage};
use kagent_core::tool::ToolSpec;

use super::{deep_merge, parse_tool_arguments, reasoning_patch};
use crate::rules::ModelConfig;
use crate::sse::SseEvent;

pub struct BodyParams<'a> {
    pub model_id: &'a str,
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub options: &'a ModelOptions,
    pub config: &'a ModelConfig,
}

/// Appends a user message, merged into the previous message when that one is a user message too.
/// Daemon notes are user messages, so a prompt followed by notes would otherwise send several user
/// messages in a row, and strict chat templates (Mistral, Devstral) refuse a request whose user and
/// assistant roles do not alternate. Text joins with a blank line; when either side has parts
/// (images), both become one list of parts. Appending keeps the earlier text as a stable prefix.
fn push_user(msgs: &mut Vec<Value>, content: Value) {
    let Some(last) = msgs.last_mut().filter(|m| m["role"] == "user") else {
        msgs.push(json!({"role": "user", "content": content}));
        return;
    };
    let as_parts = |c: &Value| -> Vec<Value> {
        match c {
            Value::Array(parts) => parts.clone(),
            Value::String(t) if t.is_empty() => Vec::new(),
            other => vec![json!({"type": "text", "text": other.as_str().unwrap_or_default()})],
        }
    };
    let merged = match (&last["content"], &content) {
        (Value::String(a), Value::String(b)) if a.is_empty() => json!(b),
        (Value::String(a), Value::String(b)) if b.is_empty() => json!(a),
        (Value::String(a), Value::String(b)) => json!(format!("{a}\n\n{b}")),
        (a, b) => json!([as_parts(a), as_parts(b)].concat()),
    };
    last["content"] = merged;
}

pub fn build_body(p: &BodyParams) -> Value {
    let mut msgs = Vec::new();
    if !p.system.is_empty() {
        msgs.push(json!({"role": "system", "content": p.system}));
    }
    for m in p.messages {
        match m.role {
            Role::User => {
                let images = super::image_payloads(m);
                if images.is_empty() {
                    push_user(&mut msgs, json!(m.content));
                } else {
                    // Parts: the text (when there is some), then each image as a data URL.
                    let mut parts: Vec<Value> = Vec::new();
                    if !m.content.is_empty() {
                        parts.push(json!({"type": "text", "text": m.content}));
                    }
                    parts.extend(images.into_iter().map(|(mime, data)| json!({"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{data}")}})));
                    push_user(&mut msgs, json!(parts));
                }
            }
            Role::Assistant => {
                let content = if m.content.is_empty() { Value::Null } else { json!(m.content) };
                let calls: Vec<Value> = m
                    .tool_calls
                    .iter()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "type": "function",
                            "function": {"name": c.name, "arguments": c.input.to_string()}
                        })
                    })
                    .collect();
                let mut msg = json!({"role": "assistant", "content": content});
                if !calls.is_empty() {
                    msg["tool_calls"] = json!(calls);
                }
                msgs.push(msg);
            }
            Role::Tool => {
                let name = m.tool_name.clone().unwrap_or_default();
                let mut msg = json!({
                    "role": "tool",
                    "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.content,
                });
                if !name.is_empty() {
                    msg["name"] = json!(name);
                }
                msgs.push(msg);
            }
        }
    }
    let tools: Vec<Value> = p
        .tools
        .iter()
        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.input_schema}}))
        .collect();
    let mut body = json!({
        "model": p.model_id,
        "messages": msgs,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    if let Some(max) = p.options.max_output_tokens.or(Some(p.config.max_output_tokens)) {
        body["max_tokens"] = json!(max);
    }
    if let Some(t) = p.options.temperature {
        body["temperature"] = json!(t);
    }
    if let Some(schema) = p.options.response_schema.as_ref().filter(|_| p.config.supports_json_schema) {
        body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "answer", "schema": schema}});
    }
    if let Some(patch) = reasoning_patch(p.config, crate::config::ApiType::OpenaiChatCompletions, p.options) {
        deep_merge(&mut body, &patch);
    }
    deep_merge(&mut body, &p.config.request_patch);
    body
}

/// Accumulates one streaming response from chat/completions SSE events.
#[derive(Default)]
pub struct Reducer {
    text: String,
    /// The calls in the order they started.
    tool_calls: Vec<ToolCall>,
    /// The position in `tool_calls` of the call each stream `index` is filling now.
    /// Gemini's OpenAI-compatible API sends parallel calls all under `index` 0, each
    /// with an `id` of its own: a new `id` on an index starts a new call.
    slots: BTreeMap<u64, usize>,
    usage: Usage,
}

impl Reducer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, ev: &SseEvent, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else { return };
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            let n = |path: &str| u.pointer(path).and_then(Value::as_u64);
            self.usage.input_tokens = n("/prompt_tokens").unwrap_or(0);
            self.usage.output_tokens = n("/completion_tokens").unwrap_or(0);
            // The cached part of the prompt (DeepSeek names it apart) and the reasoning part of the output (context.md section 4.1).
            self.usage.cache_read_tokens = n("/prompt_tokens_details/cached_tokens").or_else(|| n("/prompt_cache_hit_tokens")).unwrap_or(0);
            self.usage.reasoning_tokens = n("/completion_tokens_details/reasoning_tokens").unwrap_or(0);
            super::read_cost(u, &mut self.usage);
        }
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else { return };
        let Some(delta) = choice.get("delta") else { return };
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            self.text.push_str(text);
            let _ = deltas.send(ModelDelta::Text(text.to_string()));
        }
        let reasoning = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str);
        if let Some(text) = reasoning {
            let _ = deltas.send(ModelDelta::Reasoning(text.to_string()));
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for c in calls {
                let index = c.get("index").and_then(Value::as_u64).unwrap_or(0);
                let id = c.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());
                let other_call = |slot: usize, calls: &[ToolCall]| id.is_some_and(|id| !calls[slot].id.is_empty() && calls[slot].id != id);
                let slot = match self.slots.get(&index) {
                    Some(&slot) if !other_call(slot, &self.tool_calls) => slot,
                    _ => {
                        self.tool_calls.push(ToolCall { id: String::new(), name: String::new(), input: Value::Null });
                        self.slots.insert(index, self.tool_calls.len() - 1);
                        self.tool_calls.len() - 1
                    }
                };
                let entry = &mut self.tool_calls[slot];
                if let Some(id) = id {
                    entry.id = id.to_string();
                }
                if let Some(f) = c.get("function") {
                    if let Some(name) = f.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            entry.name = name.to_string();
                        }
                    }
                    // Arguments stream as string fragments; accumulate raw.
                    if let Some(args) = f.get("arguments").and_then(Value::as_str) {
                        if entry.input.is_null() {
                            entry.input = json!(args);
                        } else {
                            entry.input = json!(entry.input.as_str().unwrap_or_default().to_string() + args);
                        }
                    }
                }
            }
        }
    }

    pub fn finish(self) -> ModelResponse {
        let tool_calls = self
            .tool_calls
            .into_iter()
            .filter(|c| !c.name.is_empty())
            .map(|mut c| {
                let raw = c.input.as_str().unwrap_or_default().to_string();
                c.input = parse_tool_arguments(&raw);
                c
            })
            .collect();
        ModelResponse {
            text: self.text,
            tool_calls,
            usage: self.usage,
            stop_reason: None,
            provider_state: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one_tool() -> ToolSpec {
        ToolSpec { name: "sys".into(), description: "d".into(), input_schema: json!({"type": "object"}) }
    }
    use kagent_core::protocol::ToolCall;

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
    fn reducer_accumulates_split_arguments() {
        let mut r = Reducer::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        let events: Vec<SseEvent> = [
            r#"{"choices":[{"delta":{"content":"Hel"}}]}"#,
            r#"{"choices":[{"delta":{"content":"lo"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"system_info","arguments":"{\"a\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"1,\"b\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"2}"}}]}}]}"#,
            r#"{"choices":[{"delta":{}}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#,
        ]
        .iter()
        .map(|d| SseEvent { event: None, data: d.to_string() })
        .collect();
        for ev in &events {
            r.feed(ev, &tx);
        }
        let out = r.finish();
        assert_eq!(out.text, "Hello");
        assert_eq!(out.usage.input_tokens, 10);
        assert_eq!(out.usage.output_tokens, 5);
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0].id, "call_1");
        assert_eq!(out.tool_calls[0].input, json!({"a": 1, "b": 2}));
    }

    #[test]
    fn the_cached_prompt_and_the_reasoning_are_read() {
        let usage = |data: &str| {
            let mut r = Reducer::new();
            let (tx, _rx) = mpsc::unbounded_channel();
            r.feed(&SseEvent { event: None, data: data.into() }, &tx);
            r.finish().usage
        };
        // FIXTURE: from documentation, not recorded (OpenAI's usage details).
        let u = usage(r#"{"choices":[],"usage":{"prompt_tokens":2006,"completion_tokens":300,"prompt_tokens_details":{"cached_tokens":1920},"completion_tokens_details":{"reasoning_tokens":256}}}"#);
        assert_eq!((u.input_tokens, u.cache_read_tokens, u.output_tokens, u.reasoning_tokens), (2006, 1920, 300, 256));
        // FIXTURE: from documentation, not recorded (DeepSeek names the cache hits apart; `prompt_tokens` holds both).
        let u = usage(r#"{"choices":[],"usage":{"prompt_tokens":150228,"completion_tokens":21,"prompt_cache_hit_tokens":150016,"prompt_cache_miss_tokens":212}}"#);
        assert_eq!((u.input_tokens, u.cache_read_tokens), (150_228, 150_016));
        let u = usage(r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#);
        assert_eq!((u.cache_read_tokens, u.reasoning_tokens), (0, 0), "nothing said, nothing counted");
    }

    #[test]
    fn parallel_calls_under_one_index_stay_apart() {
        // Gemini's OpenAI-compatible stream: two calls, both `index` 0, each complete in
        // one chunk with its own id. They were glued into one `{..}{..}` call.
        let mut r = Reducer::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        for data in [
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"search_files","arguments":"{\"pattern\":\"x\",\"path\":\"~/a\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b","function":{"name":"search_files","arguments":"{\"pattern\":\"x\",\"path\":\"~/b\"}"}}]}}]}"#,
        ] {
            r.feed(&SseEvent { event: None, data: data.to_string() }, &tx);
        }
        let out = r.finish();
        assert_eq!(out.tool_calls.len(), 2);
        assert_eq!((out.tool_calls[0].id.as_str(), out.tool_calls[0].input["path"].as_str()), ("a", Some("~/a")));
        assert_eq!((out.tool_calls[1].id.as_str(), out.tool_calls[1].input["path"].as_str()), ("b", Some("~/b")));
    }

    #[test]
    fn reducer_invalid_json_becomes_raw() {
        let mut r = Reducer::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        {
            let d = r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"t","arguments":"not-json"}}]}}]}"#;
            r.feed(&SseEvent { event: None, data: d.into() }, &tx);
        }
        let out = r.finish();
        assert_eq!(out.tool_calls[0].input, json!({"_raw": "not-json"}));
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
}
