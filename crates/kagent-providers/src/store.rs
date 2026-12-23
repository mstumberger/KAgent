//! ProviderStore: the single owner of providers.json (config.md section 4).

mod credentials;
mod migrate;
mod patch;
pub mod price;
mod resolve;
mod router;
pub use router::{RouterModel, KAGENT_ROUTER_NAME};
mod view;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_api;
#[cfg(test)]
mod tests_migrate;

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::config::{mask_key, ApiType, BuiltinCatalog, ModelConfigPatch, ModelEntry, ProviderEntry, ProvidersFile, Template};
use crate::discovery::correct_roles;
use crate::rules::{resolve, ModelConfig};

pub use migrate::Migrated;
pub use credentials::{split_account, valid_name, RouteSource, ROUTE_PROVIDER};
pub use patch::{ModelAdd, ModelChange, ProviderPatch, Refused};

/// `providers.json` version 3 (models.md section 15.1) merged the split OpenCode providers; version 4 added the capabilities.
pub const SCHEMA_VERSION: u32 = 4;
/// Version 4 (media.md section 1): the roles are derived from the capabilities; a row whose stored roles differ from the derived ones is pinned.
const CAPABILITIES_VERSION: u32 = 4;
/// Version 2 (S40): the roles of the rows of an old fetch are corrected, in memory, at the load.
const ROLES_VERSION: u32 = 2;

pub struct ProviderStore {
    path: PathBuf,
    file: RwLock<ProvidersFile>,
    catalog: BuiltinCatalog,
    secrets: RwLock<Option<std::sync::Arc<dyn SecretSink>>>,
    /// The daemon's routes (routes.md section 2): a route name to its ordered concrete refs.
    routes: RwLock<Option<RouteSource>>,
    /// The daemon's provider rules per project (routes.md section 12): a folder to the rule that applies to it.
    pub(crate) rules: RwLock<Option<crate::project_rule::RuleSource>>,
    /// The daemon's side of KAgent's own llama.cpp router (local-models.md section 13.5); none in tests that have no router.
    pub(crate) local_router: RwLock<Option<std::sync::Arc<dyn crate::router::LocalRouter>>>,
    /// What a llama.cpp server on this machine said about itself (local-models.md section 13E.2): in memory, per provider and model.
    pub(crate) facts: crate::server_facts::Cache,
}

/// A model reference `"<providerId>::<modelId>"` split into its parts.
pub fn split_ref(model_ref: &str) -> Option<(&str, &str)> {
    let (p, m) = model_ref.split_once("::")?;
    if p.is_empty() || m.is_empty() {
        return None;
    }
    Some((p, m))
}

/// Why a free model of OpenCode cannot be picked (models.md section 15).
pub const FREE_LOCKED: &str = "free only inside OpenCode";

pub const SECRET_SERVICE: &str = "secret-service";

/// The models the settings name: `(setting, model ref)` for `chatModel`, `fastModel`,
/// `fallbackModel`, `visionModel` and `liveModel`.
pub type Named<'a> = [(&'a str, &'a str)];

/// Where API keys go when a keyring is available. Implementations must not block
/// (the daemon forwards to an async task).
pub trait SecretSink: Send + Sync {
    fn put(&self, provider_id: &str, key: &str);
    fn delete(&self, provider_id: &str);
}

pub struct ResolvedModel {
    pub provider: ProviderEntry,
    pub model: ModelEntry,
    pub config: ModelConfig,
    /// The named credential whose key `provider.api_key` holds (routes.md section 4); none: the provider's own.
    pub credential: Option<String>,
}

impl ResolvedModel {
    /// What counters and limits are kept under: the provider's id, or `<id>#<credential>` (usage.md section 11).
    pub fn account(&self) -> String {
        match &self.credential {
            Some(name) => format!("{}#{name}", self.provider.id),
            None => self.provider.id.clone(),
        }
    }

    /// The key to send is there, or the provider is a local one that needs none.
    pub fn has_key(&self) -> bool {
        !self.provider.api_key.is_empty() || crate::local::is_local(&self.provider)
    }

