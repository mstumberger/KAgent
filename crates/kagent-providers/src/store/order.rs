//! Deleting a provider, the order of the providers and the enabled models with their configs (moved from store.rs).

use super::*;
use super::credentials;

impl ProviderStore {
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
