//! The preview of a migration (local-models.md section 13D.2, `GET /api/local-models/migrate`): it reads Ollama's store, the library,
//! the settings, the profiles and the workflows, and changes nothing. What it computes for the apply (the blobs and targets of each
//! model, the references found) rides along unserialised.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::refs::{self, Need};
use super::store::{self, StoreModel};
use super::targets::{self, Action, Kind, Projector};
use super::super::{ollama, pull, LocalModels};

const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRow {
    pub name: String,
    pub digest: String,
    pub size_mb: u64,
    pub kind: Kind,
    pub action: Action,
    pub reason: Option<String>,
    pub target: Option<PathBuf>,
    pub preset_id: Option<String>,
    pub projector: Projector,
    pub chat_template: bool,
    pub split: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefRow {
    pub at: String,
    pub old: String,
    pub new: Option<String>,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRow {
    pub folder: String,
    pub providers: Vec<String>,
    pub add: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRow {
    pub id: String,
    pub name: String,
    pub local: bool,
    pub enabled: bool,
    pub disable_after: bool,
    pub kept_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub plan_id: String,
    pub ollama_folder: Option<PathBuf>,
    pub folder_found: bool,
    pub candidates: Vec<PathBuf>,
    pub ollama_running: bool,
    pub router: Value,
    pub models: Vec<ModelRow>,
    pub refs: Vec<RefRow>,
    pub project_rules: Vec<RuleRow>,
    pub providers: Vec<ProviderRow>,
    pub owner_values: Vec<Value>,
    pub notes: Vec<String>,
    pub disk_needed_mb: u64,
    pub free_mb: Option<u64>,
    /// Each reference found, with the index of its model row (when the store has the model).
    #[serde(skip)]
    pub found: Vec<(refs::Found, Option<usize>)>,
}

impl Preview {
    /// The SHA-256 of the answer without what changes by itself (`planId`, `ollamaRunning`, `freeMb`, `notes`).
    pub fn compute_id(&self) -> String {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            for k in ["planId", "ollamaRunning", "freeMb", "notes"] {
                o.remove(k);
            }
        }
        Sha256::digest(v.to_string().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// What every model row of one preview is computed against.
struct Scan<'a> {
    blobs: &'a Path,
    dir: &'a Path,
    known: &'a [super::super::shards::Known],
    models_dev: Option<u64>,
    uid: u32,
}

impl LocalModels {
    /// The folders that are looked at for Ollama's store, in order.
    pub(crate) fn store_candidates(&self) -> Vec<PathBuf> {
        if let Some(v) = &self.migrations.cfg.store {
            return v.clone();
        }
        let mut v: Vec<PathBuf> = Vec::new();
        v.extend(std::env::var("OLLAMA_MODELS").ok().filter(|e| !e.is_empty()).map(PathBuf::from));
        v.extend(self.home().map(|h| PathBuf::from(h).join(".ollama/models")));
        v.push(PathBuf::from("/usr/share/ollama/.ollama/models"));
        v
    }

    /// The Ollama providers of this machine (template `ollama` or API `ollama-native`, a loopback base): the ones that are migrated.
    pub(crate) fn local_ollama_ids(&self) -> Vec<String> {
        self.ollama_providers().into_iter().filter(|p| pull::is_local(&p.api.base_url)).map(|p| p.id).collect()
    }

    /// `GET /api/local-models/migrate?folder=`: the dry run. Reads only.
    pub async fn migrate_preview(self: &Arc<Self>, folder: Option<&str>) -> Preview {
        let candidates = self.store_candidates();
        let chosen = match folder.map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => Some(PathBuf::from(f)),
            None => candidates.iter().find(|c| std::fs::symlink_metadata(c).is_ok()).cloned(),
        };
        let ids = self.local_ollama_ids();
        let base = self.base();
        let running = !ids.is_empty() && pull::is_local(&base) && tokio::time::timeout(std::time::Duration::from_secs(3), ollama::tags(&base)).await.is_ok_and(|r| r.is_ok());
        let me = self.clone();
        let mut p = tokio::task::spawn_blocking(move || me.build_preview(chosen, candidates, ids)).await.unwrap_or_else(|e| empty(None, Vec::new(), format!("the preview failed: {e}")));
        p.ollama_running = running;
        if !running {
            p.notes.push("Ollama does not answer: the manifests on disk are read, the cross-check with Ollama's list is skipped".into());
        }
        p.free_mb = match &self.disk {
            super::super::Disk::Fixed(v) => *v,
            super::super::Disk::Probe => super::super::library::free_mb_at(&self.models_dir()).await,
        };
        p.plan_id = p.compute_id();
        p
    }

    fn build_preview(&self, chosen: Option<PathBuf>, candidates: Vec<PathBuf>, ids: Vec<String>) -> Preview {
        let Some(folder) = chosen else {
            let shown: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
            return empty(None, candidates, format!("no Ollama models folder at {}: type the folder", if shown.is_empty() { "the usual places".into() } else { shown.join(", ") }));
        };
        let st = match store::read(&folder) {
            Ok(s) => s,
            Err(e) => return empty(Some(folder), candidates, e),
        };
        let dir = self.models_dir();
        let known = self.known_files();
        let scan = Scan { blobs: &st.blobs, dir: &dir, known: &known, models_dev: targets::dev_of(&dir), uid: kagent_core::sandbox::grants::uid() };
        let mut taken = HashMap::new();
        let mut rows: Vec<ModelRow> = st.models.iter().map(|m| self.model_row(m, &scan, &mut taken)).collect();
        // The ids the router would give the new targets (predicted; the apply reads the real ones).
        // Computed on a copy of the ids map: the preview writes nothing, not even KAgent's own files.
        let targets_all: Vec<PathBuf> = rows.iter().filter(|r| r.action.moves()).filter_map(|r| r.target.clone()).collect();
        let predicted = self.predict_ids(&targets_all);
        for r in rows.iter_mut() {
            if let Some(i) = r.target.as_ref().and_then(|t| targets_all.iter().position(|x| x == t)) {
                r.preset_id = Some(predicted[i].clone()).filter(|id| !id.is_empty());
            }
        }
        let mut notes = st.notes.clone();
        for m in &st.models {
            if m.more_projectors > 0 {
                notes.push(format!("{} has {} more projector layers: the first is used, as Ollama does", m.name, m.more_projectors));
            }
        }
        let mut p = Preview {
            plan_id: String::new(),
            ollama_folder: Some(st.folder.clone()),
            folder_found: true,
            candidates,
            ollama_running: false,
            router: json!({"installed": self.llama_binary().is_some(), "providerId": self.router_id()}),
            models: rows,
            refs: Vec::new(),
            project_rules: Vec::new(),
            providers: Vec::new(),
            owner_values: Vec::new(),
            notes,
            disk_needed_mb: 0,
            free_mb: None,
            found: Vec::new(),
        };
        p.disk_needed_mb = p.models.iter().filter(|m| m.action == Action::CopyIfAllowed).map(|m| m.size_mb).sum();
        super::preview_refs::fill(self, &mut p, &ids);
        p
    }

    /// The router's provider id: KAgent's own router provider's, else the id it will get.
    pub(crate) fn router_id(&self) -> String {
        self.providers.kagent_router().map(|p| p.id).unwrap_or_else(|| "local".into())
    }

    fn model_row(&self, m: &StoreModel, scan: &Scan<'_>, taken: &mut HashMap<String, String>) -> ModelRow {
        let (blobs, dir, known) = (scan.blobs, scan.dir, scan.known);
        let h = m.header();
        let mut row = ModelRow {
            name: m.name.clone(),
            digest: m.digest().to_string(),
            size_mb: m.size_bytes().div_ceil(MB),
            kind: targets::kind_of(m),
            action: Action::Skip,
            reason: m.cannot.clone(),
            target: None,
            preset_id: None,
            projector: targets::projector_of(m),
            chat_template: h.is_some_and(|h| h.has_chat_template),
            split: m.shards.len(),
        };
        if m.cannot.is_some() {
            row.kind = Kind::Unknown;
            return row;
        }
        if row.kind == Kind::Embedding {
            row.reason = Some("an embedding model: embeddings stay on Ollama in this version".into());
            return row;
        }
        // A model KAgent registered from a library file is that file (section 12): nothing is linked.
        if let Some(path) = m.name.strip_suffix(":latest").filter(|n| n.starts_with("kagent/")).and_then(|n| self.path_of_ollama_name(n)) {
            row.action = Action::AlreadyInLibrary;
            row.target = Some(PathBuf::from(path));
            return row;
        }
        // A one-file model whose blob KAgent already checked at another place of the library (a Hub download of the same file).
        if m.shards.len() == 1 && m.projector.is_none() {
            let b = &m.shards[0].blob;
            if let Some(k) = known.iter().find(|k| k.sha256 == b.hex && k.size_bytes == b.size && super::super::shards::usable(k, dir) && !(k.path.starts_with(dir.join("kagent").join("from-ollama")) || k.path.starts_with(dir.join("from-ollama")))) {
                row.action = Action::AlreadyInLibrary;
                row.target = Some(k.path.clone());
                return row;
            }
        }
        let chosen = match targets::choose(m, dir, blobs, known, taken) {
            Ok(c) => c,
            Err(e) => {
                row.reason = Some(e);
                return row;
            }
        };
        row.target = chosen.targets.first().cloned();
        if chosen.done {
            row.action = Action::AlreadyMigrated;
        } else {
            let first = m.shards[0].blob.path(blobs);
            let (a, why) = targets::link_or_copy(&first, scan.models_dev, scan.uid);
            row.action = a;
            row.reason = why;
        }
        if row.projector == Projector::MaybeMerged {
            row.reason = Some([row.reason.clone().unwrap_or_default(), "its projector may be merged into the model file: it is moved as a chat model without vision, and only after the router loaded it".into()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("; "));
        }
        row
    }
}

/// A preview with nothing to move and why.
fn empty(folder: Option<PathBuf>, candidates: Vec<PathBuf>, why: String) -> Preview {
    let mut p = Preview { plan_id: String::new(), ollama_folder: folder, folder_found: false, candidates, ollama_running: false, router: json!({}), models: Vec::new(), refs: Vec::new(), project_rules: Vec::new(), providers: Vec::new(), owner_values: Vec::new(), notes: vec![why], disk_needed_mb: 0, free_mb: None, found: Vec::new() };
    p.plan_id = p.compute_id();
    p
}

/// What a place of this kind needs that the model row may lack; `None` when the ref can move.
pub fn refusal(need: Need, row: Option<&ModelRow>) -> Option<String> {
    match need {
        Need::Embedding => return Some("embeddings stay on Ollama in this version (local-models.md section 13D.6)".into()),
        Need::Other => return Some("not a chat or vision place: it stays on Ollama".into()),
        _ => {}
    }
    let Some(row) = row else { return Some("no file of this model on this machine: it stays on Ollama".into()) };
    if !row.action.moves() {
        return Some(format!("the model is not moved: {}", row.reason.clone().unwrap_or_default()));
    }
    match need {
        Need::Vision if row.kind != Kind::Vision => Some(if row.projector == Projector::MaybeMerged {
            "a model with a merged projector reads no images in llama.cpp".into()
        } else {
            "the model has no projector: it reads no images in llama.cpp".into()
        }),
        Need::Chat if !row.chat_template => Some("the file has no chat template".into()),
        _ => None,
    }
}