    /// A free model that answers only inside its vendor's own client, and has not answered this owner's key (models.md section 15).
    pub fn locked(&self) -> bool {
        self.model.details.as_ref().is_some_and(|d| d.locked())
    }

    /// The API this model is called through: its own `apiType`, else the provider's (models.md section 11).
    pub fn api_type(&self) -> ApiType {
        self.model.api_type.unwrap_or(self.provider.api.api_type)
    }

    /// A live (speech-to-speech) model by nature: it cannot answer text turns. The one
    /// place that decides it: the resolved config says so, every role the rules give is
    /// `live`, or the id reads as one (`discovery::roles_from_id`). The row's own roles
    /// are the owner's choice of job, checked apart (`ProviderStore::usable`).
    pub fn is_live(&self) -> bool {
        let rules_live = !self.config.roles.is_empty() && self.config.roles.iter().all(|x| x == "live");
        self.config.supports_live || rules_live || crate::discovery::roles_from_id(&self.model.id) == ["live"]
    }
}

impl ProviderStore {
    /// `named`: the models the settings name. They keep their roles when the rows of
    /// an old fetch are corrected (models.md section 3).
    pub fn load(path: impl Into<PathBuf>, catalog: BuiltinCatalog, named: &[String]) -> anyhow::Result<Self> {
        let path = path.into();
        let mut file = if path.exists() {
            serde_json::from_slice(&std::fs::read(&path)?)?
        } else {
            ProvidersFile { schema_version: SCHEMA_VERSION, ..Default::default() }
        };
        // Once, for a file written before S40: rows its fetch marked `chat` (a
        // text-to-speech, image or music model) get the roles of their id. In memory:
        // the next save writes them with the new version, so a role the owner gives
        // such a row later is never taken back at a start.
        if file.schema_version < ROLES_VERSION {
            for p in file.providers.values_mut() {
                let fixed = correct_roles(p, named);
                if fixed > 0 {
                    tracing::info!("{}: {} models are not chat models", p.id, fixed);
                }
            }
            file.schema_version = ROLES_VERSION;
        }
        // Version 4, in memory like version 2: no model changes its roles (media.md section 1).
        if file.schema_version < CAPABILITIES_VERSION {
            for p in file.providers.values_mut() {
                let pinned = p.models.iter_mut().map(|m| m.pin_if_differs()).filter(|pinned| *pinned).count();
                if pinned > 0 {
                    tracing::info!("{}: {} models keep their roles as set (capabilities)", p.id, pinned);
                }
            }
            // A file older than 3 still has the OpenCode merge to do (`migrate`), which then writes the new version.
            if file.schema_version >= 3 {
                file.schema_version = CAPABILITIES_VERSION;
            }
        }
        // KAgent's router: a live port an older build saved is read as the placeholder (local-models.md section 13.5).
        for p in file.providers.values_mut().filter(|p| p.machine == Some(crate::config::Machine::Kagent)) {
            p.api.base_url = crate::router::UNREACHED.to_string();
            p.api_key.clear();
        }
        Ok(Self { path, file: RwLock::new(file), catalog, secrets: RwLock::new(None), routes: RwLock::new(None), rules: RwLock::new(None), local_router: RwLock::new(None), facts: Default::default() })
    }

    /// Version 3 (models.md section 15.1), once, after the keys are back in memory (the keyring is read after the load, and the
    /// keys of the old providers are compared). The file is copied to `providers.json.v2.bak` first (never over an older copy).
    /// The merged providers' keyring entries go with them. Answers what moved, for the settings to follow.
    pub fn migrate(&self) -> anyhow::Result<Migrated> {
        let mut file = self.file.write().unwrap();
        if file.schema_version >= SCHEMA_VERSION {
            return Ok(Migrated::default());
        }
        let backup = PathBuf::from(format!("{}.v2.bak", self.path.display()));
        if self.path.exists() && !backup.exists() {
            let bytes = std::fs::read(&self.path)?;
            write_atomic_0600(&backup, &bytes)?;
        }
        let done = migrate::opencode(&mut file);
        file.schema_version = SCHEMA_VERSION;
        drop(file);
        if let Some(sink) = self.secrets.read().unwrap().as_ref() {
            for id in &done.removed {
                sink.delete(id);
            }
        }
        for note in &done.notes {
            tracing::info!("{note}");
        }
        self.save()?;
        Ok(done)
    }

