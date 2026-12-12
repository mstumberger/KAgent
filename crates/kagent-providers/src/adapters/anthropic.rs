//! anthropic-messages adapter (`POST {base}/v1/messages`). Thinking blocks are kept
//! in `provider_state` and replayed on the next request, as the API requires.

use serde_json::{json, Value};
use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelOptions, ModelResponse};
use kagent_core::protocol::{Message, Role, ToolCall, Usage};
use kagent_core::tool::ToolSpec;

use super::{anthropic_cache, deep_merge, parse_tool_arguments, reasoning_patch};
use crate::config::Caching;
use crate::rules::ModelConfig;
use kagent_core::model::RequestLayout;
use crate::sse::SseEvent;

/// ZCode stores anthropic bases with or without a trailing `/v1`; the endpoint is
/// always `<base>/v1/messages`.
pub fn messages_url(base: &str) -> String {
    format!("{}/v1/messages", base.trim_end_matches('/').trim_end_matches("/v1"))
}

pub struct BodyParams<'a> {
    pub model_id: &'a str,
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub options: &'a ModelOptions,
    pub config: &'a ModelConfig,
    /// The provider's `caching` (context.md section 6.1): markers only with `anthropic`.
    pub caching: Caching,
    /// Where the static system part and the previous request end (context.md section 6.2).
    pub layout: RequestLayout,
}

pub fn build_body(p: &BodyParams) -> Value {
    let mut msgs: Vec<Value> = Vec::new();
    // The last body message after each request message (a tool result merges into the user message before it; a message with
    // no block adds none, and the one before it stands in): where the previous request's end is in this body.
    let mut landed: Vec<Option<usize>> = Vec::with_capacity(p.messages.len());
    for (i, m) in p.messages.iter().enumerate() {
        if i > 0 {
            landed.push(msgs.len().checked_sub(1));
        }
        match m.role {
            Role::User => {
                // Images before the text, as Anthropic advises; no empty text block (it is refused).
                let mut blocks: Vec<Value> = super::image_payloads(m)
                    .into_iter()
                    .map(|(mime, data)| json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}}))
                    .collect();
                if !m.content.is_empty() || blocks.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.content}));
                }
                msgs.push(json!({"role": "user", "content": blocks}));
            }
            Role::Assistant => {
                let mut blocks: Vec<Value> = Vec::new();
                // Replay provider thinking blocks (with signatures), skipping a block the
                // API would refuse: one without thinking content or without a signature
                // (an older daemon stored both empty: the call then failed with
                // "each thinking block must contain thinking"). A redacted block is kept
                // as it is.
                if let Some(Value::Array(thinking)) = &m.provider_state {
                    for block in thinking {
                        let keep = match block.get("type").and_then(Value::as_str) {
                            Some("redacted_thinking") => true,
                            Some("thinking") => {
                                block.get("thinking").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty())
                                    && block.get("signature").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                            }
                            _ => false,
                        };
                        if keep {
                            blocks.push(block.clone());
                        }
                    }
                }
                if !m.content.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.content}));
                }
                for c in &m.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": c.id,
                        "name": c.name,
                        "input": c.input,
                    }));
                }
                if !blocks.is_empty() {
                    msgs.push(json!({"role": "assistant", "content": blocks}));
                }
            }
            Role::Tool => {
                // Anthropic takes tool results as user messages with tool_result blocks.
                let mut block = json!({
                    "type": "tool_result",
                    "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.content,
                });
                if m.is_error {
                    block["is_error"] = json!(true);
                }
                if let Some(last) = msgs.last_mut() {
                    if last["role"] == "user" && last["content"].is_array() {
                        last["content"].as_array_mut().unwrap().push(block);
                        continue;
                    }
                }
                msgs.push(json!({"role": "user", "content": [block]}));
            }
        }
    }
    if !p.messages.is_empty() {
        landed.push(msgs.len().checked_sub(1));
    }
    let tools: Vec<Value> = p
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema}))
        .collect();
    let mut body = json!({
        "model": p.model_id,
        "max_tokens": p.options.max_output_tokens.unwrap_or(p.config.max_output_tokens).max(1024),
        "stream": true,
    });
    let markers = p.caching == Caching::Anthropic;
    if markers {
        let (fixed, session) = p.layout.split_system(p.system);
        if let Some(system) = anthropic_cache::system_blocks(fixed, session) {
            body["system"] = system;
        }
        let previous = p.layout.previous_end.and_then(|i| landed.get(i).copied().flatten());
        anthropic_cache::mark_messages(&mut msgs, previous);
    } else if !p.system.is_empty() {
        body["system"] = json!(p.system);
    }
    if !msgs.is_empty() {
        body["messages"] = json!(msgs);
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    if let Some(t) = p.options.temperature {
        body["temperature"] = json!(t);
    }
    if let Some(patch) = reasoning_patch(p.config, crate::config::ApiType::AnthropicMessages, p.options) {
        deep_merge(&mut body, &patch);
    }
    deep_merge(&mut body, &p.config.request_patch);
    body
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

#[derive(Default)]
struct ThinkingBlock {
    thinking: String,
    signature: String,
}

/// Accumulates one streaming /v1/messages response.
#[derive(Default)]
pub struct Reducer {
    text: String,
    calls: BTreeMapIndex,
    thinking: Vec<ThinkingBlock>,
    current_block_type: Option<String>,
    current_index: u64,
    usage: Usage,
    /// `input_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens`: this API counts the cached part of the prompt
    /// apart (context.md section 4.1), and the last `message_delta` that names one wins over `message_start`.
    prompt: [u64; 3],
    stop_reason: Option<String>,
}

const PROMPT_FIELDS: [&str; 3] = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];

