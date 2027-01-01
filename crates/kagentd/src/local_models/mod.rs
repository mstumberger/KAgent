//! Recommended local models (local-models.md, S47): what this machine can run, a shipped
//! list per job with a fit verdict, and downloads through Ollama. KAgent installs nothing but
//! models, and only when the owner asks. `fit.rs` holds the pure rules, `ollama.rs` the calls
//! to Ollama, `http.rs` the routes and `tool.rs` the `local_models` tool.

pub mod ask;
pub mod blob;
pub mod catalog;
pub mod catalog_install;
pub mod dedupe;
pub mod download;
pub(crate) mod download_run;
pub(crate) mod download_split;
mod download_start;
pub mod download_url;
pub mod download_http;
pub mod folder_http;
pub mod fit;
pub mod gguf;
pub mod http;
pub mod hub;
pub mod hub_api;
pub mod hub_http;
pub mod library;
pub mod llama_args;
pub mod keeper;
pub mod library_http;
pub mod library_scan;
pub mod manage;
pub mod measure;
pub mod migrate;
pub mod move_root;
pub mod ollama;
pub mod placement;
pub mod presets;
pub mod projector;
pub mod router;
pub mod router_cards;
pub mod router_control;
pub mod router_env;
pub mod router_presets;
pub mod preset_ids;
pub mod router_binary;
pub mod router_flight;
pub mod router_proc;
pub mod router_serve;
pub mod router_trust;
pub mod router_view;
pub(crate) mod root;
pub mod picks;
pub mod picks_http;
pub mod pull;
pub mod register;
pub mod runtime;
pub mod runtime_http;
pub mod settings;
pub mod shards;
pub mod tool;
pub mod vision;

#[cfg(test)]
mod tests_download;
#[cfg(test)]
mod tests_dataset_dl;
#[cfg(test)]
mod tests_split;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_keeper;
#[cfg(test)]
mod tests_hub;
#[cfg(test)]
mod tests_library;
#[cfg(test)]
mod tests_runtime;
#[cfg(test)]
mod tests_router;
#[cfg(test)]
mod tests_router_review;
#[cfg(test)]
mod tests_router_flights;
#[cfg(test)]
mod tests_router_cache;
#[cfg(test)]
mod tests_router_folder;
#[cfg(test)]
mod tests_router_sleep;
#[cfg(test)]
mod tests_folder_mark;
#[cfg(test)]
pub(crate) mod tests_reach;
#[cfg(test)]
mod tests_models_reach;
#[cfg(test)]
mod tests_models_folder;
#[cfg(test)]
mod tests_foreign;
#[cfg(test)]
mod tests_callers;
#[cfg(test)]
mod tests_callers_fix;
#[cfg(test)]
mod tests_prefix;
#[cfg(test)]
pub(crate) mod fake_router;
#[cfg(test)]
mod tests_picks;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_pull;
#[cfg(test)]
mod tests_dedupe;
#[cfg(test)]
mod tests_folder;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use kagent_core::platform::gpu::{self, Gpu};
use kagent_core::protocol::AgentEvent;
use kagent_providers::ProviderStore;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use self::fit::{Entry, Fit, Job};
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PullState {
    Queued,
    Pulling,
    Failed,
}

/// One row of `pulls`: a download that is waiting, running or failed (a finished one is an
/// installed model; a cancelled one is gone).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRow {
    pub id: String,
    pub state: PullState,
    pub done_mb: u64,
    pub total_mb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Where the machine's numbers come from: the probes, or fixed values (tests).
pub enum Hardware {
    Probe,
    #[cfg_attr(not(test), allow(dead_code))] // built by the tests
    Fixed { gpu: Option<Gpu>, ram_total_mb: u64 },
    /// Several cards, and free RAM of its own (tests).
    #[cfg_attr(not(test), allow(dead_code))] // built by the tests
    FixedMany { gpus: Vec<Gpu>, ram_total_mb: u64, ram_free_mb: u64 },
}

/// What the probes saw: every card, and the RAM.
pub struct Machine {
    pub gpus: Vec<Gpu>,
    pub ram_total_mb: u64,
    pub ram_free_mb: u64,
}