    /// Convenience: builtin catalog parsed from the file generated by
    /// scripts/import-zcode-providers.py (embedded at build time).
    pub fn builtin_catalog() -> anyhow::Result<BuiltinCatalog> {
        Ok(serde_json::from_str(include_str!("../../../config/providers.builtin.json"))?)
    }

    pub fn templates(&self) -> &[Template] {
        &self.catalog.templates
    }

    /// The kind of quota endpoint of provider `id` (its template's; usage.md section 15.1).
    pub fn quota_kind(&self, id: &str) -> Option<crate::usage::quota::QuotaKind> {
        crate::usage::quota::QuotaKind::of(&self.provider(id)?, &self.catalog.templates)
    }

    /// Route API keys to a keyring from now on (see `SecretSink`). Existing plain keys
    /// migrate on the next `save()`.
    pub fn set_secret_sink(&self, sink: std::sync::Arc<dyn SecretSink>) {
        *self.secrets.write().unwrap() = Some(sink);
    }

    /// Put a key loaded from the keyring back into memory (no save).
    pub fn restore_key(&self, id: &str, key: String) {
        if let Some(p) = self.file.write().unwrap().providers.get_mut(id) {
            p.api_key = key;
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let sink = self.secrets.read().unwrap().clone();
        let (bytes, path) = {
            let mut file = self.file.write().unwrap();
            if let Some(sink) = &sink {
                for (id, p) in file.providers.iter_mut() {
                    if p.api_key.is_empty() && p.api_key_ref.is_none() {
                        continue;
                    }
                    p.api_key_ref = Some(SECRET_SERVICE.into());
                    if p.api_key.is_empty() {
                        sink.delete(id);
                    } else {
                        sink.put(id, &p.api_key);
                    }
                }
                for (provider, list) in file.credentials.iter_mut() {
                    for c in list.iter_mut() {
                        if c.api_key.is_empty() && c.api_key_ref.is_none() {
                            continue;
                        }
                        let id = credentials::keyring_id(provider, &c.name);
                        c.api_key_ref = Some(SECRET_SERVICE.into());
                        if c.api_key.is_empty() {
                            sink.delete(&id);
                        } else {
                            sink.put(&id, &c.api_key);
                        }
                    }
                }
            }
            let mut on_disk = file.clone();
            for p in on_disk.providers.values_mut() {
                if p.api_key_ref.as_deref() == Some(SECRET_SERVICE) {
                    p.api_key.clear();
                }
            }
            for c in on_disk.credentials.values_mut().flatten() {
                if c.api_key_ref.as_deref() == Some(SECRET_SERVICE) {
                    c.api_key.clear();
                }
            }
            (serde_json::to_vec_pretty(&on_disk)?, self.path.clone())
        };
        write_atomic_0600(&path, &bytes)
    }

    pub fn providers(&self) -> ProvidersFile {
        self.file.read().unwrap().clone()
    }

    pub fn provider(&self, id: &str) -> Option<ProviderEntry> {
        self.file.read().unwrap().providers.get(id).cloned()
    }

    pub fn update(&self, id: &str, f: impl FnOnce(&mut ProviderEntry)) -> anyhow::Result<ProviderEntry> {
        let (before, out) = {
            let mut file = self.file.write().unwrap();
            let entry = file.providers.get_mut(id).ok_or_else(|| anyhow::anyhow!("unknown provider {id}"))?;
            let before = entry.clone();
            f(entry);
            entry.last_error.clear();
            (before, entry.clone())
        };
        self.save_or_undo(id, before, &out)?;
        Ok(out)
    }

    /// The keys of `PUT /api/providers/:id` (models.md section 4). Every check runs
    /// before anything is written: a refused patch leaves the file as it was, and so
    /// does one whose save fails (memory included).
    pub fn patch(&self, id: &str, patch: &ProviderPatch, named: &Named<'_>) -> Result<ProviderEntry, Refused> {
        let (before, out) = {
            let mut file = self.file.write().unwrap();
            let entry = file.providers.get_mut(id).ok_or(Refused::UnknownProvider)?;
            let next = patch::plan(&self.catalog, entry, patch, named)?;
            let before = std::mem::replace(entry, next);
            entry.last_error.clear();
            (before, entry.clone())
        };
        self.save_or_undo(id, before, &out).map_err(|e| Refused::NotSaved(format!("{e:#}")))?;
        Ok(out)
    }

    /// Save; when the file cannot be written, put the entry back as it was, so memory
    /// never holds what the API reported as not saved. A change made by someone else in
    /// the meantime (the entry is no longer `after`) is left alone.
    fn save_or_undo(&self, id: &str, before: ProviderEntry, after: &ProviderEntry) -> anyhow::Result<()> {
        let result = self.save();
        if result.is_err() {
            let mut file = self.file.write().unwrap();
            if let Some(entry) = file.providers.get_mut(id) {
                // `save` may have set the key's reference: compare without it.
                let unchanged = ProviderEntry { api_key_ref: after.api_key_ref.clone(), ..entry.clone() } == *after;
                if unchanged {
                    *entry = before;
                }
            }
        }
        result
    }

    pub fn set_error(&self, id: &str, error: &str) {
        if let Some(p) = self.file.write().unwrap().providers.get_mut(id) {
            p.last_error = error.to_string();
        }
    }

    /// Add a provider from a template; ids are `templateId`, `templateId-2`, ... The
    /// `custom` template has no address of its own: `name` and `base_url` are required,
    /// and `api_type` chooses the message format (models.md section 4).
    #[allow(clippy::too_many_arguments)]
    pub fn add_from_template(
        &self,
        template_id: &str,
        name: Option<String>,
        base_url: Option<String>,
        api_key: Option<String>,
        headers: std::collections::BTreeMap<String, String>,
        api_type: Option<ApiType>,
    ) -> anyhow::Result<ProviderEntry> {
        let tpl = self
            .catalog
            .templates
            .iter()
            .find(|t| t.id == template_id)
            .ok_or_else(|| anyhow::anyhow!("unknown template {template_id}"))?;
        if tpl.id == "custom" {
            if name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                anyhow::bail!("a custom provider needs a name");
            }
            if base_url.as_deref().is_none_or(|b| b.trim().is_empty()) {
                anyhow::bail!("a custom provider needs a base URL");
            }
        }
        if let Some(b) = base_url.as_deref().filter(|b| !b.trim().is_empty()) {
            patch::check_base_url(b).map_err(|e| anyhow::anyhow!(e))?;
        }
        let mut file = self.file.write().unwrap();
        let mut id = tpl.id.clone();
        let mut n = 2;
        while file.providers.contains_key(&id) {
            id = format!("{}-{n}", tpl.id);
            n += 1;
        }
        let mut api = tpl.api.clone();
        if let Some(base) = base_url.filter(|b| !b.is_empty()) {
            api.base_url = base;
        }
        if let Some(t) = api_type {
            api.api_type = t;
        }
        api.headers = headers;
        let models = tpl
            .models
            .iter()
            .chain(tpl.live_models.iter())
            .map(|m| {
                let mut row = ModelEntry {
                id: m.clone(),
                name: String::new(),
                // Live models are always on: they only show up in the voice picker.
                enabled: tpl.live_models.contains(m) || tpl.models.len() + tpl.live_models.len() < 5,
                roles: if tpl.live_models.contains(m) { vec!["live".into()] } else { vec!["chat".into()] },
                smart: true,
                config: ModelConfigPatch::default(),
                api_type: None,
                details: None,
                capabilities: Default::default(),
                roles_pinned: false, router_wrote: None,
                };
                // A template says its live models; where the id says otherwise the row is pinned as the template says.
                row.pin_if_differs();
                row
            })
            .collect();
        let entry = ProviderEntry {
            id: id.clone(),
            name: name.unwrap_or_else(|| tpl.name.clone()),
            template_id: tpl.id.clone(),
            enabled: true,
            api,
            api_key: api_key.unwrap_or_default(),
            api_key_ref: None,
            models,
            models_fetched_at: None,
            last_error: String::new(),
            caching: None,
            machine: None,
        };
        file.order.push(id.clone());
        file.providers.insert(id, entry.clone());
        drop(file);
        self.save()?;
        Ok(entry)
    }

