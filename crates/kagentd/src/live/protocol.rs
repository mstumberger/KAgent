//! Gemini Live (BidiGenerateContent) wire format: pure functions, no I/O.
//! Ported from ReelGen (`reelgen/kitt/service.py` `_gemini_schema`,
//! `frontend/src/lib/live.ts`) plus session resumption and context compression.

use serde_json::{json, Map, Value};

use kagent_core::protocol::{Message, Role};
use kagent_core::tool::ToolSpec;

pub const GEMINI_WS: &str =
    "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

/// The history of a session (voice.md section 4): this many messages, each cut to so
/// many characters, so many together.
pub const HISTORY_MESSAGES: usize = 12;
pub const HISTORY_MESSAGE_CHARS: usize = 600;
pub const HISTORY_TOTAL_CHARS: usize = 6000;
/// The custom vocabulary (voice.md section 5): at most this many terms, each 2 to 40 characters.
pub const VOCABULARY_MAX: usize = 100;
pub const VOCABULARY_MIN_CHARS: usize = 2;
pub const VOCABULARY_MAX_CHARS: usize = 40;

/// JSON Schema (our tool contracts) -> Gemini function-declaration schema: uppercase
/// types, only the keys Gemini accepts.
pub fn gemini_schema(schema: &Value) -> Value {
    let mut out = Map::new();
    if let Some(t) = schema.get("type").and_then(Value::as_str) {
        out.insert("type".into(), json!(t.to_uppercase()));
    }
    if let Some(d) = schema.get("description").and_then(Value::as_str) {
        out.insert("description".into(), json!(d));
    }
    if let Some(props) = schema.get("properties").and_then(Value::as_object) {
        let p: Map<String, Value> = props.iter().map(|(k, v)| (k.clone(), gemini_schema(v))).collect();
        out.insert("properties".into(), Value::Object(p));
    }
    if let Some(r) = schema.get("required").and_then(Value::as_array).filter(|r| !r.is_empty()) {
        out.insert("required".into(), Value::Array(r.clone()));
    }
    if let Some(items) = schema.get("items") {
        out.insert("items".into(), gemini_schema(items));
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        // Gemini enums must be strings.
        out.insert("enum".into(), Value::Array(e.iter().map(|v| json!(v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect()));
    }
    // An OBJECT with no properties is rejected by the API; give it an empty map.
    if out.get("type") == Some(&json!("OBJECT")) && !out.contains_key("properties") {
        out.insert("properties".into(), json!({}));
    }
    Value::Object(out)
}

pub struct SetupParams<'a> {
    pub model: &'a str,
    pub voice: &'a str,
    pub instruction: &'a str,
    /// What the live model may call: `think` alone, or the tools of `voice.toolGroups`.
    pub tools: &'a [ToolSpec],
    pub resume_handle: Option<&'a str>,
    /// The first connection of a session: its history follows as `clientContent` once
    /// the setup is complete (voice.md section 4).
    pub history: bool,
    /// Terms the transcription should know (voice.md section 5).
    pub vocabulary: &'a [String],
}

pub fn setup_message(p: &SetupParams) -> Value {
    let decls: Vec<Value> = p
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "parameters": gemini_schema(&t.input_schema)}))
        .collect();
    let mut setup = json!({
        "model": format!("models/{}", p.model.trim_start_matches("models/")),
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": p.voice}}}
        },
        "systemInstruction": {"parts": [{"text": p.instruction}]},
        "inputAudioTranscription": {},
        "outputAudioTranscription": {},
        "realtimeInputConfig": {"automaticActivityDetection": {}},
        // Resumption keeps context across the ~10 min connection limit (goAway);
        // the sliding window keeps sessions alive past 15 min of audio.
        "sessionResumption": match p.resume_handle { Some(h) => json!({"handle": h}), None => json!({}) },
        "contextWindowCompression": {"slidingWindow": {}}
    });
    if !decls.is_empty() {
        setup["tools"] = json!([{"functionDeclarations": decls}]);
    }
    if p.history {
        setup["historyConfig"] = json!({"initialHistoryInClientContent": true});
    }
    let vocabulary = vocabulary(p.vocabulary);
    if !vocabulary.is_empty() {
        setup["inputAudioTranscription"] = json!({"customVocabulary": vocabulary});
    }
    json!({"setup": setup})
}

