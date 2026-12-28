//! Resolving a model ref: a plain one, one that names a credential, a route (routes.md section 2), and whether a text turn may use it.

use super::{split_account, split_ref, ProviderStore, ResolvedModel, FREE_LOCKED};

impl ProviderStore {
    /// Resolve `"<providerId>::<modelId>"` into provider + model + full config. The provider part may name a credential
    /// (`gemini#work::<model>`, routes.md section 4); a route ref (`route::<name>`) answers for its first entry that resolves.
    pub fn resolve(&self, model_ref: &str) -> anyhow::Result<ResolvedModel> {
        if let Some(entries) = self.route_entries(model_ref)? {
            let mut first = None;
            for r in &entries {
                match self.resolve_one(r) {
                    Ok(found) => return Ok(found),
                    Err(e) => {
                        first.get_or_insert(e);
                    }
                }
            }
            return Err(first.unwrap_or_else(|| anyhow::anyhow!("the route in '{model_ref}' has no entry")));
        }
        self.resolve_one(model_ref)
    }

    /// Whether a model ref is served by a local chat completions server: a provider on this machine or KAgent's own llama.cpp router, speaking chat
    /// completions (local-models.md section 13E.2b). A ref that does not resolve is not local.
    pub fn is_local_chat(&self, model_ref: &str) -> bool {
        self.resolve(model_ref).is_ok_and(|r| r.api_type() == crate::config::ApiType::OpenaiChatCompletions && (crate::local::is_router(&r.provider) || crate::local::is_this_machine(&r.provider.api.base_url)))
    }

    fn resolve_one(&self, model_ref: &str) -> anyhow::Result<ResolvedModel> {
        let (part, mid) = split_ref(model_ref).ok_or_else(|| {
            anyhow::anyhow!("model reference must be <providerId>::<modelId>, got '{model_ref}'")
        })?;
        let (pid, credential) = split_account(part);
        let file = self.file.read().unwrap();
        let provider = file
            .providers
            .get(pid)
            .ok_or_else(|| anyhow::anyhow!("unknown provider '{pid}' in '{model_ref}'"))?;
        let model = provider
            .models
            .iter()
            .find(|m| m.id == mid)
            .ok_or_else(|| anyhow::anyhow!("provider '{pid}' has no model '{mid}'"))?;
        let config = self.configs(provider, model).1;
        let mut provider = provider.clone();
        if let Some(name) = credential {
            let held = file.credentials.get(pid).and_then(|l| l.iter().find(|c| c.name == name)).ok_or_else(|| anyhow::anyhow!("provider '{pid}' has no credential '{name}'"))?;
            provider.api_key = held.api_key.clone();
        }
        Ok(ResolvedModel { provider, model: model.clone(), config, credential: credential.map(str::to_string) })
    }

    /// The decision model a reference names (decision.md sections 3 and 5): it resolves, its provider and the model are enabled, and it is a
    /// decision model KAgent can ask. A route is for text turns and is none.
    pub fn decision_model(&self, model_ref: &str) -> anyhow::Result<ResolvedModel> {
        let none = || anyhow::anyhow!("{model_ref} is not a decision model");
        if self.route_entries(model_ref)?.is_some() {
            return Err(none());
        }
        let r = self.resolve_one(model_ref)?;
        anyhow::ensure!(r.provider.enabled, "provider '{}' is disabled", r.provider.id);
        anyhow::ensure!(r.model.enabled, "model '{model_ref}' is switched off");
        if r.model.decides() { Ok(r) } else { Err(none()) }
    }

    /// The model a text turn may use: it exists, is enabled, has role `chat`, and its
    /// provider is enabled (models.md section 2). `None` for anything else. A route: its first entry that can.
    pub fn usable(&self, model_ref: &str) -> Option<ResolvedModel> {
        if let Ok(Some(entries)) = self.route_entries(model_ref) {
            return entries.iter().find_map(|r| self.usable_one(r));
        }
        self.usable_one(model_ref)
    }

    fn usable_one(&self, model_ref: &str) -> Option<ResolvedModel> {
        let r = self.resolve_one(model_ref).ok()?;
        (r.provider.enabled && r.model.enabled && r.model.answers_chat() && !r.locked()).then_some(r)
    }

    /// Why `model_ref` cannot answer a text turn, or `None` when it can (it agrees with
    /// `usable`): "unknown model", "provider switched off", "model switched off" or
    /// "not a chat model" (picker.md section 3).
    pub fn unusable(&self, model_ref: &str) -> Option<&'static str> {
        match self.route_entries(model_ref) {
            Ok(Some(entries)) => return if entries.iter().any(|r| self.usable_one(r).is_some()) { None } else { Some("no entry of the route can answer") },
            Err(_) => return Some("unknown model"),
            Ok(None) => {}
        }
        let Ok(r) = self.resolve_one(model_ref) else { return Some("unknown model") };
        if !r.provider.enabled {
            Some("provider switched off")
        } else if !r.model.enabled {
            Some("model switched off")
        } else if !r.model.answers_chat() {
            Some("not a chat model")
        } else if r.locked() {
            Some(FREE_LOCKED)
        } else {
            None
        }
    }
}
