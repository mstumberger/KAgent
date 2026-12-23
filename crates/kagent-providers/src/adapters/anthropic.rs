//! anthropic-messages adapter (`POST {base}/v1/messages`). Thinking blocks are kept
//! in `provider_state` and replayed on the next request, as the API requires (context.md section 6.6, `anthropic_thinking.rs`).

use serde_json::{json, Value};
use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelOptions, ModelResponse};
use kagent_core::protocol::{Message, Role, ToolCall, Usage};
use kagent_core::tool::ToolSpec;

use super::{anthropic_cache, anthropic_thinking, deep_merge, parse_tool_arguments, reasoning_patch};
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
    /// Anthropic's own API (`ProviderEntry::is_anthropic_api`): its rules for replayed reasoning apply (context.md section 6.6).
    pub anthropic_api: bool,
}

pub fn build_body(p: &BodyParams) -> Value {
    build_body_bound(p).0
}

/// The body, and on Anthropic's own API for a model that runs the history-editing check the digest of its prefix: stored with the
/// thinking of the answer (`Reducer::bound`), so the next request can tell whether that prefix is still the same.
pub fn build_body_bound(p: &BodyParams) -> (Value, Option<String>) {
    let mut msgs: Vec<Value> = Vec::new();
    // The body messages that carry thinking blocks, with the digest stored with them.
    let mut thought: Vec<(usize, Option<String>)> = Vec::new();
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
                // Replay provider thinking blocks as they came (`anthropic_thinking::replayable`): never one without a signature
                // (an older daemon stored both empty: the call then failed with "each thinking block must contain thinking"); one
                // with an empty text only to Anthropic's own API. A redacted block is kept as it is.
                if let Some(Value::Array(thinking)) = &m.provider_state {
                    blocks.extend(thinking.iter().filter(|b| anthropic_thinking::replayable(b, p.anthropic_api)).cloned());
                }
                let has_thinking = !blocks.is_empty();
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
                    if has_thinking {
                        thought.push((msgs.len() - 1, anthropic_thinking::stored_digest(m.provider_state.as_ref()).map(str::to_string)));
                    }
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
    // The history-editing check (context.md section 6.6): before any marker, so the digest is of the content alone.
    let digest = (p.anthropic_api && anthropic_thinking::checks_history(p.model_id)).then(|| anthropic_thinking::bind(p.system, &tools, &mut msgs, &thought));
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
    (body, digest)
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

/// A block of reasoning as it streamed: a thinking block, or a redacted one (`data`).
enum ThinkingBlock {
    Thinking { thinking: String, signature: String },
    Redacted(String),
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
    /// The digest of the request's prefix, stored with the thinking of the answer (context.md section 6.6).
    prefix: Option<String>,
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

    /// A reducer whose answer stores `prefix` with its thinking blocks (`build_body_bound`).
    pub fn bound(prefix: Option<String>) -> Self {
        Self { prefix, ..Self::default() }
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
                    let start = |k: &str| v.pointer(&format!("/content_block/{k}")).and_then(Value::as_str).unwrap_or_default().to_string();
                    self.thinking.push(ThinkingBlock::Thinking { thinking: start("thinking"), signature: start("signature") });
                } else if self.current_block_type.as_deref() == Some("redacted_thinking") {
                    // Kept in its place among the reasoning blocks: the API asks for redacted blocks back unchanged.
                    let data = v.pointer("/content_block/data").and_then(Value::as_str).unwrap_or_default();
                    self.thinking.push(ThinkingBlock::Redacted(data.to_string()));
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
                        if let Some(ThinkingBlock::Thinking { thinking, .. }) = self.thinking.last_mut() {
                            thinking.push_str(text);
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
                        if let Some(ThinkingBlock::Thinking { signature, .. }) = self.thinking.last_mut() {
                            signature.push_str(sig);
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
        // A block without a signature cannot be replayed (the API refuses it), so it is never kept. One with a signature and an
        // empty text is kept: it is what `display: "omitted"` returns, and Anthropic's API asks for it back unchanged ("including
        // blocks whose thinking text is empty"); the body sends it only there (`anthropic_thinking::replayable`).
        let provider_state = {
            let mut kept: Vec<Value> = self
                .thinking
                .iter()
                .filter_map(|t| match t {
                    ThinkingBlock::Thinking { thinking, signature } if !signature.trim().is_empty() => Some(json!({"type": "thinking", "thinking": thinking, "signature": signature})),
                    ThinkingBlock::Redacted(data) if !data.is_empty() => Some(json!({"type": "redacted_thinking", "data": data})),
                    _ => None,
                })
                .collect();
            if let (false, Some(prefix)) = (kept.is_empty(), self.prefix.as_deref()) {
                kept.push(anthropic_thinking::prefix_mark(prefix));
            }
            (!kept.is_empty()).then(|| json!(kept))
        };
        ModelResponse {
            text: self.text,
            tool_calls,
            usage: self.usage,
            stop_reason: self.stop_reason,
            provider_state,
            reasoning: None,
        }
    }
}

#[cfg(test)]
#[path = "anthropic_tests.rs"]
mod tests;
