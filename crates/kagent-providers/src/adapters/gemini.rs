//! Gemini `generateContent` adapter (models.md section 12): `POST <base>/models/<model>:streamGenerateContent?alt=sse`.
//! Each SSE event is a whole `GenerateContentResponse`; a function call arrives complete in one part. A call's
//! `thoughtSignature` (Gemini 3) is kept in `provider_state` and sent back with the call, as the API requires.

use serde_json::{json, Map, Value};
use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelOptions, ModelResponse};
use kagent_core::protocol::{Message, Role, ToolCall, Usage};
use kagent_core::tool::ToolSpec;

use super::{deep_merge, reasoning_patch};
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

/// `<base>/models/<model>:streamGenerateContent?alt=sse`. A base that is the OpenAI-compatible one
/// (`.../v1beta/openai`) is the same service: its `/openai` is dropped. The model id keeps no `models/` prefix.
pub fn stream_url(base: &str, model_id: &str) -> String {
    let base = base.trim_end_matches('/');
    let base = base.strip_suffix("/openai").unwrap_or(base);
    let model = model_id.strip_prefix("models/").unwrap_or(model_id);
    format!("{base}/models/{model}:streamGenerateContent?alt=sse")
}

/// A tool's JSON schema as Gemini takes it: `$schema` and `additionalProperties` are rejected, and an object with no
/// properties is sent as no parameters at all.
fn declaration_schema(schema: &Value) -> Option<Value> {
    fn clean(v: &Value) -> Value {
        match v {
            Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| !matches!(k.as_str(), "$schema" | "additionalProperties")).map(|(k, v)| (k.clone(), clean(v))).collect()),
            Value::Array(a) => Value::Array(a.iter().map(clean).collect()),
            other => other.clone(),
        }
    }
    let empty = schema.get("properties").and_then(Value::as_object).is_none_or(Map::is_empty);
    (!empty).then(|| clean(schema))
}

fn push(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    // Neighbours of one role are one content: the results of several calls are the parts of one `user` content.
    if let Some(last) = contents.last_mut().filter(|c| c["role"] == role) {
        last["parts"].as_array_mut().expect("parts").extend(parts);
    } else {
        contents.push(json!({"role": role, "parts": parts}));
    }
}

pub fn build_body(p: &BodyParams) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    for m in p.messages {
        match m.role {
            Role::User => {
                let mut parts: Vec<Value> = Vec::new();
                if !m.content.is_empty() {
                    parts.push(json!({"text": m.content}));
                }
                parts.extend(super::image_payloads(m).into_iter().map(|(mime, data)| json!({"inlineData": {"mimeType": mime, "data": data}})));
                push(&mut contents, "user", parts);
            }
            Role::Assistant => {
                let signatures = m.provider_state.as_ref().and_then(|s| s.get("thoughtSignatures")).and_then(Value::as_object);
                let mut parts: Vec<Value> = Vec::new();
                if !m.content.is_empty() {
                    parts.push(json!({"text": m.content}));
                }
                for c in &m.tool_calls {
                    let mut part = json!({"functionCall": {"name": c.name, "args": c.input}});
                    if let Some(sig) = signatures.and_then(|s| s.get(&c.id)) {
                        part["thoughtSignature"] = sig.clone();
                    }
                    parts.push(part);
                }
                push(&mut contents, "model", parts);
            }
            Role::Tool => {
                let key = if m.is_error { "error" } else { "output" };
                let part = json!({"functionResponse": {"name": m.tool_name.clone().unwrap_or_default(), "response": {key: m.content}}});
                push(&mut contents, "user", vec![part]);
            }
        }
    }
    let mut generation = json!({"maxOutputTokens": p.options.max_output_tokens.unwrap_or(p.config.max_output_tokens)});
    if let Some(t) = p.options.temperature {
        generation["temperature"] = json!(t);
    }
    let mut body = json!({"contents": contents, "generationConfig": generation});
    if !p.system.is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": p.system}]});
    }
    let declarations: Vec<Value> = p
        .tools
        .iter()
        .map(|t| {
            let mut d = json!({"name": t.name, "description": t.description});
            if let Some(schema) = declaration_schema(&t.input_schema) {
                d["parameters"] = schema;
            }
            d
        })
        .collect();
    if !declarations.is_empty() {
        body["tools"] = json!([{"functionDeclarations": declarations}]);
    }
    if let Some(patch) = reasoning_patch(p.config, crate::config::ApiType::GeminiGenerateContent, p.options) {
        deep_merge(&mut body, &patch);
    }
    deep_merge(&mut body, &p.config.request_patch);
    body
}

/// What a stream's `error` object says, worded so the loop's classes find their markers (`429`, `RESOURCE_EXHAUSTED`,
/// `UNAUTHENTICATED`, `PERMISSION_DENIED`, `UNAVAILABLE`): "provider error 429 RESOURCE_EXHAUSTED: <message>".
pub fn error_text(error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_u64).map(|c| c.to_string()).unwrap_or_default();
    let status = error.get("status").and_then(Value::as_str).unwrap_or_default();
    let message = error.get("message").and_then(Value::as_str).unwrap_or("the stream ended with an error");
    let too_long = message.contains("token count") || message.contains("exceeds the maximum number of tokens");
    let label = [code.as_str(), status, if too_long { "(context too long)" } else { "" }].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    format!("provider error {label}: {message}")
}

/// Accumulates one streaming response.
#[derive(Default)]
pub struct Reducer {
    text: String,
    tool_calls: Vec<ToolCall>,
    signatures: Map<String, Value>,
    usage: Usage,
    stop_reason: Option<String>,
    error: Option<String>,
}

impl Reducer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, ev: &SseEvent, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else { return };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            self.error = Some(error_text(e));
            return;
        }
        if let Some(u) = v.get("usageMetadata") {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            self.usage.input_tokens = n("promptTokenCount");
            self.usage.output_tokens = n("candidatesTokenCount") + n("thoughtsTokenCount");
            self.usage.cache_read_tokens = n("cachedContentTokenCount");
            self.usage.reasoning_tokens = n("thoughtsTokenCount");
        }
        if let Some(reason) = v.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
            self.stop_reason = Some(format!("blocked: {reason}"));
        }
        let Some(candidate) = v.pointer("/candidates/0") else { return };
        if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
            self.stop_reason = Some(reason.to_string());
        }
        for part in candidate.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten() {
            if let Some(call) = part.get("functionCall") {
                let id = format!("call_{}", self.tool_calls.len());
                if let Some(sig) = part.get("thoughtSignature") {
                    self.signatures.insert(id.clone(), sig.clone());
                }
                self.tool_calls.push(ToolCall { id, name: call["name"].as_str().unwrap_or_default().to_string(), input: call.get("args").cloned().unwrap_or_else(|| json!({})) });
            } else if let Some(text) = part.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                    let _ = deltas.send(ModelDelta::Reasoning(text.to_string()));
                } else {
                    self.text.push_str(text);
                    let _ = deltas.send(ModelDelta::Text(text.to_string()));
                }
            }
        }
    }

    pub fn finish(self) -> anyhow::Result<ModelResponse> {
        if let Some(e) = self.error {
            anyhow::bail!("{e}");
        }
        let provider_state = (!self.signatures.is_empty()).then(|| json!({"thoughtSignatures": self.signatures}));
        Ok(ModelResponse { text: self.text, tool_calls: self.tool_calls.into_iter().filter(|c| !c.name.is_empty()).collect(), usage: self.usage, stop_reason: self.stop_reason, provider_state, reasoning: None })
    }
}

#[cfg(test)]
mod tests;