/// The vocabulary as the setup carries it: trimmed, each once (case ignored), 2 to 40
/// characters, the first `VOCABULARY_MAX` in the order given.
pub fn vocabulary(terms: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in terms {
        let term = term.trim();
        let chars = term.chars().count();
        if (VOCABULARY_MIN_CHARS..=VOCABULARY_MAX_CHARS).contains(&chars) && !out.iter().any(|t| t.eq_ignore_ascii_case(term)) {
            out.push(term.to_string());
            if out.len() == VOCABULARY_MAX {
                break;
            }
        }
    }
    out
}

/// The one function of the live model when the chat model thinks (tools.md section 24).
/// Not in the tool registry: text turns and MCP never see it.
pub fn think_spec() -> ToolSpec {
    ToolSpec {
        name: "think".into(),
        description: "Hand the user's words to the brain (the main agent with memory, skills and tools) and get back the text to say aloud.".into(),
        input_schema: json!({
            "type": "object",
            "required": ["text"],
            "properties": {"text": {"type": "string", "description": "the user's exact words, in their language"}}
        }),
    }
}

/// A text turn to the live model. `complete`: the model answers after it.
pub fn client_content(role: &str, text: &str, complete: bool) -> Value {
    json!({"clientContent": {"turns": [{"role": role, "parts": [{"text": text}]}], "turnComplete": complete}})
}

pub fn text_input(text: &str) -> Value {
    client_content("user", text, true)
}

/// The reply of a brain turn whose `think` call the server had cancelled, so nobody
/// waits for its result: a text turn the model reads aloud (voice.md section 2).
pub fn say_frame(reply: &str) -> Value {
    client_content("user", &format!("[SAY] {reply}"), true)
}

/// The last user and assistant messages as `clientContent` frames (voice.md section 4):
/// roles `user` and `model`, oldest first, each cut to `HISTORY_MESSAGE_CHARS`
/// characters and `HISTORY_TOTAL_CHARS` together (the newest keep their room), the
/// last frame with `turnComplete: true`. The server does not answer these.
/// A note of the daemon (the time, recalled memories) is left out: it is not the owner's words, and what it holds was chosen for the
/// chat model, under that model's project rules; the context message brings the live model its own.
pub fn history_frames(messages: &[Message]) -> Vec<Value> {
    // Newest first: the newest messages keep their room.
    let picked: Vec<(bool, &str)> = messages
        .iter()
        .rev()
        .filter(|m| (m.is_user_turn() || m.role == Role::Assistant) && !m.content.trim().is_empty())
        .take(HISTORY_MESSAGES)
        .map(|m| (m.role == Role::Assistant, m.content.trim()))
        .collect();
    let mut left = HISTORY_TOTAL_CHARS;
    let mut frames = Vec::new();
    for (assistant, content) in picked {
        if left == 0 {
            break;
        }
        let text: String = content.chars().take(HISTORY_MESSAGE_CHARS.min(left)).collect();
        left -= text.chars().count();
        frames.push(client_content(if assistant { "model" } else { "user" }, &text, false));
    }
    frames.reverse();
    if let Some(last) = frames.last_mut() {
        last["clientContent"]["turnComplete"] = json!(true);
    }
    frames
}

pub fn audio_input(b64: &str) -> Value {
    json!({"realtimeInput": {"audio": {"mimeType": "audio/pcm;rate=16000", "data": b64}}})
}

/// One video frame (a screenshot, vision.md section 3): a JPEG, base64.
pub fn video_input(b64: &str) -> Value {
    json!({"realtimeInput": {"video": {"mimeType": "image/jpeg", "data": b64}}})
}

