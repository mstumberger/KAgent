//! The few calls to Ollama (local-models.md): its version, its installed models, and
//! (`pull.rs`) the pull stream. KAgent never installs Ollama; an unreachable one is a state.

use std::time::Duration;

use serde::Deserialize;

pub const DEFAULT_BASE: &str = "http://127.0.0.1:11434";

/// The address of Ollama's own API from a provider's base URL (which may end in `/v1`).
pub fn clean_base(base: &str) -> String {
    let b = base.trim().trim_end_matches('/').trim_end_matches("/v1").trim_end_matches("/api").trim_end_matches('/');
    if b.is_empty() {
        DEFAULT_BASE.into()
    } else {
        b.into()
    }
}

/// One installed model of `GET /api/tags`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub size_mb: u64,
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct Version {
    version: String,
}

pub fn client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder().timeout(timeout).build().unwrap_or_default()
}

/// `GET /api/tags`.
pub async fn tags(base: &str) -> anyhow::Result<Vec<Installed>> {
    let t: Tags = client(Duration::from_secs(4)).get(format!("{base}/api/tags")).send().await?.error_for_status()?.json().await?;
    Ok(t.models.into_iter().map(|m| Installed { id: m.name, size_mb: m.size / (1024 * 1024) }).collect())
}

/// `GET /api/version`.
pub async fn version(base: &str) -> Option<String> {
    let r = client(Duration::from_secs(4)).get(format!("{base}/api/version")).send().await.ok()?.error_for_status().ok()?;
    r.json::<Version>().await.ok().map(|v| v.version)
}

/// `POST /api/create {model, modelfile}`: Ollama builds the model from a Modelfile (`FROM <path>`). An error
/// answer carries Ollama's own words.
pub async fn create(base: &str, name: &str, modelfile: &str) -> Result<(), String> {
    let r = client(Duration::from_secs(30 * 60)).post(format!("{base}/api/create")).json(&serde_json::json!({"model": name, "modelfile": modelfile, "stream": false})).send().await.map_err(|e| format!("Ollama did not answer: {e}"))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    let said = serde_json::from_str::<serde_json::Value>(text.lines().last().unwrap_or("")).ok().and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
    match (status.is_success(), said) {
        (true, None) => Ok(()),
        (_, Some(e)) => Err(e),
        (false, None) => Err(format!("Ollama answered {status}: {}", text.trim())),
    }
}

/// `DELETE /api/delete {model}`.
pub async fn delete(base: &str, name: &str) -> Result<(), String> {
    let r = client(Duration::from_secs(60)).delete(format!("{base}/api/delete")).json(&serde_json::json!({"model": name})).send().await.map_err(|e| format!("Ollama did not answer: {e}"))?;
    if r.status().is_success() {
        return Ok(());
    }
    let status = r.status();
    Err(format!("Ollama refused to remove {name} ({status}): {}", r.text().await.unwrap_or_default().trim()))
}

/// What a short generation measured: tokens per second from Ollama's own timings.
pub async fn timed_generate(base: &str, name: &str, prompt: &str) -> Result<f64, String> {
    let body = serde_json::json!({"model": name, "prompt": prompt, "stream": false, "options": {"num_predict": 64, "temperature": 0}});
    let r = client(Duration::from_secs(10 * 60)).post(format!("{base}/api/generate")).json(&body).send().await.map_err(|e| format!("Ollama did not answer: {e}"))?;
    let v: serde_json::Value = r.error_for_status().map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
    let (count, ns) = (v["eval_count"].as_u64().unwrap_or(0), v["eval_duration"].as_u64().unwrap_or(0));
    if count == 0 || ns == 0 {
        return Err("Ollama gave no timings".into());
    }
    Ok(count as f64 / (ns as f64 / 1e9))
}

