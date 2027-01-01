//! What KAgent and its llama.cpp servers hold of the GPU, memory and swap, and letting it go (resources.md). Reading starts no router
//! and loads or wakes no model; only the owner's click frees (and a sleeping model is unloaded, `sleeper.rs`), and no process KAgent did not start is ever signalled.

pub mod http;
pub mod machine;
pub mod read;
pub mod router;
pub mod sleeper;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use kagent_core::agent::Agent;
use kagent_providers::ProviderStore;
use serde::Serialize;
use serde_json::json;

use crate::local_models::keeper::Keeper;
use crate::local_models::{ollama, LocalModels};
use machine::Machine;

/// Everything a reading and a freeing look at.
pub struct Sources {
    pub local_models: Arc<LocalModels>,
    pub providers: Arc<ProviderStore>,
    pub keeper: Arc<Keeper>,
    pub agent: Arc<Agent>,
    pub machine: Machine,
}

/// How one entry is let go. Never sent to the page.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Target {
    #[default]
    Nothing,
    Own(String),
    Router { base: String, key: String, model: String },
    Ollama { base: String, name: String },
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub id: String,
    /// `ownRouter`, `router`, `ollama`, `helper` or `daemon`.
    pub kind: &'static str,
    pub name: String,
    pub state: String,
    pub busy: bool,
    pub gpu_mb: Option<u64>,
    pub ram_mb: Option<u64>,
    pub swap_mb: Option<u64>,
    pub freeable: bool,
    pub why: Option<String>,
    #[serde(skip)]
    pub target: Target,
    /// The model's process, when it is known.
    #[serde(skip)]
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuUse {
    pub index: usize,
    pub name: String,
    pub used_mb: u64,
    pub total_mb: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryUse {
    pub available_mb: Option<u64>,
    pub swap_used_mb: Option<u64>,
    pub swap_total_mb: Option<u64>,
}

/// What other programs hold, only as sums.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Others {
    pub gpu_mb: Option<u64>,
    pub swap_mb: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub gpus: Vec<GpuUse>,
    pub memory: MemoryUse,
    pub held: Vec<Held>,
    pub others: Others,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Freed {
    pub name: String,
    pub gpu_mb: Option<u64>,
    pub ram_mb: Option<u64>,
    pub swap_mb: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Named {
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub freed: Vec<Freed>,
    pub skipped: Vec<Named>,
    pub failed: Vec<Named>,
    pub before: Reading,
    pub after: Reading,
}

impl Sources {
    /// Why `held` may not be let go now; `None` when it may. A router model's slots are asked only here, and only while it is loaded.
    async fn busy_reason(&self, held: &Held) -> Option<String> {
        if held.busy {
            return Some(held.why.clone().unwrap_or_else(|| "it is in use".into()));
        }
        if held.state != "loaded" {
            return None;
        }
        let slots = match &held.target {
            Target::Router { base, key, model } => router::slots(base, key, model).await,
            Target::Own(model) => {
                let a = self.local_models.router_access()?;
                router::slots(&a.base_url, &a.key, model).await
            }
            _ => return None,
        };
        match slots {
            router::Slots::Idle => None,
            router::Slots::Busy => Some("it is processing a request".to_string()),
            router::Slots::Unknown => Some("KAgent cannot tell whether it is in use".to_string()),
        }
    }

    async fn let_go(&self, target: &Target) -> Result<(), String> {
        match target {
            Target::Nothing => Err("there is nothing to unload".into()),
            Target::Own(model) => self.local_models.router_unload(model).await.map_err(|e| format!("{e:?}")),
            Target::Router { base, key, model } => router::unload(base, key, model).await,
            Target::Ollama { base, name } => ollama::unload(base, name).await.map_err(|e| e.to_string()),
        }
    }

    /// `free`, one run at a time: `None` while another one is under way.
    pub async fn free_once(&self, force: bool) -> Option<Outcome> {
        let _one = self.local_models.freeing.try_lock().ok()?;
        Some(self.free(force).await)
    }

    /// Free what is freeable (resources.md section 3). One failure does not stop the rest.
    pub async fn free(&self, force: bool) -> Outcome {
        let before = self.read().await;
        let (mut freed, mut skipped, mut failed, mut gone) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for held in &before.held {
            if !held.freeable {
                if held.kind == "helper" {
                    skipped.push(Named { name: held.name.clone(), why: held.why.clone().unwrap_or_default() });
                }
                continue;
            }
            if !force {
                if let Some(why) = self.busy_reason(held).await {
                    skipped.push(Named { name: held.name.clone(), why });
                    continue;
                }
            }
            match self.let_go(&held.target).await {
                Ok(()) => {
                    freed.push(Freed { name: held.name.clone(), gpu_mb: held.gpu_mb, ram_mb: held.ram_mb, swap_mb: held.swap_mb });
                    gone.extend(held.pid);
                }
                Err(why) => failed.push(Named { name: held.name.clone(), why }),
            }
        }
        self.machine.wait_gone(&gone).await;
        machine::trim_heap();
        let after = self.read().await;
        Outcome { freed, skipped, failed, before, after }
    }
}

/// What the audit log keeps of a run: names and numbers, no address and no key.
pub fn audit_data(force: bool, o: &Outcome) -> serde_json::Value {
    json!({"force": force, "freed": o.freed, "skipped": o.skipped, "failed": o.failed, "swapLeftMb": o.after.memory.swap_used_mb})
}