/// The results of the function calls of one `toolCall` message.
pub fn tool_response(responses: &[(&str, &str, Value)]) -> Value {
    let r: Vec<Value> = responses.iter().map(|(id, name, result)| json!({"id": id, "name": name, "response": {"result": result}})).collect();
    json!({"toolResponse": {"functionResponses": r}})
}

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    SetupComplete,
    Audio { data: String, rate: u32 },
    UserTranscript(String),
    AssistantTranscript(String),
    Interrupted,
    TurnComplete,
    ToolCalls(Vec<FunctionCall>),
    ToolCallCancellation(Vec<String>),
    ResumeHandle(String),
    GoAway,
    /// What the live API reported as used: `(input, output)` tokens (usage.md section 14).
    Usage(u64, u64),
    Error(String),
}

/// One server message can carry several things (audio + transcript + turnComplete).
pub fn translate(msg: &Value) -> Vec<ServerEvent> {
    let mut out = Vec::new();
    if msg.get("setupComplete").is_some() {
        out.push(ServerEvent::SetupComplete);
    }
    if let Some(sc) = msg.get("serverContent") {
        if sc.get("interrupted").and_then(Value::as_bool) == Some(true) {
            out.push(ServerEvent::Interrupted);
        }
        if let Some(t) = sc.pointer("/inputTranscription/text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            out.push(ServerEvent::UserTranscript(t.to_string()));
        }
        if let Some(t) = sc.pointer("/outputTranscription/text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            out.push(ServerEvent::AssistantTranscript(t.to_string()));
        }
        for part in sc.pointer("/modelTurn/parts").and_then(Value::as_array).into_iter().flatten() {
            if let Some(d) = part.pointer("/inlineData/data").and_then(Value::as_str) {
                let mime = part.pointer("/inlineData/mimeType").and_then(Value::as_str).unwrap_or("");
                let rate = mime.split("rate=").nth(1).and_then(|r| r.parse().ok()).unwrap_or(24_000);
                out.push(ServerEvent::Audio { data: d.to_string(), rate });
            }
        }
        if sc.get("turnComplete").and_then(Value::as_bool) == Some(true) {
            out.push(ServerEvent::TurnComplete);
        }
    }
    if let Some(calls) = msg.pointer("/toolCall/functionCalls").and_then(Value::as_array) {
        let fc = calls
            .iter()
            .map(|c| FunctionCall {
                id: c.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                name: c.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                args: c.get("args").cloned().unwrap_or(json!({})),
            })
            .collect();
        out.push(ServerEvent::ToolCalls(fc));
    }
    if let Some(ids) = msg.pointer("/toolCallCancellation/ids").and_then(Value::as_array) {
        out.push(ServerEvent::ToolCallCancellation(ids.iter().filter_map(Value::as_str).map(String::from).collect()));
    }
    if let Some(h) = msg.pointer("/sessionResumptionUpdate/newHandle").and_then(Value::as_str).filter(|h| !h.is_empty()) {
        if msg.pointer("/sessionResumptionUpdate/resumable").and_then(Value::as_bool) != Some(false) {
            out.push(ServerEvent::ResumeHandle(h.to_string()));
        }
    }
    if msg.get("goAway").is_some() {
        out.push(ServerEvent::GoAway);
    }
    if let Some((i, o)) = usage_of(msg) {
        out.push(ServerEvent::Usage(i, o));
    }
    if let Some(e) = msg.get("error") {
        out.push(ServerEvent::Error(e.to_string()));
    }
    out
}

/// The `(input, output)` tokens a live server message reports. BLOCKED (usage.md section 14.2): nothing in this repository (code, fixtures,
/// specs) shows the field names of the live API's usage, so none is read and no session reports usage yet; every session is listed as
/// "not reported". When the names are known (from a recorded message), they are read here and nowhere else.
pub fn usage_of(_msg: &Value) -> Option<(u64, u64)> {
    None
}

/// base64 little-endian PCM16 -> samples (sign-correct: ReelGen's screeching bug).
pub fn decode_pcm16(b64: &str) -> Vec<i16> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).unwrap_or_default();
    bytes.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
}

/// Samples -> base64 little-endian PCM16 (what `audio_input` and the `audio` frame carry).
pub fn encode_pcm16(samples: &[i16]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
