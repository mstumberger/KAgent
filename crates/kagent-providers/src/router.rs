//! The client side of a llama.cpp router (local-models.md sections 13.5 and 13.6): KAgent's own router is started and reached through
//! the daemon (`LocalRouter`), and every router, KAgent's or one at another address, gets the same behaviour: a long wait for a model
//! that loads, the status line "loading <model>" read from `GET /models`, one retry after 4 s on the 500 of a model process that died,
//! and the 400 of an unknown model in words.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

/// The wait for the start of an answer from a router is never shorter than this: a model load took 25 to 40 s, once 69 s (observed).
pub const START_LIMIT: Duration = Duration::from_secs(180);
/// The pause before the one retry: the router notices a dead model process a few seconds late (observed: 3 s).
pub const RETRY_PAUSE: Duration = Duration::from_secs(4);
/// How often `GET /models` is read while a request waits.
pub const POLL: Duration = Duration::from_secs(2);

/// Where KAgent's own router answers now, and its key (used for one request, never stored with the provider, never logged).
#[derive(Clone)]
pub struct Access {
    pub base_url: String,
    pub key: String,
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access").field("base_url", &self.base_url).field("key", &"<hidden>").finish()
    }
}

/// A request to KAgent's router is in flight until this is dropped (the daemon restarts the router only when none is).
pub struct InFlight(pub Box<dyn Send + Sync>);

/// The daemon's side of KAgent's own router, set on the provider store.
#[async_trait]
pub trait LocalRouter: Send + Sync {
    /// The router runs (it is started when it does not) and answers here.
    async fn ensure(&self) -> anyhow::Result<Access>;
    /// A request begins; it may wait while the router restarts, and fails when that takes too long.
    async fn begin(&self) -> anyhow::Result<InFlight>;
    /// Whether `model` is one of the presets the running router was started with (models-folder.md section 3): any other id is
    /// refused before a request with it leaves.
    fn admits(&self, model: &str) -> anyhow::Result<()>;
}

/// The saved address of KAgent's router: it cannot be dialled. The live port is never saved (local-models.md section 13.5).
pub const UNREACHED: &str = "http://127.0.0.1:0/v1";

/// Before a request to KAgent's own router: the daemon starts it when needed, and the request is sent to where it answers now with its
/// key; the answer holds the request in flight. `model` (a request for a model; `None` for the provider's own list) must be a preset of
/// the running router, else nothing is sent. Any other provider: nothing, `None`. Callers use `ProviderStore::reach`.
pub(crate) async fn reach_entry(store: &crate::ProviderStore, provider: &mut crate::config::ProviderEntry, model: Option<&str>) -> anyhow::Result<Option<InFlight>> {
    if provider.machine != Some(crate::config::Machine::Kagent) {
        return Ok(None);
    }
    let hook = store.local_router().ok_or_else(|| anyhow::anyhow!("{}: KAgent's local router is not available here", provider.name))?;
    let flight = hook.begin().await.map_err(|e| anyhow::anyhow!("{}: {e:#}", provider.name))?;
    let access = hook.ensure().await.map_err(|e| anyhow::anyhow!("{}: {e:#}", provider.name))?;
    if let Some(m) = model {
        hook.admits(m).map_err(|e| anyhow::anyhow!("{}: {e:#}", provider.name))?;
    }
    provider.api.base_url = access.base_url;
    provider.api_key = access.key;
    Ok(Some(flight))
}

/// Fail closed: KAgent's router that was not reached for this request (it has no key then) is never dialled.
pub fn ensure_reached(provider: &crate::config::ProviderEntry) -> anyhow::Result<()> {
    if provider.machine == Some(crate::config::Machine::Kagent) && (provider.api_key.is_empty() || provider.api.base_url == UNREACHED) {
        anyhow::bail!("{}: KAgent's local router was not reached for this request", provider.name);
    }
    Ok(())
}

/// What a failed answer of a router means for the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// A model process that died or did not load: ask once more after `RETRY_PAUSE`.
    RetryOnce,
    /// The router has no such model.
    Unknown,
    /// Anything else: the general rules.
    Other,
}

/// The message of an OpenAI-style error body, else the body.
fn message(body: &str) -> String {
    serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_else(|| body.to_string())
}

/// The router's own answer for a model it has no preset of: `model '<id>' not found` (lower-cased), nothing else.
fn is_unknown_model(m: &str) -> bool {
    m.strip_prefix("model '").and_then(|r| r.strip_suffix("' not found")).is_some_and(|id| !id.is_empty() && !id.contains('\''))
}

