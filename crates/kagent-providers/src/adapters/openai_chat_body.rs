//! The request body of the openai-chat-completions adapter (split from `openai_chat.rs`).

use serde_json::{json, Value};

use kagent_core::model::ModelOptions;
use kagent_core::protocol::{Message, Role};
use kagent_core::tool::ToolSpec;

use super::{deep_merge, reasoning_patch};
use crate::rules::ModelConfig;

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
                // The model's earlier reasoning goes back where a server that keeps it wants it, and nowhere else (local-models.md section 13D.3).
                if let Some(reasoning) = m.reasoning.as_deref().filter(|r| p.config.replay_reasoning && !r.trim().is_empty()) {
                    msg["reasoning_content"] = json!(reasoning);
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

#[cfg(test)]
#[path = "openai_chat_body_tests.rs"]
mod tests;
