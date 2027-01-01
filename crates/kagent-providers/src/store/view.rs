//! How a provider is shown by the API (models.md section 4): the key masked, every model with its inherited and effective config and its capabilities.

use super::*;

impl ProviderStore {
    /// One provider as the API shows it: the key masked, and every model with its
    /// `inherited` and `effective` config (models.md section 4).
    pub fn view(&self, p: &ProviderEntry) -> serde_json::Value {
        let models: Vec<serde_json::Value> = p
            .models
            .iter()
            .map(|m| {
                let (inherited, effective) = self.configs(p, m);
                let (eff, from_in, from_out) = m.effective_capabilities();
                serde_json::json!({
                    "id": m.id,
                    "name": m.name,
                    "enabled": m.enabled,
                    "roles": m.roles,
                    "rolesPinned": m.roles_pinned,
                    "capabilities": m.capabilities,
                    "effectiveCapabilities": eff,
                    // What the capabilities would be with nothing the owner set: the dialog shows an override against it.
                    "inheritedCapabilities": ModelEntry { capabilities: Default::default(), ..m.clone() }.effective_capabilities().0,
                    "capabilitiesFrom": {"input": from_in, "output": from_out},
                    "smart": m.smart,
                    "tags": crate::tags::shown(p, m, &effective),
                    "listedTags": m.tags.listed,
                    "autoTags": crate::tags::automatic(p, m, &effective),
                    "ownTags": m.tags.own,
                    "hiddenTags": m.tags.hidden,
                    "details": m.details,
                    "locked": m.details.as_ref().is_some_and(|d| d.locked()),
                    "apiType": m.api_type,
                    "effectiveApiType": m.api_type.unwrap_or(p.api.api_type),
                    "config": m.config,
                    "inherited": inherited,
                    "effective": effective,
                    // The price of the model's tokens in use (spend.md section 1): `{price, source}`, `{local: true}` or null.
                    "tokenPrice": self.price_view(p, m),
                })
            })
            .collect();
        serde_json::json!({
            "id": p.id,
            "name": p.name,
            "templateId": p.template_id,
            "enabled": p.enabled,
            "local": crate::local::is_local(p),
            "machine": p.machine,
            "router": crate::local::is_router(p),
            "api": p.api,
            "apiKeyMasked": mask_key(&p.api_key),
            "hasKey": !p.api_key.is_empty(),
            "credentials": self.credentials(&p.id),
            "models": models,
            "modelsFetchedAt": p.models_fetched_at,
            "lastError": p.last_error,
        })
    }

    /// Every provider, in `order` (keys included: for the daemon, never for an answer as it is).
    pub fn entries(&self) -> Vec<crate::config::ProviderEntry> {
        let file = self.file.read().unwrap();
        file.order.iter().filter_map(|id| file.providers.get(id)).cloned().collect()
    }

    /// Every provider as the API shows it, in `order`.
    pub fn masked(&self) -> Vec<serde_json::Value> {
        let file = self.file.read().unwrap();
        file.order.iter().filter_map(|id| file.providers.get(id)).map(|p| self.view(p)).collect()
    }
}
