//! Registering a model file with Ollama (local-models.md section 12), switched off while `LocalModels::new_into_ollama` is (models-folder.md
//! section 12: Ollama would copy the file into its own store); Unregister stays. A Modelfile that points at the
//! file (`FROM <path>`) and Ollama's `/api/create`, so the model appears as a model of the Ollama provider,
//! with roles guessed from the header. Unregistering removes it from Ollama and the provider and never
//! touches the file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::pull::{Outcome, Refusal};
use super::{gguf, library, ollama, LocalModels};

/// What the Modelfile of `path` says: the file, and a context length only when the header gives one that is
/// not huge (Ollama keeps the file's own template).
pub fn modelfile(path: &Path, context: Option<u64>) -> String {
    let mut text = format!("FROM {}\n", path.display());
    if let Some(c) = context.filter(|c| (1..=32768).contains(c)) {
        text.push_str(&format!("PARAMETER num_ctx {c}\n"));
    }
    text
}

/// `kagent/<the file's name without .gguf, lower-case, anything but a-z 0-9 . _ - made into ->`.
pub fn ollama_name(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let clean = clean.trim_matches(|c| c == '-' || c == '.').to_string();
    format!("kagent/{}", if clean.is_empty() { "model".to_string() } else { clean.chars().take(100).collect() })
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Registry {
    #[serde(default)]
    schema_version: u32,
    /// File path -> the name Ollama knows it by.
    #[serde(default)]
    ollama: BTreeMap<String, String>,
}

impl LocalModels {
    fn registry_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("registered.json")
    }

    fn registry(&self) -> Registry {
        std::fs::read_to_string(self.registry_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save_registry(&self, mut r: Registry) -> Outcome<()> {
        r.schema_version = 1;
        let file = self.registry_file();
        let io = |e: std::io::Error| Refusal::Upstream(format!("the registration could not be saved ({e})"));
        std::fs::create_dir_all(file.parent().unwrap_or(&self.dirs.data)).map_err(io)?;
        kagent_core::atomic::write(&file, serde_json::to_string_pretty(&r).unwrap_or_default().as_bytes()).map_err(io)
    }

    /// The Move put the file at `to`: its registration goes with it (models-folder.md section 8.1).
    pub(crate) fn move_registered(&self, from: &std::path::Path, to: &std::path::Path) {
        let mut reg = self.registry();
        let Some(name) = reg.ollama.remove(&*from.to_string_lossy()) else { return };
        reg.ollama.insert(to.to_string_lossy().into_owned(), name);
        if let Err(e) = self.save_registry(reg) {
            tracing::warn!("registered.json could not follow a moved file: {e:?}");
        }
    }

    /// The name Ollama knows the file by, when it is registered.
    pub fn ollama_name_of(&self, path: &str) -> Option<String> {
        self.registry().ollama.get(path).cloned()
    }

    /// The file a registered Ollama name belongs to.
    pub fn path_of_ollama_name(&self, name: &str) -> Option<String> {
        self.registry().ollama.iter().find(|(_, n)| ollama::same_id(n, name) || ollama::same_id(name, n)).map(|(p, _)| p.clone())
    }

    /// `POST /api/local-models/library/ollama {path, name?}`.
    pub async fn register_ollama(self: &Arc<Self>, raw: &str, name: Option<&str>) -> Outcome<String> {
        // Ollama copies the file into its own store, outside the models folder: a second copy (models-folder.md section 12).
        if !self.new_into_ollama {
            return Err(Refusal::Conflict(super::pull::OLLAMA_STORE.into()));
        }
        let path = PathBuf::from(raw);
        let found = self.found().into_iter().find(|f| f.path == path).ok_or_else(|| Refusal::Missing(format!("{raw} is not in the library: add it from disk or download it first")))?;
        let mut reg = self.registry();
        if let Some(have) = reg.ollama.get(raw) {
            return Err(Refusal::Conflict(format!("{raw} is already registered as {have}")));
        }
        let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) if n.len() <= 120 && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':')) => n.to_string(),
            Some(n) => return Err(Refusal::Invalid(format!("\"{n}\" is not a name Ollama takes (letters, digits, . _ - / :)"))),
            None => ollama_name(&path),
        };
        if reg.ollama.values().any(|n| *n == name) {
            return Err(Refusal::Conflict(format!("the name {name} is used by another file")));
        }
        if raw.contains('\n') || raw.contains('\r') {
            return Err(Refusal::Invalid("the path has a line break in it".into()));
        }
        let base = self.base();
        let installed = ollama::tags(&base).await.map_err(|_| Refusal::Conflict(format!("Ollama is not reachable at {base}: start it (KAgent does not install Ollama), then try again")))?;
        if installed.iter().any(|i| ollama::same_id(&name, &i.id)) {
            return Err(Refusal::Conflict(format!("Ollama already has a model called {name}")));
        }
        // Only a file the models folder admits, by its real path (models-folder.md section 3).
        let real = self.models_root().map_err(|u| Refusal::Conflict(u.to_string()))?.admit(&path, kagent_core::models_folder::Want::File).map_err(|r| Refusal::Invalid(r.to_string()))?.real;
        let header = library::header_of(&real).ok();
        let text = modelfile(&real, header.as_ref().and_then(|h| h.context_length));
        let mf = self.dirs.data.join("models").join("modelfiles").join(format!("{}.Modelfile", name.replace('/', "__").replace(':', "_")));
        if let Some(dir) = mf.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Refusal::Upstream(format!("the Modelfile could not be written ({e})")))?;
        }
        std::fs::write(&mf, &text).map_err(|e| Refusal::Upstream(format!("the Modelfile could not be written ({e})")))?;
        ollama::create(&base, &name, &text).await.map_err(|why| {
            Refusal::Upstream(format!("Ollama could not create {name}: {why}. The Modelfile is {}; you can run it yourself: ollama create {name} -f {}", mf.display(), mf.display()))
        })?;
        self.arrive_registered(&name, header.as_ref(), found.has_projector).await.map_err(Refusal::Upstream)?;
        reg.ollama.insert(raw.to_string(), name.clone());
        self.save_registry(reg)?;
        self.emit_pulls();
        Ok(name)
    }

    /// The new model as a row of the Ollama provider: on, the roles of its header, its context length.
    async fn arrive_registered(&self, name: &str, header: Option<&gguf::Header>, has_projector: bool) -> Result<(), String> {
        let provider = self.ensure_provider()?;
        let after = crate::api::providers::refresh_models(&self.providers, &provider.id).await.map_err(|e| e.2)?;
        let Some(found) = after.models.iter().find(|m| ollama::same_id(name, &m.id)).map(|m| m.id.clone()) else {
            return Err(format!("Ollama does not list {name} after creating it"));
        };
        let roles: Vec<String> = library::guess_roles(header, has_projector).into_iter().filter(|r| *r != "vision" && *r != "embedding").map(String::from).collect();
        let vision = library::guess_roles(header, has_projector).contains(&"vision");
        let ctx = header.and_then(|h| h.context_length);
        self.providers
            .update(&provider.id, |p| {
                if let Some(row) = p.models.iter_mut().find(|m| m.id == found) {
                    row.enabled = true;
                    row.roles = roles.clone();
                    row.config.supports_image = Some(vision);
                    row.config.context_window = ctx;
                }
            })
            .map_err(|e| format!("{e:#}"))?;
        Ok(())
    }

    /// `DELETE /api/local-models/library/ollama {path}`: the model leaves Ollama and the provider; the file stays.
    pub async fn unregister_ollama(&self, raw: &str) -> Outcome<()> {
        let mut reg = self.registry();
        let name = reg.ollama.get(raw).cloned().ok_or_else(|| Refusal::Missing(format!("{raw} is not registered with Ollama")))?;
        let base = self.base();
        let installed = ollama::tags(&base).await.map_err(|_| Refusal::Conflict(format!("Ollama is not reachable at {base}: start it, then try again")))?;
        if let Some(have) = installed.into_iter().find(|i| ollama::same_id(&name, &i.id)) {
            let used: Vec<String> = self.ollama_providers().iter().flat_map(|p| self.named_as(&format!("{}::{}", p.id, have.id))).map(String::from).collect();
            if !used.is_empty() {
                return Err(Refusal::Conflict(format!("{name} is still set as {} in Settings: choose another model for that first, then unregister it", used.join(", "))));
            }
            ollama::delete(&base, &have.id).await.map_err(Refusal::Upstream)?;
            for p in self.ollama_providers() {
                let _ = self.providers.update(&p.id, |p| p.models.retain(|m| m.id != have.id));
            }
        }
        reg.ollama.remove(raw);
        self.save_registry(reg)?;
        self.emit_pulls();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modelfile_points_at_the_file_and_sets_a_modest_context_only() {
        let p = Path::new("/home/me/models/a/b/m-Q4_K_M.gguf");
        assert_eq!(modelfile(p, None), "FROM /home/me/models/a/b/m-Q4_K_M.gguf\n");
        assert_eq!(modelfile(p, Some(8192)), "FROM /home/me/models/a/b/m-Q4_K_M.gguf\nPARAMETER num_ctx 8192\n");
        assert_eq!(modelfile(p, Some(262144)), "FROM /home/me/models/a/b/m-Q4_K_M.gguf\n", "a huge context would take all the memory: left to Ollama");
        assert_eq!(modelfile(p, Some(0)), modelfile(p, None));
    }

    #[test]
    fn the_name_is_in_the_kagent_namespace_and_is_made_of_safe_characters() {
        assert_eq!(ollama_name(Path::new("/m/Qwen3-Coder-30B-A3B.Q4_K_M.gguf")), "kagent/qwen3-coder-30b-a3b.q4_k_m");
        assert_eq!(ollama_name(Path::new("/m/Weird Name (v2)!.gguf")), "kagent/weird-name--v2");
        assert_eq!(ollama_name(Path::new("/m/.gguf")), "kagent/gguf");
        assert_eq!(ollama_name(Path::new("/m/---.gguf")), "kagent/model");
    }
}
