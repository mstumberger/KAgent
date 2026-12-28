//! The embeddings client (models.md section 13): `POST <base>/embeddings` in the OpenAI format, for any provider that serves
//! an embedding model (Ollama's `/v1` too). Not counted by the usage module: it counts answers of chat models.

use anyhow::Context as _;
use serde_json::{json, Value};

use crate::config::{ApiType, Auth, ProviderEntry};

/// The most inputs of one request; the caller splits a longer list.
pub const BATCH: usize = 64;

/// Where the embeddings of this provider are asked for.
pub fn url(provider: &ProviderEntry) -> String {
    crate::routing::embeddings_url(&provider.api)
}

pub fn body(model: &str, inputs: &[String]) -> Value {
    json!({"model": model, "input": inputs, "encoding_format": "float"})
}

/// The vectors of an answer, in the order of the inputs (`data[].index`); an answer with another count, a missing vector
/// or an empty one is an error, so a caller never stores a wrong or partial result.
pub fn parse(answer: &Value, expected: usize) -> anyhow::Result<Vec<Vec<f32>>> {
    let data = answer.get("data").and_then(Value::as_array).context("the answer has no `data`")?;
    anyhow::ensure!(data.len() == expected, "{} vectors for {expected} inputs", data.len());
    let mut out: Vec<Option<Vec<f32>>> = vec![None; expected];
    for (position, item) in data.iter().enumerate() {
        let index = item.get("index").and_then(Value::as_u64).map_or(position, |i| i as usize);
        let vector: Vec<f32> = item.get("embedding").and_then(Value::as_array).context("an item has no `embedding`")?.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
        anyhow::ensure!(!vector.is_empty(), "an empty vector");
        *out.get_mut(index).context("an index outside the inputs")? = Some(vector);
    }
    out.into_iter().map(|v| v.context("an input has no vector")).collect()
}

/// The provider's key and headers on a request that is not a chat, as a chat completions request to it carries them.
pub(crate) fn with_key(mut r: reqwest::RequestBuilder, provider: &ProviderEntry) -> reqwest::RequestBuilder {
    if !provider.api_key.is_empty() {
        r = match Auth::of(&provider.api, ApiType::OpenaiChatCompletions) {
            Auth::XApiKey => r.header("x-api-key", &provider.api_key),
            Auth::XGoogApiKey => r.header("x-goog-api-key", &provider.api_key),
            Auth::Bearer => r.bearer_auth(&provider.api_key),
        };
    }
    for (k, v) in &provider.api.headers {
        r = r.header(k, v);
    }
    r
}

/// Embed `inputs` (at most `BATCH`) with `model` of `provider`.
pub async fn embed(http: &reqwest::Client, provider: &ProviderEntry, model: &str, inputs: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
    anyhow::ensure!(!inputs.is_empty() && inputs.len() <= BATCH, "between 1 and {BATCH} inputs");
    anyhow::ensure!(provider.enabled, "provider '{}' is disabled", provider.id);
    crate::router::ensure_reached(provider)?;
    let r = with_key(http.post(url(provider)).json(&body(model, inputs)), provider);
    let response = r.send().await.map_err(|e| anyhow::anyhow!("request failed: {e:#}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|e| anyhow::anyhow!("reading the answer: {e:#}"))?;
    if !status.is_success() {
        let short: String = text.chars().take(300).collect();
        anyhow::bail!("provider error {status}: {}", short.replace('\n', " "));
    }
    parse(&serde_json::from_str(&text).context("the answer is not JSON")?, inputs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // FIXTURE: from documentation, not recorded (OpenAI's embeddings answer).
    const ANSWER: &str = r#"{"object":"list","data":[{"object":"embedding","index":1,"embedding":[0.5,-0.25]},{"object":"embedding","index":0,"embedding":[1.0,0.0]}],"model":"text-embedding-3-small","usage":{"prompt_tokens":4,"total_tokens":4}}"#;

    #[test]
    fn vectors_come_back_in_the_order_of_the_inputs() {
        let v = parse(&serde_json::from_str(ANSWER).unwrap(), 2).unwrap();
        assert_eq!(v, vec![vec![1.0, 0.0], vec![0.5, -0.25]]);
    }

    #[test]
    fn a_wrong_answer_is_an_error_not_a_partial_result() {
        let answer = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert!(parse(&answer(ANSWER), 3).is_err(), "two vectors for three inputs");
        assert!(parse(&answer(r#"{"data":[{"index":0,"embedding":[]}]}"#), 1).is_err(), "an empty vector");
        assert!(parse(&answer(r#"{"data":[{"index":5,"embedding":[1]}]}"#), 1).is_err(), "an index outside");
        assert!(parse(&answer(r#"{"data":[{"index":0,"embedding":[1]},{"index":0,"embedding":[2]}]}"#), 2).is_err(), "an input with none");
        assert!(parse(&answer(r#"{"error":{}}"#), 1).is_err());
    }

    #[test]
    fn the_request_is_the_openai_one() {
        let p = ProviderEntry { id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api: crate::config::ApiConfig { api_type: ApiType::OpenaiChatCompletions, base_url: "http://127.0.0.1:11434/v1/".into(), headers: Default::default(), auth: None, routing: None }, api_key: String::new(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new(), caching: None, machine: None };
        assert_eq!(url(&p), "http://127.0.0.1:11434/v1/embeddings");
        assert_eq!(body("nomic-embed-text", &["a".into(), "b".into()]), json!({"model": "nomic-embed-text", "input": ["a", "b"], "encoding_format": "float"}));
    }

    #[tokio::test]
    async fn embed_sends_the_key_as_a_bearer_and_reads_the_answer() {
        let (base, hits, seen) = crate::client::tests::serve_seen(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{ANSWER}", ANSWER.len())).await;
        let p = ProviderEntry { api_key: "sekret".into(), api: crate::config::ApiConfig { base_url: base, ..Default::default() }, id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new(), caching: None, machine: None };
        let v = embed(&reqwest::Client::new(), &p, "m", &["a".into(), "b".into()]).await.unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let req = seen.lock().unwrap()[0].to_lowercase();
        assert!(req.starts_with("post /v1/embeddings ") && req.contains("authorization: bearer sekret"), "{req}");
        assert!(embed(&reqwest::Client::new(), &p, "m", &[]).await.is_err());
    }
}
