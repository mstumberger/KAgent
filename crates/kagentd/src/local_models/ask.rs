//! One request of the daemon's own callers (screen watch, the markets reader) to a model of KAgent's router, through the provider layer
//! (local-models.md section 13C): `ProvidersClient` reaches the router (it is started when needed, the request is in flight while it
//! runs), and the router's client rules apply (the wait for a load, the one retry). The answer's text is data for the caller to parse.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::model::{ModelClient, ModelRequest};
use kagent_providers::ProviderStore;
use tokio_util::sync::CancellationToken;

/// A sleeping or unloaded model loads first (25 to 40 s observed, 69 s once): the whole request may take this long.
pub const LIMIT: Duration = Duration::from_secs(240);

/// The answer's text, or the reason in a short sentence of our own. Security work: the router's words and the address it answers on are
/// untrusted and never reach the page; the log keeps the status and the first 300 characters of what it said, without addresses.
/// `cancel` ends the request in flight (a stopped screen watch), which lets a waiting restart of the router go on.
pub async fn ask_router(providers: &Arc<ProviderStore>, request: ModelRequest, cancel: &CancellationToken) -> Result<String, String> {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let client = kagent_providers::ProvidersClient::new(providers.clone());
    let model = request.model_ref.clone();
    match tokio::time::timeout(LIMIT, client.complete(request, tx, cancel.clone())).await {
        Ok(Ok(answer)) => Ok(answer.text),
        Ok(Err(e)) => {
            let raw = format!("{e:#}");
            tracing::debug!("a request to the local router failed: {}", scrub(&raw));
            Err(reason(&raw))
        }
        Err(_) => Err(format!("{model} did not answer within {} s", LIMIT.as_secs())),
    }
}

/// The fixed sentence for an error of the provider layer: the status when there is one, never its text.
fn reason(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("provider error ") {
        let status: String = rest.chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
        if status.len() == 3 {
            return format!("the local model answered {status}");
        }
    }
    if raw == "cancelled" {
        return "the request was stopped".into();
    }
    if raw.starts_with("request failed") || raw.starts_with("stream error") {
        return "the local model did not answer".into();
    }
    if raw.contains("timed out") {
        return "the local model did not start answering in time".into();
    }
    "the local model could not be reached".into()
}

/// At most 300 characters of `raw`, every web address cut out.
fn scrub(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().map(|w| if w.contains("://") { "<address>" } else { w }).collect();
    kagent_core::util::truncate_str(&words.join(" "), 300).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_becomes_a_fixed_sentence_without_the_address_or_the_body() {
        let body = reason("provider error 500 Internal Server Error: {\"error\":\"boom at http://127.0.0.1:41233/v1\"}");
        assert_eq!(body, "the local model answered 500");
        let down = reason("request failed: error sending request for url (http://127.0.0.1:41233/v1/chat/completions): connection refused");
        assert_eq!(down, "the local model did not answer");
        for t in [&body, &down, &reason("llama-server ended before it was ready: /home/x/secret.gguf"), &reason("cancelled")] {
            assert!(!t.contains("127.0.0.1") && !t.contains("http") && !t.contains('/'), "{t}");
        }
        let logged = scrub(&format!("request failed: (http://127.0.0.1:41233/v1/x) {}", "y".repeat(500)));
        assert!(!logged.contains("127.0.0.1") && logged.chars().count() <= 303, "{logged}");
    }
}