impl Machine {
    /// The card with the most memory.
    pub fn largest(&self) -> Option<Gpu> {
        gpu::largest(&self.gpus)
    }
}

/// Where the free disk space comes from: `df` on Ollama's model folder, or a fixed value (tests).
pub enum Disk {
    Probe,
    #[cfg_attr(not(test), allow(dead_code))] // built by the tests
    Fixed(Option<u64>),
}

/// The rows, whether a worker is going through them, and the way to stop the running one.
#[derive(Default)]
pub struct Pulls {
    pub rows: Vec<PullRow>,
    pub running: bool,
    pub cancel: HashMap<String, CancellationToken>,
}

/// Where the module keeps its files: `<config>/models/`, `<data>/models/`, and the home folder `~` reads as.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub config: std::path::PathBuf,
    pub data: std::path::PathBuf,
    pub home: Option<String>,
}

impl Dirs {
    /// The daemon's own (`KAGENT_HOME` is honoured by `Paths`). Nothing is created until a click needs it.
    pub fn resolve() -> Self {
        let p = crate::paths::Paths::resolve();
        Self { config: p.config, data: p.data, home: std::env::var("HOME").ok() }
    }
}

pub struct LocalModels {
    pub(crate) dirs: Dirs,
    /// The Hugging Face Hub (section 10); a fake in the tests.
    pub(crate) hub: hub::Hub,
    /// GitHub's release files (the OCR helper and language data): downloads that carry a `url`.
    pub(crate) external: hub::Hub,
    /// Called with the row of every download that finished and passed its checksum.
    pub(crate) done_hook: Mutex<Vec<download_url::DoneHook>>,
    /// The model and voice files of the local speech engines (local-speech.md section 5): only the catalog's exact addresses.
    pub(crate) speech_files: hub::Hub,
    /// The llama.cpp setup's release API and archives (section 13F.5): its three hosts only.
    pub(crate) llama_files: hub::Hub,
    pub(crate) downloads: Mutex<download::Downloads>,
    /// The llama.cpp router of section 13: its settings (tests change them) and its state.
    pub(crate) router_cfg: router::Cfg,
    pub(crate) router: router::Router,
    /// Set up llama.cpp (section 13F): its state and, in tests, the machine it reads.
    pub(crate) setup: runtime::State,
    /// Files being measured now (one measurement at a time per file).
    pub(crate) measuring: Mutex<std::collections::HashSet<String>>,
    /// One run of Free GPU and memory at a time (resources.md section 3).
    pub(crate) freeing: tokio::sync::Mutex<()>,
    /// One reader and writer of `preset-ids.json` at a time (`preset_ids`).
    pub(crate) ids_lock: Mutex<()>,
    pub(crate) providers: Arc<ProviderStore>,
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(crate) events: broadcast::Sender<AgentEvent>,
    pub(crate) list: Vec<Entry>,
    /// Ollama's address when it is not the provider's (tests).
    pub(crate) base_override: Option<String>,
    pub(crate) hardware: Hardware,
    pub(crate) disk: Disk,
    pub(crate) pulls: Mutex<Pulls>,
    /// Tests only: a transfer waits here for a permit once its row is `verifying`, so a test can act in that moment.
    pub(crate) verify_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// Moving an Ollama install to llama.cpp (section 13D).
    pub(crate) migrations: migrate::Migrations,
    /// Moving KAgent's model files into `<root>/kagent/` (models-folder.md section 8.1).
    pub(crate) moves: move_root::Moves,
    /// Tests only: their folders are temporary folders, which the setting refuses (`models-folder.md` section 1).
    pub(crate) temp_folders_ok: bool,
    /// New models into Ollama's own store (pull, Register): `pull::NEW_INTO_OLLAMA`, off (models-folder.md section 12).
    pub(crate) new_into_ollama: bool,
    /// Tests only (never set otherwise): a hard link fails the way a link to another file system does (`EXDEV`).
    pub(crate) link_exdev: std::sync::atomic::AtomicBool,
}