/// Read a router's failed answer (facts: 500 `proxy error: ...` and `model name=X failed to load`, 400 `model 'Z' not found`).
pub fn classify(status: u16, body: &str) -> Failure {
    let m = message(body).to_ascii_lowercase();
    match status {
        500 if m.contains("proxy error") || m.contains("failed to load") => Failure::RetryOnce,
        // Another request made the router unload this model between its load and this request (observed with b13435).
        400 if m.starts_with("model name=") && m.ends_with(" is not running") => Failure::RetryOnce,
        400 if is_unknown_model(&m) => Failure::Unknown,
        _ => Failure::Other,
    }
}

/// The router's own address: its OpenAI base without the trailing `/v1`.
pub fn root_of(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    b.strip_suffix("/v1").unwrap_or(b).to_string()
}

/// `status.value` of `model` in a `GET /models` answer.
pub fn status_in(list: &Value, model: &str) -> Option<String> {
    list["data"].as_array()?.iter().find(|m| m["id"] == model)?["status"]["value"].as_str().map(str::to_string)
}

/// `GET <root>/models` once; the model's status, or `None` when the router did not say.
pub async fn model_status(http: &reqwest::Client, base_url: &str, key: &str, model: &str) -> Option<String> {
    let mut r = http.get(format!("{}/models", root_of(base_url))).timeout(Duration::from_secs(5));
    if !key.is_empty() {
        r = r.bearer_auth(key);
    }
    let list: Value = r.send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    status_in(&list, model)
}

/// While a request waits for its first byte: read the model's status every `POLL`, and say "loading <model>" once when it is not
/// loaded. Never returns by itself; the caller drops it when the answer starts.
pub async fn watch_loading(http: reqwest::Client, base_url: String, key: String, model: String, say: impl Fn(String) + Send) {
    let mut said = false;
    loop {
        tokio::time::sleep(POLL).await;
        if said {
            continue;
        }
        if let Some(s) = model_status(&http, &base_url, &key, &model).await {
            if s != "loaded" {
                say(format!("loading {model}"));
                said = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_routers_failures_are_read_as_observed() {
        // FIXTURES from plans/facts-llama-router-observed.md (Q5, Q10): the bodies the router answered.
        assert_eq!(classify(500, r#"{"error":{"code":500,"message":"proxy error: Failed to read connection","type":"server_error"}}"#), Failure::RetryOnce);
        assert_eq!(classify(500, r#"{"error":{"code":500,"message":"model name=B failed to load","type":"server_error"}}"#), Failure::RetryOnce);
        assert_eq!(classify(400, r#"{"error":{"code":400,"message":"model 'Z' not found","type":"invalid_request_error"}}"#), Failure::Unknown);
        assert_eq!(classify(400, r#"{"error":{"code":400,"message":"model name=B is not running","type":"invalid_request_error"}}"#), Failure::RetryOnce);
        assert_eq!(classify(500, r#"{"error":{"code":500,"message":"out of memory","type":"server_error"}}"#), Failure::Other);
        assert_eq!(classify(400, r#"{"error":{"code":400,"message":"model name is missing from the request"}}"#), Failure::Other);
        assert_eq!(classify(503, "proxy error"), Failure::Other, "only a 500");
        // Only the router's own unknown-model answer: another program's 404 or a "not found" of something else is not "not in the library".
        assert_eq!(classify(404, r#"{"error":{"code":404,"message":"model 'Z' not found"}}"#), Failure::Other);
        assert_eq!(classify(404, "Not Found"), Failure::Other);
        assert_eq!(classify(400, r#"{"error":{"message":"file not found"}}"#), Failure::Other);
    }

    #[test]
    fn the_root_and_the_status_of_a_model_are_read() {
        assert_eq!(root_of("http://127.0.0.1:4000/v1/"), "http://127.0.0.1:4000");
        assert_eq!(root_of("http://h:1"), "http://h:1");
        let list = serde_json::json!({"data": [{"id": "a", "status": {"value": "loading"}}, {"id": "b", "status": {"value": "unloaded", "failed": true, "exit_code": 1}}]});
        assert_eq!(status_in(&list, "a").as_deref(), Some("loading"));
        assert_eq!(status_in(&list, "b").as_deref(), Some("unloaded"));
        assert_eq!(status_in(&list, "c"), None);
        assert!(!format!("{:?}", Access { base_url: "http://x".into(), key: "s3cret".into() }).contains("s3cret"));
    }
}