// Index-ordered accumulation (blocks arrive in order with an index).
#[derive(Default)]
struct BTreeMapIndex {
    calls: std::collections::BTreeMap<u64, PartialCall>,
}

impl Reducer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, ev: &SseEvent, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        let Some(v) = serde_json::from_str::<Value>(&ev.data).ok() else { return };
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage") {
                    self.read_prompt(u);
                    super::read_cost(u, &mut self.usage);
                }
            }
            "content_block_start" => {
                self.current_index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
                self.current_block_type = v
                    .pointer("/content_block/type")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if self.current_block_type.as_deref() == Some("tool_use") {
                    let entry = self.calls.calls.entry(self.current_index).or_default();
                    entry.id = v.pointer("/content_block/id").and_then(Value::as_str).unwrap_or_default().into();
                    entry.name = v.pointer("/content_block/name").and_then(Value::as_str).unwrap_or_default().into();
                } else if self.current_block_type.as_deref() == Some("thinking") {
                    self.thinking.push(ThinkingBlock::default());
                }
            }
            "content_block_delta" => {
                let Some(delta) = v.get("delta") else { return };
                match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => {
                        let text = delta.get("text").and_then(Value::as_str).unwrap_or_default();
                        self.text.push_str(text);
                        let _ = deltas.send(ModelDelta::Text(text.to_string()));
                    }
                    "input_json_delta" => {
                        let partial = delta.get("partial_json").and_then(Value::as_str).unwrap_or_default();
                        if let Some(entry) = self.calls.calls.get_mut(&self.current_index) {
                            entry.args.push_str(partial);
                        }
                    }
                    "thinking_delta" => {
                        let text = delta.get("thinking").and_then(Value::as_str).unwrap_or_default();
                        if let Some(last) = self.thinking.last_mut() {
                            last.thinking.push_str(text);
                        }
                        let _ = deltas.send(ModelDelta::Reasoning(text.to_string()));
                    }
                    "signature_delta" => {
                        // The field is `signature`; `thinking_signature` was the name of an
                        // early API version and is accepted as a fallback.
                        let sig = delta
                            .get("signature")
                            .or_else(|| delta.get("thinking_signature"))
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if let Some(last) = self.thinking.last_mut() {
                            last.signature.push_str(sig);
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(reason.to_string());
                }
                if let Some(u) = v.get("usage") {
                    self.usage.output_tokens = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(self.usage.output_tokens);
                    self.read_prompt(u);
                    super::read_cost(u, &mut self.usage);
                }
            }
            _ => {}
        }
    }

    /// The parts of the prompt a usage object names; a part it leaves out keeps what was read before.
    fn read_prompt(&mut self, u: &Value) {
        for (slot, field) in self.prompt.iter_mut().zip(PROMPT_FIELDS) {
            if let Some(n) = u.get(field).and_then(Value::as_u64) {
                *slot = n;
            }
        }
    }

    pub fn finish(mut self) -> ModelResponse {
        self.usage.input_tokens = self.prompt.iter().sum();
        self.usage.cache_read_tokens = self.prompt[1];
        self.usage.cache_write_tokens = self.prompt[2];
        let tool_calls: Vec<ToolCall> = self
            .calls
            .calls
            .into_values()
            .map(|c| ToolCall { id: c.id, name: c.name, input: parse_tool_arguments(&c.args) })
            .collect();
        // A block without thinking content or without a signature cannot be replayed (the
        // API refuses it), so it is never kept: an empty one arrives when the API
        // redacts a thinking block (tool use) and sends only its signature.
        let provider_state = {
            let kept: Vec<Value> = self
                .thinking
                .iter()
                .filter(|t| !t.thinking.trim().is_empty() && !t.signature.trim().is_empty())
                .map(|t| json!({"type": "thinking", "thinking": t.thinking, "signature": t.signature}))
                .collect();
            (!kept.is_empty()).then(|| json!(kept))
        };
        ModelResponse {
            text: self.text,
            tool_calls,
            usage: self.usage,
            stop_reason: self.stop_reason,
            provider_state,
        }
    }
}

#[cfg(test)]
mod tests {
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
}
