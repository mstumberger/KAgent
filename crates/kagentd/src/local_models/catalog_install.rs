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
        // Nothing is installed while the models folder is not ready (models-folder.md section 2).
        let root = self.models_root().ok()?;
        let all = catalog::files(file).iter().map(|f| self.hub_place(root.path(), repo, f)).collect::<Result<Vec<_>, _>>().ok()?;
        let here = all.iter().filter(|p| found.contains(p)).cloned().collect();
        Some((all, here))
    }

    /// `<provider>::<preset>` for every provider of KAgent's own router.
    fn router_refs(&self, preset: &str) -> Vec<String> {
        let file = self.providers.providers();
        file.providers.values().filter(|p| p.machine == Some(kagent_providers::config::Machine::Kagent)).map(|p| format!("{}::{preset}", p.id)).collect()
    }

    /// The fields a llama row of `GET /api/local-models` adds (section 13B.2).
    pub(crate) fn llama_fields(&self, e: &Entry, found: &[PathBuf], waiting: &super::move_root::waiting::Waiting) -> Value {
        let Some((repo, file)) = catalog::hub_name(&e.id) else { return json!({}) };
        let files = catalog::files(file);
        let (all, here) = self.places(e, found).unwrap_or_default();
        let installed = !all.is_empty() && here.len() == all.len();
        let preset = all.first().filter(|_| installed).and_then(|p| self.preset_of(&p.to_string_lossy()));
        let refs = preset.as_deref().map(|p| self.router_refs(p)).unwrap_or_default();
        let used: Vec<&str> = refs.iter().flat_map(|r| self.named_as(r)).collect();
        let size_mb = here.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum::<u64>() / MB;
        // A file of it the Move would bring from the old folder: the page shows that in place of Install (models-folder.md section 13).
        let old = (!installed).then(|| all.iter().filter(|p| !here.contains(p)).find_map(|p| waiting.at(p))).flatten();
        json!({
            "inOldFolder": old,
            "repo": repo, "file": file, "parts": (files.len() > 1).then_some(files.len()), "files": files,
            "have": here.len(), "installed": installed, "paths": here, "installedMb": size_mb,
            "preset": preset, "ref": refs.first(), "usedFor": used,
        })
    }

    /// `DELETE /api/local-models/catalog {id, sizeMb}`: the owner's click. `size_mb` is the size the page showed. Refused whole, before
    /// anything is unloaded or deleted, when any file of the entry cannot be removed (section 13B.4).
    pub async fn remove_catalog(self: &Arc<Self>, id: &str, size_mb: u64) -> Outcome<()> {
        if let Some(why) = self.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        let entry = self.entry(id).filter(|e| e.is_llama()).cloned().ok_or_else(|| Refusal::Invalid(format!("{id} is not a llama.cpp model of the list")))?;
        let (repo, file) = catalog::hub_name(&entry.id).ok_or_else(|| Refusal::Invalid(format!("{id} names no file KAgent writes")))?;
        // Nothing is removed while the models folder is not ready (models-folder.md section 2).
        let dir = self.models_root().map_err(|u| Refusal::Conflict(u.to_string()))?.path().to_path_buf();
        let all = catalog::files(file).iter().map(|f| self.hub_place(&dir, repo, f)).collect::<Result<Vec<_>, _>>().map_err(Refusal::Invalid)?;
        // Every file at one of the entry's places, link or not: each must be one the library found, a regular file under the models folder.
        let present: Vec<PathBuf> = all.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).cloned().collect();
        if present.is_empty() {
            return Err(Refusal::Missing(format!("{} is not installed", entry.name)));
        }
        let found = self.downloaded_paths();
        if let Some(bad) = present.iter().find(|p| !removable(p, &dir) || !found.contains(p)) {
            return Err(Refusal::Conflict(format!("{} is another program's file, or is reached through a link or is not a regular file of the models folder: nothing was deleted", bad.display())));
        }
        let real_mb = present.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum::<u64>() / MB;
        if real_mb != size_mb {
            return Err(Refusal::Conflict(format!("{} is {real_mb} MB, not {size_mb} MB: look at the page again before removing it", entry.name)));
        }
        // A download of it, or of a shard it shares (the same SHA-256 as one of its files), would leave an orphan behind.
        let names = catalog::files(file);
        let hashes: Vec<String> = self.known_files().into_iter().filter(|k| present.contains(&k.path)).map(|k| k.sha256).collect();
        let downloading = self.download_rows().iter().any(|r| (r.repo == repo && names.contains(&r.file)) || all.iter().any(|p| p.to_string_lossy() == r.dest) || hashes.contains(&r.sha256));
        if downloading {
            return Err(Refusal::Conflict(format!("{} is still downloading: cancel the download first", entry.name)));
        }
        // The router's model of its first file: refused while a setting names it or a request may be on it, unloaded first.
        if let Some(preset) = all.first().and_then(|p| self.preset_of(&p.to_string_lossy())) {
            let used: Vec<String> = self.router_refs(&preset).iter().flat_map(|r| self.named_as(r)).map(String::from).collect();
            if !used.is_empty() {
                return Err(Refusal::Conflict(format!("{} is still set as {} in Settings: choose another model for that first, then remove it", entry.name, used.join(", "))));
            }
            if self.router_access().is_some() {
                // Stage A counts the requests in flight to the router as a whole (section 13.4): any of them counts while this model is up.
                if self.router.st.lock().unwrap().in_flight > 0 && self.router_models().await.iter().any(|m| m.id == preset && matches!(m.status.as_str(), "loaded" | "loading")) {
                    return Err(Refusal::Conflict("the model is answering a request; try again when it is done".into()));
                }
                match self.router_unload(&preset).await {
                    Ok(()) => {}
                    Err(Refusal::Conflict(m)) if m == NOT_RUNNING => {}
                    Err(Refusal::Conflict(m)) => return Err(Refusal::Conflict(format!("{} could not be unloaded from the router: {m}; nothing was deleted", entry.name))),
                    Err(other) => return Err(Refusal::Upstream(format!("{} could not be unloaded from the router: {}; nothing was deleted", entry.name, refusal_text(other)))),
                }
            }
        }
        let mut gone = Vec::new();
        for p in &present {
            // Checked again just before: a shard that is a hard link shared with another model loses only this name.
            let deleted = if removable(p, &dir) { std::fs::remove_file(p).map_err(|e| e.to_string()) } else { Err("it changed into a link".into()) };
            if let Err(e) = deleted {
                self.forget_checked(&gone);
                remove_empty_folders(&gone, &dir);
                self.presets_changed();
                return Err(Refusal::Upstream(format!("{} could not be deleted ({e}); {} of {} files were deleted", p.display(), gone.len(), present.len())));
            }
            gone.push(p.clone());
        }
        self.forget_checked(&gone);
        remove_empty_folders(&gone, &dir);
        self.presets_changed();
        self.emit_pulls();
        Ok(())
    }
}

/// The router's exact answer to an unload of a model that is not loaded (plans/facts-llama-router-observed.md): fine for a removal.
const NOT_RUNNING: &str = "model is not running";

/// A regular file of its own under the models folder, reached through no link.
fn removable(p: &Path, dir: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()) && shards::inside(p, dir)
}

fn refusal_text(r: Refusal) -> String {
    match r {
        Refusal::Invalid(m) | Refusal::Conflict(m) | Refusal::Missing(m) | Refusal::Upstream(m) => m,
    }
}

/// The folders the download made go with their last file, under KAgent's own folder only; the models folder and another program's folders stay.
fn remove_empty_folders(gone: &[PathBuf], dir: &Path) {
    let own = dir.join(kagent_core::models_folder::scan::OWN);
    for p in gone {
        let mut up = p.parent().map(Path::to_path_buf);
        while let Some(d) = up.filter(|d| *d != own && d.starts_with(&own)) {
            if std::fs::remove_dir(&d).is_err() {
                break;
            }
            up = d.parent().map(Path::to_path_buf);
        }
    }
}