impl LocalModels {
    pub fn new(providers: Arc<ProviderStore>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>) -> Arc<Self> {
        let dirs = Dirs::resolve();
        Arc::new(Self { hub: hub::Hub::new(&dirs.config), external: hub::Hub::github(&dirs.config), speech_files: hub::Hub::speech(), llama_files: hub::Hub::llama(), done_hook: Mutex::new(Vec::new()), downloads: Mutex::new(Default::default()), router_cfg: Default::default(), router: Default::default(), setup: Default::default(), measuring: Mutex::new(Default::default()), freeing: Default::default(), ids_lock: Mutex::new(()), dirs, providers, settings, events, list: fit::shipped(), base_override: None, hardware: Hardware::Probe, disk: Disk::Probe, pulls: Mutex::new(Pulls::default()), verify_gate: Mutex::new(None), migrations: Default::default(), moves: Default::default(), temp_folders_ok: crate::local_models::settings::temp_models_ok(), new_into_ollama: pull::NEW_INTO_OLLAMA, link_exdev: Default::default() })
    }

    /// Ollama's address: the Ollama provider's, else the default. The debug-only seam `KAGENT_FAKE_OLLAMA` (a base URL) beats both, so a
    /// test daemon never probes the real Ollama of the machine (`seams.rs`; in a release build the variable is ignored).
    pub fn base(&self) -> String {
        if let Some(b) = &self.base_override {
            return b.clone();
        }
        if let Some(b) = crate::seams::seam("KAGENT_FAKE_OLLAMA") {
            return ollama::clean_base(&b);
        }
        match self.ollama_provider() {
            Some(p) => ollama::clean_base(&p.api.base_url),
            None => ollama::DEFAULT_BASE.into(),
        }
    }

    /// The owner's providers that speak Ollama's API, in their order.
    pub fn ollama_providers(&self) -> Vec<kagent_providers::config::ProviderEntry> {
        let file = self.providers.providers();
        file.order.iter().filter_map(|id| file.providers.get(id)).filter(|p| p.template_id == "ollama" || p.api.api_type == kagent_providers::ApiType::OllamaNative).cloned().collect()
    }

    /// The first of them, if any.
    pub fn ollama_provider(&self) -> Option<kagent_providers::config::ProviderEntry> {
        self.ollama_providers().into_iter().next()
    }

    /// The cards and the RAM now (read at every call: a card plugged in shows at the next look).
    pub(crate) async fn machine(&self) -> Machine {
        match &self.hardware {
            Hardware::Probe => Machine { gpus: gpu::probe_all().await, ram_total_mb: gpu::ram_total_mb(), ram_free_mb: gpu::ram_available_mb() },
            Hardware::Fixed { gpu, ram_total_mb } => Machine { gpus: gpu.iter().cloned().collect(), ram_total_mb: *ram_total_mb, ram_free_mb: *ram_total_mb },
            Hardware::FixedMany { gpus, ram_total_mb, ram_free_mb } => Machine { gpus: gpus.clone(), ram_total_mb: *ram_total_mb, ram_free_mb: *ram_free_mb },
        }
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.list.iter().find(|e| e.id == id)
    }