    /// Delete a provider; if it held the chat model the caller clears the setting.
    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let mut file = self.file.write().unwrap();
        file.order.retain(|o| o != id);
        let removed = file.providers.remove(id).ok_or_else(|| anyhow::anyhow!("unknown provider {id}"))?;
        let credentials = file.credentials.remove(id).unwrap_or_default();
        drop(file);
        // Their keys leave the keyring with the provider.
        if let Some(sink) = self.secrets.read().unwrap().as_ref() {
            for c in credentials.iter().filter(|c| c.api_key_ref.as_deref() == Some(SECRET_SERVICE)) {
                sink.delete(&credentials::keyring_id(id, &c.name));
            }
        }
        // The keyring entry would otherwise outlive the provider.
        if removed.api_key_ref.as_deref() == Some(SECRET_SERVICE) {
            if let Some(sink) = self.secrets.read().unwrap().as_ref() {
                sink.delete(id);
            }
        }
        self.save()
    }

    pub fn set_order(&self, order: Vec<String>) -> anyhow::Result<()> {
        let mut file = self.file.write().unwrap();
        if order.iter().any(|o| !file.providers.contains_key(o)) {
            anyhow::bail!("order references an unknown provider");
        }
        let mut all: Vec<String> = file.order.clone();
        for id in &order {
            all.retain(|o| o != id);
        }
        file.order = order.into_iter().chain(all).collect();
        drop(file);
        self.save()
    }

    /// The config a model works with: `inherited` is what the built-in rules give it
    /// (an empty personal patch, smart on), `effective` what is sent (models.md
    /// section 2).
    pub fn configs(&self, provider: &ProviderEntry, model: &ModelEntry) -> (ModelConfig, ModelConfig) {
        let api = model.api_type.unwrap_or(provider.api.api_type);
        // What the provider's own list says sits between the rules and the owner's patch, for smart models (models.md section 14).
        // What the server itself said (a llama.cpp on this machine) comes after the list and before the owner's own values.
        let server = self.facts.get(&provider.id, &model.id).map(|f| f.patch()).unwrap_or_default();
        let at = |personal: &ModelConfigPatch, smart: bool| {
            let layered = match (&model.details, smart) {
                (Some(d), true) => d.patch(api).overlay(&server).overlay(personal),
                _ => server.overlay(personal),
            };
            resolve(&self.catalog, &model.id, api.as_str(), &provider.api.base_url, &provider.template_id, &layered, smart)
        };
        (at(&ModelConfigPatch::default(), true), at(&model.config, model.smart))
    }

    /// All enabled models of enabled providers with their resolved config, in `order` order.
    pub fn enabled_models(&self) -> Vec<(String, ModelEntry, ModelConfig)> {
        let file = self.file.read().unwrap();
        let mut out = Vec::new();
        for pid in &file.order {
            let Some(p) = file.providers.get(pid) else { continue };
            if !p.enabled {
                continue;
            }
            for m in &p.models {
                if !m.enabled {
                    continue;
                }
                out.push((pid.clone(), m.clone(), self.configs(p, m).1));
            }
        }
        out
    }
}

fn write_atomic_0600(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    Ok(kagent_core::atomic::write_with(path, data, kagent_core::atomic::Options::PRIVATE_SYNCED)?)
}
