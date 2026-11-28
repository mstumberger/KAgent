//! The reason a model test failed, as a category the daemon decides (models.md section 17.1): the page shows a label for the code and the
//! provider's own words after it, and never parses text. The failure arrives as the client wrote it (`provider error 401 Unauthorized: ...`,
//! `request failed: ...`, the free-model refusal), so the status it names decides before its words.

use serde_json::{json, Value};

/// The most characters of the provider's own words that the answer carries.
const MESSAGE_MAX: usize = 300;

/// The HTTP status a failure names: the client's `provider error 429 Too Many Requests: ...` or an `(HTTP 402)` / `HTTP 403` inside the text.
fn status_of(text: &str) -> Option<u16> {
    let digits = |rest: &str| rest.get(..3).filter(|d| d.bytes().all(|b| b.is_ascii_digit())).and_then(|d| d.parse().ok());
    if let Some(rest) = text.strip_prefix("provider error ") {
        return digits(rest);
    }
    text.find("HTTP ").and_then(|i| digits(&text[i + 5..]))
}

/// The category of a failed test.
pub fn code_of(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if text.starts_with(kagent_providers::store::FREE_LOCKED) {
        return "model_unavailable";
    }
    if lower.starts_with("provider '") && lower.ends_with("is disabled") {
        return "provider_unavailable";
    }
    match status_of(text) {
        Some(401 | 403) => return "auth",
        Some(404) => return "model_not_found",
        Some(402 | 429) => return "rate_limit",
        Some(503) => return "model_unavailable",
        Some(500..=599) => return "server",
        _ => {}
    }
    if has(&["has no model", "model not found", "model_not_found", "unknown model"]) || (lower.contains("model") && has(&["not found", "does not exist"])) {
        "model_not_found"
    } else if has(&["api key not valid", "valid api key", "invalid api key", "invalid_api_key", "unauthenticated", "permission_denied", "authentication", "unauthorized"]) {
        "auth"
    } else if has(&["quota", "rate limit", "rate_limit", "resource_exhausted", "out of credit", "too many requests"]) {
        "rate_limit"
    } else if has(&["overloaded", "unavailable", "high demand"]) {
        "model_unavailable"
    } else if has(&[
        "request failed", "connection refused", "connection reset", "unreachable", "timed out", "timeout", "dns error", "error sending request", "connect error",
        "error trying to connect", "failed to lookup", "name or service not known", "no route to host", "stream error",
    ]) {
        "network"
    } else {
        "unknown"
    }
}

/// The provider's own words: what follows `provider error <status>:`, or the whole failure when it has no such form.
pub fn message_of(text: &str) -> String {
    let own = match text.strip_prefix("provider error ") {
        Some(rest) => rest.split_once(':').map(|(_, detail)| detail).unwrap_or(""),
        None => text,
    };
    let own = own.trim();
    match own.char_indices().nth(MESSAGE_MAX) {
        Some((i, _)) => format!("{}...", &own[..i]),
        None => own.to_string(),
    }
}

/// The answer of a failed test.
pub fn failure(latency_ms: u64, text: &str) -> Value {
    json!({"ok": false, "latencyMs": latency_ms, "error": {"code": code_of(text), "message": message_of(text)}})
}

