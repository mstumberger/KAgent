//! Measured speed (local-models.md section 14): after the first real answer of a registered model, its
//! tokens per second and the memory it holds replace "not measured yet". The numbers are the runtime's own
//! timings of one short generation on the model that has just answered (it is loaded and warm), never an
//! estimate. A later measurement of the same file replaces the earlier one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::pull::{Outcome, Refusal};
use super::{library, llama_server, ollama, LocalModels};

const PROMPT: &str = "Count from one to twenty in words.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Measured {
    pub tokens_per_second: f64,
    /// What the model holds in memory, when the runtime said.
    pub memory_mb: Option<u64>,
    /// The day it was measured.
    pub at: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MeasuredFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    files: BTreeMap<String, Measured>,
}

fn rss_mb(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let kb: u64 = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kb / 1024)
}

impl LocalModels {
    fn measured_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("measured.json")
    }

    fn measured_all(&self) -> MeasuredFile {
        std::fs::read_to_string(self.measured_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn measured_of(&self, path: &str) -> Option<Measured> {
        self.measured_all().files.get(path).cloned()
    }

    /// The measurement of a file of a repository for the owner's list: `null` until there is one.
    pub(super) fn measured_for(&self, repo: &str, file: &str) -> Value {
        library::dest_path(&self.models_dir(), repo, file).ok().and_then(|p| self.measured_of(&p.to_string_lossy())).map(|m| json!(m)).unwrap_or(Value::Null)
    }

    fn store_measured(&self, path: &str, m: Measured) {
        let mut all = self.measured_all();
        all.schema_version = 1;
        all.files.insert(path.to_string(), m);
        let file = self.measured_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = file.with_extension("tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, file);
        }
    }

    /// A model answered (the usage module counted it): when it is a file of the library that has no
    /// measurement yet, measure it once, in the background.
    pub fn note_answer(self: &Arc<Self>, provider: &str, model: &str) {
        let Some(path) = self.path_of_answer(provider, model) else { return };
        if self.measured_of(&path).is_some() || !self.measuring.lock().unwrap().insert(path.clone()) {
            return;
        }
        let me = self.clone();
        let (provider, model) = (provider.to_string(), model.to_string());
        tokio::spawn(async move {
            if let Err(e) = me.measure_answering(&provider, &model, &path).await {
                tracing::info!("speed of {path} not measured: {e}");
            }
            me.measuring.lock().unwrap().remove(&path);
        });
    }

    fn path_of_answer(&self, provider: &str, model: &str) -> Option<String> {
        if self.ollama_providers().iter().any(|p| p.id == provider) {
            return self.path_of_ollama_name(model);
        }
        let s = self.server.lock().unwrap();
        let running = s.as_ref().filter(|s| s.alias == model && s.state == llama_server::SrvState::Running)?;
        let is_ours = self.providers.provider(provider).is_some_and(|p| p.name == llama_server::PROVIDER_NAME);
        is_ours.then(|| running.path.clone())
    }

    async fn measure_answering(&self, provider: &str, model: &str, path: &str) -> Result<(), String> {
        let (tps, memory) = if self.ollama_providers().iter().any(|p| p.id == provider) {
            let base = self.base();
            (ollama::timed_generate(&base, model, PROMPT).await?, ollama::loaded_mb(&base, model).await)
        } else {
            let (port, pid) = self.server.lock().unwrap().as_ref().map(|s| (s.port, s.pid)).ok_or("the server is gone")?;
            let c = reqwest::Client::builder().timeout(Duration::from_secs(300)).build().map_err(|e| e.to_string())?;
            let v: Value = c.post(format!("http://127.0.0.1:{port}/completion")).json(&json!({"prompt": PROMPT, "n_predict": 64, "temperature": 0, "cache_prompt": false})).send().await.map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
            (v["timings"]["predicted_per_second"].as_f64().ok_or("the server gave no timings")?, rss_mb(pid))
        };
        self.store_measured(path, Measured { tokens_per_second: (tps * 10.0).round() / 10.0, memory_mb: memory, at: chrono::Local::now().format("%Y-%m-%d").to_string() });
        self.emit_pulls();
        Ok(())
    }

    /// `POST /api/local-models/library/measure {path}`: the owner asks for it now (the model is started if it has to be).
    pub async fn measure_now(&self, raw: &str) -> Outcome<Measured> {
        if let Some(name) = self.ollama_name_of(raw) {
            self.measure_answering(&self.ollama_provider().map(|p| p.id).unwrap_or_default(), &name, raw).await.map_err(Refusal::Upstream)?;
        } else if self.server.lock().unwrap().as_ref().is_some_and(|s| s.path == raw && s.state == llama_server::SrvState::Running) {
            let alias = self.server.lock().unwrap().as_ref().map(|s| s.alias.clone()).unwrap_or_default();
            let provider = self.providers.providers().providers.values().find(|p| p.name == llama_server::PROVIDER_NAME).map(|p| p.id.clone()).unwrap_or_default();
            self.measure_answering(&provider, &alias, raw).await.map_err(Refusal::Upstream)?;
        } else {
            return Err(Refusal::Conflict("register the file with Ollama or start it with llama-server first".into()));
        }
        self.measured_of(raw).ok_or_else(|| Refusal::Upstream("nothing was measured".into()))
    }
}
