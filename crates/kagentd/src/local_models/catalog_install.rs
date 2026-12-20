//! A llama entry of the list on this machine (local-models.md sections 13B.2 and 13B.4): installed is every file of it found by the
//! library scan at its place under the models folder; remove unloads the model from the router first and then deletes exactly those
//! files, never by a pattern. No Ollama call, no pull, no register, no Modelfile.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use super::fit::Entry;
use super::library::Source;
use super::pull::{Outcome, Refusal};
use super::{catalog, shards, LocalModels};

const MB: u64 = 1024 * 1024;

impl LocalModels {
    /// The files of the models folder the library scan finds now.
    pub(crate) fn downloaded_paths(&self) -> Vec<PathBuf> {
        self.found().into_iter().filter(|f| f.source == Source::Downloaded).map(|f| f.path).collect()
    }

    /// The places of an entry's files and which of them the scan found.
    fn places(&self, e: &Entry, found: &[PathBuf]) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
        let (repo, file) = catalog::hub_name(&e.id)?;
        let all = catalog::dests(&self.models_dir(), repo, file).ok()?;
        let here = all.iter().filter(|p| found.contains(p)).cloned().collect();
        Some((all, here))
    }

    /// `<provider>::<preset>` for every provider of KAgent's own router.
    fn router_refs(&self, preset: &str) -> Vec<String> {
        let file = self.providers.providers();
        file.providers.values().filter(|p| p.machine == Some(kagent_providers::config::Machine::Kagent)).map(|p| format!("{}::{preset}", p.id)).collect()
    }

    /// The fields a llama row of `GET /api/local-models` adds (section 13B.2).
    pub(crate) fn llama_fields(&self, e: &Entry, found: &[PathBuf]) -> Value {
        let Some((repo, file)) = catalog::hub_name(&e.id) else { return json!({}) };
        let files = catalog::files(file);
        let (all, here) = self.places(e, found).unwrap_or_default();
        let installed = !all.is_empty() && here.len() == all.len();
        let preset = all.first().filter(|_| installed).and_then(|p| self.preset_of(&p.to_string_lossy()));
        let refs = preset.as_deref().map(|p| self.router_refs(p)).unwrap_or_default();
        let used: Vec<&str> = refs.iter().flat_map(|r| self.named_as(r)).collect();
        let size_mb = here.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum::<u64>() / MB;
        json!({
            "repo": repo, "file": file, "parts": (files.len() > 1).then_some(files.len()), "files": files,
            "have": here.len(), "installed": installed, "paths": here, "installedMb": size_mb,
            "preset": preset, "ref": refs.first(), "usedFor": used,
        })
    }

    /// `DELETE /api/local-models/catalog {id, sizeMb}`: the owner's click. `size_mb` is the size the page showed.
    pub async fn remove_catalog(self: &Arc<Self>, id: &str, size_mb: u64) -> Outcome<()> {
        let entry = self.entry(id).filter(|e| e.is_llama()).cloned().ok_or_else(|| Refusal::Invalid(format!("{id} is not a llama.cpp model of the list")))?;
        let dir = self.models_dir();
        let (all, here) = self.places(&entry, &self.downloaded_paths()).ok_or_else(|| Refusal::Invalid(format!("{id} names no file KAgent writes")))?;
        if here.is_empty() {
            return Err(Refusal::Missing(format!("{} is not installed", entry.name)));
        }
        let real_mb = here.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum::<u64>() / MB;
        if real_mb != size_mb {
            return Err(Refusal::Conflict(format!("{} is {real_mb} MB, not {size_mb} MB: look at the page again before removing it", entry.name)));
        }
        // The router's model of its first file: refused while a setting names it, unloaded first while the router runs.
        if let Some(preset) = all.first().and_then(|p| self.preset_of(&p.to_string_lossy())) {
            let used: Vec<String> = self.router_refs(&preset).iter().flat_map(|r| self.named_as(r)).map(String::from).collect();
            if !used.is_empty() {
                return Err(Refusal::Conflict(format!("{} is still set as {} in Settings: choose another model for that first, then remove it", entry.name, used.join(", "))));
            }
            if self.router_access().is_some() {
                match self.router_unload(&preset).await {
                    Ok(()) => {}
                    Err(Refusal::Conflict(m)) if m.contains("not running") => {}
                    Err(Refusal::Conflict(m)) => return Err(Refusal::Conflict(format!("{} could not be unloaded from the router: {m}; nothing was deleted", entry.name))),
                    Err(other) => return Err(Refusal::Upstream(format!("{} could not be unloaded from the router: {}; nothing was deleted", entry.name, refusal_text(other)))),
                }
            }
        }
        let mut gone = Vec::new();
        for p in &here {
            // Each one still a regular file reached through no link inside the models folder; a shard that is a hard link shared with
            // another model loses only this name.
            let plain = std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file());
            if !plain || !shards::inside(p, &dir) {
                continue;
            }
            match std::fs::remove_file(p) {
                Ok(()) => gone.push(p.clone()),
                Err(e) => {
                    self.forget_checked(&gone);
                    return Err(Refusal::Upstream(format!("{} could not be deleted ({e})", p.display())));
                }
            }
        }
        self.forget_checked(&gone);
        remove_empty_folders(&gone, &dir);
        self.presets_changed();
        self.emit_pulls();
        Ok(())
    }
}

fn refusal_text(r: Refusal) -> String {
    match r {
        Refusal::Invalid(m) | Refusal::Conflict(m) | Refusal::Missing(m) | Refusal::Upstream(m) => m,
    }
}

/// The folders the download made go with their last file; the models folder stays.
fn remove_empty_folders(gone: &[PathBuf], dir: &Path) {
    for p in gone {
        let mut up = p.parent().map(Path::to_path_buf);
        while let Some(d) = up.filter(|d| d != dir && d.starts_with(dir)) {
            if std::fs::remove_dir(&d).is_err() {
                break;
            }
            up = d.parent().map(Path::to_path_buf);
        }
    }
}
