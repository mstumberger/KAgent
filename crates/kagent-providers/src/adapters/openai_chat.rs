//! openai-chat-completions adapter (`POST {base}/chat/completions`).

use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelResponse};
use kagent_core::protocol::{ToolCall, Usage};

use super::parse_tool_arguments;
use crate::sse::SseEvent;

pub use super::openai_chat_body::{build_body, BodyParams};

/// What a stream's `error` says, as one short line: the message (a plain string, or the object's `message`), white space folded, a URL
/// left out, at most `ERROR_CHARS` characters. The server's text is data: shown, never more than a cut line, never acted on.
fn error_text(error: &Value) -> String {
    const ERROR_CHARS: usize = 200;
    let raw = match error {
        Value::String(s) => s.clone(),
        other => other.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| other.to_string()),
    };
    let line = raw.split_whitespace().filter(|w| !w.contains("://")).collect::<Vec<_>>().join(" ");
    let mut out: String = line.chars().take(ERROR_CHARS).collect();
    if out.len() < line.len() {
        out.push_str("...");
    }
    if out.is_empty() { "the server sent an error".to_string() } else { out }
}

/// The most reasoning that is kept with one answer to be sent back (about 4,000 tokens). The cut is the same every time it is made, so the
/// part of the request that carries it stays the same from one request to the next (the prompt cache).
pub const MAX_KEPT_REASONING_CHARS: usize = 16_000;

/// What of an answer's reasoning is stored with it: nothing for a model that does not want it back (`replay_reasoning` off), else the text up to
/// `MAX_KEPT_REASONING_CHARS` characters (local-models.md section 13E.3).
pub fn kept_reasoning(reasoning: Option<String>, replay: bool) -> Option<String> {
    reasoning.filter(|_| replay).map(|r| r.chars().take(MAX_KEPT_REASONING_CHARS).collect())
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
    /// The first `error` event of the stream, if one came (gemini.rs): it fails the turn with the server's words.
    error: Option<String>,
    /// What the model thought (`reasoning_content` or `reasoning` deltas), in order.
    reasoning: String,
    /// The `finish_reason` of the last choice that had one: `stop`, `length`, `tool_calls`.
    finish_reason: Option<String>,
    /// The `max_tokens` the request carried, named in the error of an answer cut at it.
    max_tokens: Option<u64>,
}

impl Reducer {
    pub fn new() -> Self {
        Self::default()
    }

    /// A reducer that knows the output limit its request carried (for the words of a cut answer).
    pub fn with_limit(max_tokens: Option<u64>) -> Self {
        Self { max_tokens, ..Self::default() }
    }