    /// The settings that name a model of the list, `(setting, ref)`.
    pub(crate) fn named_as(&self, model_ref: &str) -> Vec<&'static str> {
        let s = self.settings.read().unwrap();
        crate::api::providers::named_models(&s).into_iter().filter(|(_, r)| r == model_ref).map(|(k, _)| k).collect()
    }

    /// `provider::id` of a model in the owner's Ollama provider, when it has a row for it.
    pub(crate) fn model_ref(&self, installed_id: &str) -> Option<String> {
        let p = self.ollama_provider()?;
        p.models.iter().any(|m| m.id == installed_id).then(|| format!("{}::{installed_id}", p.id))
    }

    pub fn pull_rows(&self) -> Vec<PullRow> {
        self.pulls.lock().unwrap().rows.clone()
    }

    pub(crate) fn emit_pulls(&self) {
        let _ = self.events.send(AgentEvent::LocalModelsChanged { pulls: json!(self.pull_rows()) });
    }

    /// `GET /api/local-models` (local-models.md section 1).
    pub async fn view(&self) -> Value {
        self.view_with(false).await
    }

    /// The same; `offload`: the owner allows any model to be placed partly in RAM (section 8).
    pub async fn view_with(&self, offload: bool) -> Value {
        let machine = self.machine().await;
        let (gpu, ram) = (machine.largest(), machine.ram_total_mb);
        let base = self.base();
        let (tags, version) = tokio::join!(ollama::tags(&base), ollama::version(&base));
        let reachable = tags.is_ok();
        let installed_all = tags.unwrap_or_default();
        let language = self.settings.read().unwrap().persona.language.clone();
        let fits: Vec<Fit> = self.list.iter().map(|e| fit::fit(e.vram_mb, gpu.as_ref(), ram)).collect();
        let picks = fit::recommend(&self.list, &fits, &language);

        let installed: Vec<Value> = installed_all
            .iter()
            .map(|i| {
                let listed = self.list.iter().find(|e| ollama::same_id(&e.id, &i.id));
                let r = self.model_ref(&i.id);
                json!({
                    "id": i.id, "sizeMb": i.size_mb, "jobs": listed.map(|e| e.jobs.clone()).unwrap_or_default(),
                    "listed": listed.is_some(), "ref": r, "usedFor": r.as_deref().map(|r| self.named_as(r)).unwrap_or_default(),
                })
            })
            .collect();

        let found = if self.list.iter().any(|e| e.is_llama()) { self.downloaded_paths() } else { Vec::new() };
        let waiting = if self.list.iter().any(|e| e.is_llama()) { self.waiting_for_move() } else { Default::default() };
        let recommended: Vec<Value> = self
            .list
            .iter()
            .zip(&fits)
            .map(|(e, f)| {
                let have = installed_all.iter().find(|i| ollama::same_id(&e.id, &i.id) && !e.is_llama());
                let r = have.and_then(|i| self.model_ref(&i.id));
                let mut row = json!({
                    "id": e.id, "name": e.name, "jobs": e.jobs, "sizeMb": e.size_mb, "vramMb": e.vram_mb, "context": e.context,
                    "tools": e.tools, "languages": e.languages, "note": e.note, "engine": e.engine, "needs": e.needs,
                    "downloadable": e.downloadable() || e.is_llama(), "fit": f, "fitNote": fit::in_use_note(e.vram_mb, gpu.as_ref()),
                    "sparse": placement::is_sparse(&e.id, None),
                    "placement": placement::place(e.vram_mb, &machine.gpus, machine.ram_free_mb, ram, (offload || placement::is_sparse(&e.id, None)) && (e.downloadable() || e.is_llama())),
                    "recommendedFor": Job::ALL.iter().filter(|j| picks.get(j) == Some(&e.id)).collect::<Vec<_>>(),
                    "installed": have.is_some(), "installedId": have.map(|i| i.id.clone()),
                    "ref": r, "usedFor": r.as_deref().map(|r| self.named_as(r)).unwrap_or_default(),
                });
                // A llama entry: installed is in the library, not in Ollama (section 13B.2).
                if e.is_llama() {
                    if let (Some(row), Value::Object(extra)) = (row.as_object_mut(), self.llama_fields(e, &found, &waiting)) {
                        row.extend(extra);
                    }
                }
                row
            })
            .collect();

        json!({
            "ollama": {"reachable": reachable, "version": version, "baseUrl": base},
            "runtimes": {"llamaServer": self.llama_info().await, "strata": self.strata_info().await},
            "gpu": gpu,
            "modelsDir": self.models_dir_view().await,
            "gpus": machine.gpus,
            "vramSumMb": machine.gpus.iter().map(|g| g.vram_total_mb).sum::<u64>(),
            "ramTotalMb": ram,
            "ramFreeMb": machine.ram_free_mb,
            "installed": installed,
            "recommended": recommended,
            "pulls": self.pull_rows(),
        })
    }
}