/// The failure of a provider with no address: no request is made.
pub fn no_endpoint() -> Value {
    json!({"ok": false, "latencyMs": 0, "error": {"code": "no_endpoint", "message": "the provider has no base URL; set one on its card"}})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The failures the client writes, one family at a time: `(failure, code)`. The bodies are the shapes each API answers with.
    const CASES: [(&str, &str); 22] = [
        // Anthropic Messages
        (r#"provider error 401 Unauthorized: {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#, "auth"),
        (r#"provider error 404 Not Found: {"type":"error","error":{"type":"not_found_error","message":"model: claude-x"}}"#, "model_not_found"),
        (r#"provider error 429 Too Many Requests: {"type":"error","error":{"type":"rate_limit_error","message":"quota of 50 requests per day reached"}}"#, "rate_limit"),
        (r#"provider error 529 <unknown status code>: {"type":"error","error":{"type":"overloaded_error"}}"#, "server"),
        // OpenAI chat completions and responses
        (r#"provider error 401 Unauthorized: {"error":{"message":"Incorrect API key provided","code":"invalid_api_key"}}"#, "auth"),
        (r#"provider error 404 Not Found: {"error":{"message":"The model `gpt-9` does not exist","code":"model_not_found"}}"#, "model_not_found"),
        (r#"provider error 400 Bad Request: {"error":{"message":"The model `gpt-9` does not exist","code":"model_not_found"}}"#, "model_not_found"),
        (r#"provider error 500 Internal Server Error: {"error":{"message":"The server had an error"}}"#, "server"),
        (r#"provider error 503 Service Unavailable: {"error":{"message":"The engine is currently overloaded"}}"#, "model_unavailable"),
        // Gemini generateContent
        (r#"provider error 400 Bad Request: {"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#, "auth"),
        (r#"provider error 429 Too Many Requests: {"error":{"code":429,"status":"RESOURCE_EXHAUSTED"}}"#, "rate_limit"),
        (r#"provider error 404 Not Found: {"error":{"code":404,"message":"models/gemini-9 is not found","status":"NOT_FOUND"}}"#, "model_not_found"),
        // Ollama native
        ("provider error 404 Not Found: {\"error\":\"model 'llama9' not found\"}", "model_not_found"),
        ("ollama: model requires more system memory", "unknown"),
        // The client's own failures
        ("request failed: error sending request for url (http://127.0.0.1:1/v1/chat/completions): client error (Connect): tcp connect error: Connection refused", "network"),
        ("timed out after 30 s", "network"),
        ("stream error: connection reset by peer", "network"),
        ("OpenRouter is out of credit (HTTP 402): add credit", "rate_limit"),
        ("provider 'gw' is disabled", "provider_unavailable"),
        ("provider 'gw' has no model 'x'", "model_not_found"),
        ("free only inside OpenCode: this free model answers only from OpenCode's own client, other clients get HTTP 403 (it was not tried as another product)", "model_unavailable"),
        ("provider error 403 Forbidden: {\"error\":\"no access\"}", "auth"),
    ];

    #[test]
    fn each_failure_of_each_api_family_has_its_code() {
        for (text, code) in CASES {
            assert_eq!(code_of(text), code, "{text}");
        }
    }

    #[test]
    fn the_status_decides_before_the_words_and_other_text_is_unknown() {
        // A 500 that talks of a key is still the server's; a 401 that talks of a quota is still the key's.
        assert_eq!(code_of(r#"provider error 500 Internal Server Error: invalid api key in the config"#), "server");
        assert_eq!(code_of("provider error 401 Unauthorized: quota"), "auth");
        assert_eq!(code_of("provider error 418 I'm a teapot: short and stout"), "unknown");
        assert_eq!(code_of(""), "unknown");
    }

    #[test]
    fn the_message_is_the_providers_own_words_cut_short() {
        assert_eq!(message_of("provider error 429 Too Many Requests: quota of 50 requests per day reached"), "quota of 50 requests per day reached");
        assert_eq!(message_of("provider error 401 Unauthorized"), "", "nothing was said after the status");
        assert_eq!(message_of("timed out after 30 s"), "timed out after 30 s");
        let long = format!("provider error 500 Internal Server Error: {}", "é".repeat(500));
        let m = message_of(&long);
        assert_eq!(m.chars().count(), MESSAGE_MAX + 3);
        assert!(m.ends_with("..."));
    }

    #[test]
    fn the_answer_has_the_shape_of_the_spec() {
        let v = failure(412, "provider error 401 Unauthorized: bad key");
        assert_eq!(v, json!({"ok": false, "latencyMs": 412, "error": {"code": "auth", "message": "bad key"}}));
        let v = no_endpoint();
        assert_eq!((v["ok"].clone(), v["latencyMs"].clone(), v["error"]["code"].clone()), (json!(false), json!(0), json!("no_endpoint")));
    }
}