    pub fn feed(&mut self, ev: &SseEvent, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else { return };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            self.error = Some(error_text(e));
            return;
        }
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
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str).filter(|r| !r.is_empty() && r.len() <= 32) {
            self.finish_reason = Some(reason.to_string());
        }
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
            self.reasoning.push_str(text);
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

    pub fn finish(self) -> anyhow::Result<ModelResponse> {
        if let Some(e) = self.error {
            anyhow::bail!("{e}");
        }
        let tool_calls: Vec<ToolCall> = self
            .tool_calls
            .into_iter()
            .filter(|c| !c.name.is_empty())
            .map(|mut c| {
                let raw = c.input.as_str().unwrap_or_default().to_string();
                c.input = parse_tool_arguments(&raw);
                c
            })
            .collect();
        let said = !self.text.trim().is_empty();
        let cut = self.finish_reason.as_deref() == Some("length");
        // A cut at the output limit is a failure with its reason (local-models.md section 13E.1). A 200 with nothing, or with only
        // thoughts, is `Ok` with an empty answer and the reason in `stop_reason`: the loop asks once more, as it always did.
        if cut && (!said || !tool_calls.is_empty()) {
            // A call cut inside its arguments is no call either: it is not run.
            let limit = self.max_tokens.map_or("its output limit".to_string(), |n| format!("its output limit of {n} tokens"));
            anyhow::bail!("the model's answer was cut at {limit}: raise it with the model's maxOutputTokens setting, or lower the reasoning level");
        }
        let empty = !said && tool_calls.is_empty();
        let stop_reason = if empty {
            Some(if self.reasoning.trim().is_empty() { "empty" } else { "reasoning_only" }.to_string())
        } else {
            cut.then(|| "max_tokens".to_string())
        };
        Ok(ModelResponse {
            text: self.text,
            tool_calls,
            usage: self.usage,
            stop_reason,
            provider_state: None,
            reasoning: Some(self.reasoning).filter(|r| !r.trim().is_empty()).filter(|_| !empty),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let out = r.finish().unwrap();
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
            // Content first: a stream that ends with nothing is an error now, and these fixtures only carry usage.
            r.feed(&SseEvent { event: None, data: r#"{"choices":[{"delta":{"content":"hi"}}]}"#.into() }, &tx);
            r.feed(&SseEvent { event: None, data: data.into() }, &tx);
            r.finish().unwrap().usage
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
        let out = r.finish().unwrap();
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
        let out = r.finish().unwrap();
        assert_eq!(out.tool_calls[0].input, json!({"_raw": "not-json"}));
    }

    /// A stream of these events, finished. FIXTURES: from the diagnosis of 2026-12-23, not recorded (the shapes llama-server streams).
    fn finished(events: &[&str]) -> anyhow::Result<ModelResponse> {
        let mut r = Reducer::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        for d in events {
            r.feed(&SseEvent { event: None, data: d.to_string() }, &tx);
        }
        r.finish()
    }

    #[test]
    fn a_200_with_nothing_or_only_thoughts_is_an_empty_answer_with_its_reason() {
        let out = finished(&[
            r#"{"choices":[{"delta":{"reasoning_content":"check disk first"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ])
        .unwrap();
        assert_eq!((out.text.as_str(), out.tool_calls.len(), out.stop_reason.as_deref()), ("", 0, Some("reasoning_only")));
        // Nothing at all keeps its own reason.
        let out = finished(&[r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#]).unwrap();
        assert_eq!((out.text.as_str(), out.stop_reason.as_deref()), ("", Some("empty")));
    }

    #[test]
    fn a_cut_answer_names_the_limit_and_the_setting() {
        let mut r = Reducer::with_limit(Some(8192));
        let (tx, _rx) = mpsc::unbounded_channel();
        r.feed(&SseEvent { event: None, data: r#"{"choices":[{"delta":{"reasoning_content":"hmm"},"finish_reason":"length"}]}"#.into() }, &tx);
        let err = r.finish().unwrap_err().to_string();
        assert!(err.contains("8192 tokens") && err.contains("maxOutputTokens"), "{err}");
    }

    #[test]
    fn an_answer_cut_at_the_output_limit_is_an_error_or_marked() {
        let cut = |delta: &str| format!(r#"{{"choices":[{{"delta":{delta},"finish_reason":"length"}}]}}"#);
        // Thinking used the whole limit: no text, so the turn says why.
        let err = finished(&[r#"{"choices":[{"delta":{"reasoning_content":"hmm"}}]}"#, &cut("{}")]).unwrap_err();
        assert!(err.to_string().contains("cut at its output limit"), "{err}");
        // A call cut inside its arguments is not run.
        let err = finished(&[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"t","arguments":"{\"a\":"}}]}}]}"#, &cut("{}")]).unwrap_err();
        assert!(err.to_string().contains("cut at its output limit"), "{err}");
        // Text that was cut is still the model's text: returned, with the stop reason.
        let ok = finished(&[r#"{"choices":[{"delta":{"content":"half an ans"}}]}"#, &cut("{}")]).unwrap();
        assert_eq!((ok.text.as_str(), ok.stop_reason.as_deref()), ("half an ans", Some("max_tokens")));
        // A finished answer has no stop reason.
        let ok = finished(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]).unwrap();
        assert_eq!(ok.stop_reason, None);
    }

    #[test]
    fn the_reasoning_of_an_answer_is_returned_and_kept_only_for_a_server_that_wants_it() {
        let out = finished(&[
            r#"{"choices":[{"delta":{"reasoning_content":"check "}}]}"#,
            r#"{"choices":[{"delta":{"reasoning":"disk first"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"disk_info","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#,
        ])
        .unwrap();
        assert_eq!(out.reasoning.as_deref(), Some("check disk first"));
        assert_eq!(kept_reasoning(out.reasoning.clone(), false), None, "off: nothing is stored");
        assert_eq!(kept_reasoning(out.reasoning.clone(), true).as_deref(), Some("check disk first"));
        assert_eq!(kept_reasoning(None, true), None);
        let long = Some("é".repeat(MAX_KEPT_REASONING_CHARS + 10));
        assert_eq!(kept_reasoning(long.clone(), true).unwrap().chars().count(), MAX_KEPT_REASONING_CHARS, "cut on a character, the same way every time");
        assert_eq!(kept_reasoning(long.clone(), true), kept_reasoning(long, true));
        assert_eq!(finished(&[r#"{"choices":[{"delta":{"content":"hi"}}]}"#]).unwrap().reasoning, None);
    }

    #[test]
    fn the_error_of_a_stream_is_one_short_line_without_a_link() {
        let long = "x".repeat(500);
        let ev = format!(r#"{{"error":{{"message":"boom\nsee https://example.invalid/secret?token=abc {long}"}}}}"#);
        let err = finished(&[&ev]).unwrap_err().to_string();
        assert!(err.starts_with("boom see "), "{err}");
        assert!(!err.contains("example.invalid") && !err.contains("token") && !err.contains('\n'), "{err}");
        assert!(err.chars().count() <= 210, "{} chars", err.chars().count());
        assert_eq!(finished(&[r#"{"error":"plain text"}"#]).unwrap_err().to_string(), "plain text");
    }
}
