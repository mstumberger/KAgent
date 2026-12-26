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
use super::{ollama, LocalModels};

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
        self.hub_place(&self.models_dir(), repo, file).ok().and_then(|p| self.measured_of(&p.to_string_lossy())).map(|m| json!(m)).unwrap_or(Value::Null)
    }

    fn store_measured(&self, path: &str, m: Measured) {
        let mut all = self.measured_all();
        all.schema_version = 1;
        all.files.insert(path.to_string(), m);
        let file = self.measured_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = kagent_core::atomic::write(&file, serde_json::to_string_pretty(&all).unwrap_or_default().as_bytes());
    }

    /// The Move put the file at `to`: its measurement goes with it (models-folder.md section 8.1).
    pub(crate) fn move_measured(&self, from: &std::path::Path, to: &std::path::Path) {
        let mut all = self.measured_all();
        let Some(m) = all.files.remove(&*from.to_string_lossy()) else { return };
        all.files.insert(to.to_string_lossy().into_owned(), m);
        if let Err(e) = kagent_core::atomic::write(&self.measured_file(), serde_json::to_string_pretty(&all).unwrap_or_default().as_bytes()) {
            tracing::warn!("measured.json could not follow a moved file: {e}");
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
        let ours = self.providers.kagent_router().is_some_and(|p| p.id == provider);
        ours.then(|| self.path_of_preset(model)).flatten()
    }

    async fn measure_answering(self: &Arc<Self>, provider: &str, model: &str, path: &str) -> Result<(), String> {
        let (tps, memory) = if self.ollama_providers().iter().any(|p| p.id == provider) {
            let base = self.base();
            (ollama::timed_generate(&base, model, PROMPT).await?, ollama::loaded_mb(&base, model).await)
        } else {
            // The router: one short answer of the model, its own `timings` (local-models.md section 14). Its memory per model is not
            // documented, so none is recorded.
            // In flight for the whole measurement (one flight, never two nested: a restart past its bound waits for this one);
            // the router is started when the owner asked for the measurement and it does not run.
            let _flight = self.router_flight().await?;
            // The folder is checked at every access (models-folder.md section 2): a running router is not enough.
            let a = self.ensure_router().await?;
            self.router_admits(model)?;
            let c = reqwest::Client::builder().timeout(Duration::from_secs(300)).build().map_err(|e| e.to_string())?;
            let body = json!({"model": model, "messages": [{"role": "user", "content": PROMPT}], "max_tokens": 64, "temperature": 0, "stream": false});
            let v: Value = c.post(format!("{}/chat/completions", a.base_url)).bearer_auth(&a.key).json(&body).send().await.map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
            (v["timings"]["predicted_per_second"].as_f64().ok_or("the router gave no timings")?, None)
        };
        self.store_measured(path, Measured { tokens_per_second: (tps * 10.0).round() / 10.0, memory_mb: memory, at: chrono::Local::now().format("%Y-%m-%d").to_string() });
        self.emit_pulls();
        Ok(())
    }

    /// `POST /api/local-models/library/measure {path}`: the owner asks for it now (the router is started if it has to be; the model
    /// loads with the request).
    pub async fn measure_now(self: &Arc<Self>, raw: &str) -> Outcome<Measured> {
        if let Some(name) = self.ollama_name_of(raw) {
            self.measure_answering(&self.ollama_provider().map(|p| p.id).unwrap_or_default(), &name, raw).await.map_err(Refusal::Upstream)?;
        } else if let (Some(id), Some(_)) = (self.preset_of(raw), self.llama_binary()) {
            let provider = self.providers.kagent_router().map(|p| p.id).unwrap_or_default();
            self.measure_answering(&provider, &id, raw).await.map_err(Refusal::Upstream)?;
        } else {
            return Err(Refusal::Conflict("register the file with Ollama, or install llama-server so the router can run it, first".into()));
        }
        self.measured_of(raw).ok_or_else(|| Refusal::Upstream("nothing was measured".into()))
    }
}