/// `GET /api/ps`: the memory (MB) a loaded model holds, by name.
pub async fn loaded_mb(base: &str, name: &str) -> Option<u64> {
    let v: serde_json::Value = client(Duration::from_secs(4)).get(format!("{base}/api/ps")).send().await.ok()?.json().await.ok()?;
    v["models"].as_array()?.iter().find(|m| m["name"].as_str().is_some_and(|n| same_id(name, n)) || m["model"].as_str().is_some_and(|n| same_id(name, n)))?["size"].as_u64().map(|b| b / (1024 * 1024))
}

/// `GET /api/ps` with what each model holds: `(name, MB in all, MB of it on the graphics cards)`; a number it does not say is
/// `None`. `None` when Ollama does not answer.
pub async fn loaded_memory(base: &str) -> Option<Vec<(String, Option<u64>, Option<u64>)>> {
    let v: serde_json::Value = client(Duration::from_secs(4)).get(format!("{base}/api/ps")).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    let mb = |m: &serde_json::Value, key: &str| m[key].as_u64().map(|b| b / (1024 * 1024));
    Some(v["models"].as_array()?.iter().filter_map(|m| Some((m["name"].as_str().or(m["model"].as_str())?.to_string(), mb(m, "size"), mb(m, "size_vram")))).collect())
}

/// `GET /api/ps`: the names of the models loaded now (none when Ollama does not answer).
pub async fn loaded_names(base: &str) -> Vec<String> {
    let Ok(r) = client(Duration::from_secs(4)).get(format!("{base}/api/ps")).send().await else { return Vec::new() };
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    v["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str().or(m["model"].as_str()).map(String::from)).collect()
}

/// A model Ollama has in memory, and when it lets it go (unix seconds), as `GET /api/ps` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub name: String,
    pub expires_at: Option<i64>,
}

/// `GET /api/ps` with the expiry of each model. `None` when Ollama does not answer.
pub async fn loaded(base: &str) -> Option<Vec<Loaded>> {
    let v: serde_json::Value = client(Duration::from_secs(4)).get(format!("{base}/api/ps")).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    Some(
        v["models"]
            .as_array()?
            .iter()
            .filter_map(|m| {
                let name = m["name"].as_str().or(m["model"].as_str())?.to_string();
                let expires_at = m["expires_at"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.timestamp());
                Some(Loaded { name, expires_at })
            })
            .collect(),
    )
}

/// Ollama's documented unload: `POST /api/generate {model, keep_alive: 0}` (no prompt, nothing is generated).
pub async fn unload(base: &str, name: &str) -> Result<(), String> {
    let r = client(Duration::from_secs(10)).post(format!("{base}/api/generate")).json(&serde_json::json!({"model": name, "keep_alive": 0})).send().await.map_err(|e| format!("Ollama did not answer: {e}"))?;
    if r.status().is_success() { Ok(()) } else { Err(format!("Ollama answered {}", r.status())) }
}

/// A listed id and an installed name are one model: equal, or the listed id has no tag and
/// Ollama's is `:latest` (`nomic-embed-text` is installed as `nomic-embed-text:latest`).
pub fn same_id(listed: &str, installed: &str) -> bool {
    listed == installed || (!listed.contains(':') && installed == format!("{listed}:latest"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases() {
        assert_eq!(clean_base("http://127.0.0.1:11434/v1"), "http://127.0.0.1:11434");
        assert_eq!(clean_base("http://127.0.0.1:11434/"), "http://127.0.0.1:11434");
        assert_eq!(clean_base("http://box:11434/api"), "http://box:11434");
        assert_eq!(clean_base(""), DEFAULT_BASE);
    }

    #[test]
    fn ids() {
        assert!(same_id("gemma3:4b", "gemma3:4b"));
        assert!(same_id("nomic-embed-text", "nomic-embed-text:latest"));
        assert!(!same_id("gemma3:4b", "gemma3:12b"));
        assert!(!same_id("gemma3:4b", "gemma3:4b:latest"));
        assert!(!same_id("nomic-embed-text", "nomic-embed-text-v2:latest"));
    }
}
