//! The owner's own llama.cpp router (local-models.md sections 13.1a and 13.8): recognised by what answers at a loopback address,
//! never by the provider's template. Its answers are data: only statuses and ids are read. No redirect, no proxy.

use std::time::Duration;

use serde_json::{json, Value};

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().timeout(Duration::from_secs(5)).build().unwrap_or_default()
}

fn keyed(r: reqwest::RequestBuilder, key: &str) -> reqwest::RequestBuilder {
    if key.is_empty() {
        r
    } else {
        r.bearer_auth(key)
    }
}

async fn get(base: &str, key: &str, path: &str, model: Option<&str>) -> Option<Value> {
    let mut url = reqwest::Url::parse(&format!("{}{path}", kagent_providers::router::root_of(base))).ok()?;
    if let Some(m) = model {
        url.query_pairs_mut().append_pair("model", m);
    }
    keyed(client().get(url), key).send().await.ok()?.error_for_status().ok()?.json().await.ok()
}

/// `GET /props` says `role: router`. It loads and wakes nothing.
pub async fn is_router_server(base: &str, key: &str) -> bool {
    get(base, key, "/props", None).await.is_some_and(|v| v["role"] == "router")
}

/// `(id, status)` of the models it has in memory (`loaded`, `loading`, `sleeping`).
pub async fn held_models(base: &str, key: &str) -> Vec<(String, String)> {
    let Some(list) = get(base, key, "/models", None).await else { return Vec::new() };
    let rows = list["data"].as_array().into_iter().flatten();
    rows.filter_map(|m| Some((m["id"].as_str()?.to_string(), m["status"]["value"].as_str()?.to_string())))
        .filter(|(_, s)| matches!(s.as_str(), "loaded" | "loading" | "sleeping"))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slots {
    Busy,
    Idle,
    /// `/slots` could not be read (no answer, an error such as `--no-slots`, not a list): the model may be answering someone.
    Unknown,
}

/// Whether a slot of a LOADED model is processing (the call resets the model's idle timer: never for another state).
pub async fn slots(base: &str, key: &str, model: &str) -> Slots {
    let answer = get(base, key, "/slots", Some(model)).await;
    match answer.as_ref().and_then(Value::as_array) {
        Some(a) if a.iter().any(|s| s["is_processing"] == true) => Slots::Busy,
        Some(a) if a.iter().all(|s| s["is_processing"].is_boolean()) => Slots::Idle,
        _ => Slots::Unknown,
    }
}

/// `POST /models/unload`: the model's process ends; the router stays.
pub async fn unload(base: &str, key: &str, model: &str) -> Result<(), String> {
    let url = format!("{}/models/unload?wait=1", kagent_providers::router::root_of(base));
    let r = keyed(client().post(url), key).timeout(Duration::from_secs(60)).json(&json!({"model": model})).send().await.map_err(|e| format!("the router did not answer: {}", e.without_url()))?;
    let status = r.status();
    if status.is_success() {
        return Ok(());
    }
    let body: Value = r.json().await.unwrap_or_default();
    let said: String = body["error"]["message"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect();
    Err(format!("the router answered {}: {said}", status.as_u16()))
}
