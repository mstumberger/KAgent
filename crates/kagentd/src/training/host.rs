//! What a run asks of the machine's local runtime (training.md sections 10 and 11): what is loaded, the card's memory, the clock, the folder
//! of models, and registering a model. The daemon's is over `LocalModels`; the tests use a fake of each.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Local};
use kagent_core::platform::gpu;

use crate::local_models::LocalModels;

#[async_trait]
pub trait Host: Send + Sync {
    /// The names of the models loaded in the local runtime now.
    async fn loaded(&self) -> Vec<String>;
    /// The largest card's memory, total and free (MB).
    async fn vram(&self) -> Option<(u64, u64)>;
    fn now(&self) -> DateTime<Local>;
    /// The models folder, open and checked (the default `~/models` is made when missing); why not when it is not ready. Training and
    /// its output live there (models-folder.md section 4): a run is not started, and a model is not placed, without it.
    fn models_root(&self) -> Result<kagent_core::models_folder::ModelsRoot, String>;
    /// Register a model file with the runtime under `name` (Ollama) or serve it by KAgent's router (its preset id); the name it has
    /// there, and the model ref the providers know it by.
    async fn register(&self, path: &Path, name: &str) -> Result<Registered, String>;
    async fn unregister(&self, path: &Path) -> Result<(), String>;
    /// The model ref of a model that is already in the runtime (the base of the evaluation), when the providers have it.
    fn ref_of(&self, runtime_id: &str) -> Option<String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub name: String,
    pub model_ref: String,
}

pub struct RealHost {
    pub models: Arc<LocalModels>,
}

#[async_trait]
impl Host for RealHost {
    async fn loaded(&self) -> Vec<String> {
        let mut names = crate::local_models::ollama::loaded_names(&self.models.base()).await;
        // The router's loaded or loading models hold the cards too (a sleeping one does not).
        for m in self.models.router_models().await.into_iter().filter(|m| m.status == "loaded" || m.status == "loading") {
            names.push(format!("llama-server: {}", m.id));
        }
        names
    }

    async fn vram(&self) -> Option<(u64, u64)> {
        gpu::largest(&gpu::probe_all().await).map(|g| (g.vram_total_mb, g.vram_free_mb))
    }

    fn now(&self) -> DateTime<Local> {
        Local::now()
    }

    fn models_root(&self) -> Result<kagent_core::models_folder::ModelsRoot, String> {
        // Nothing starts or is placed while a Move or a migration runs (fix round S5).
        if let Some(why) = self.models.models_busy() {
            return Err(why);
        }
        self.models.models_root_to_write().map_err(|u| u.to_string())
    }

    /// With `llama-server` installed the file is served by KAgent's router under its preset id (local-models.md section 13C.5); else
    /// it is registered with Ollama as before (until stage E).
    async fn register(&self, path: &Path, name: &str) -> Result<Registered, String> {
        if self.models.llama_binary().is_some() {
            let (id, model_ref) = self.models.router_serve(path).await?;
            return Ok(Registered { name: id, model_ref });
        }
        let raw = path.display().to_string();
        let registered = match self.models.register_ollama(&raw, Some(name)).await {
            Ok(n) => n,
            Err(crate::local_models::pull::Refusal::Conflict(m)) if m.contains("already registered") => self.models.ollama_name_of(&raw).ok_or(m)?,
            Err(e) => return Err(format!("{e:?}")),
        };
        let model_ref = self.models.model_ref(&registered).ok_or_else(|| format!("the providers do not list {registered}"))?;
        Ok(Registered { name: registered, model_ref })
    }

    async fn unregister(&self, path: &Path) -> Result<(), String> {
        self.models.router_unserve(path).await?;
        if self.models.ollama_name_of(&path.display().to_string()).is_none() {
            return Ok(());
        }
        match self.models.unregister_ollama(&path.display().to_string()).await {
            Ok(()) | Err(crate::local_models::pull::Refusal::Missing(_)) => Ok(()),
            Err(e) => Err(format!("{e:?}")),
        }
    }

    /// An Ollama model first, then a row of KAgent's router of exactly this id (a preset id has no `:` or `/`, so it never equals an
    /// Ollama name).
    fn ref_of(&self, runtime_id: &str) -> Option<String> {
        let ollama = self.models.ollama_providers().iter().find_map(|p| p.models.iter().find(|m| crate::local_models::ollama::same_id(runtime_id, &m.id) || crate::local_models::ollama::same_id(&m.id, runtime_id)).map(|m| format!("{}::{}", p.id, m.id)));
        ollama.or_else(|| self.models.router_row_ref(runtime_id))
    }
}
