//! KAgent's own llama.cpp router on the store (local-models.md section 13.5): the daemon's hook, and the provider the daemon makes.

use std::sync::Arc;

use super::ProviderStore;
use crate::config::{Machine, ModelConfigPatch, ModelEntry, ProviderEntry};
use crate::local::ROUTER_TEMPLATE;
use crate::router::{InFlight, LocalRouter, UNREACHED};

/// The name of KAgent's own router provider.
pub const KAGENT_ROUTER_NAME: &str = "Local (llama.cpp)";

/// A row of KAgent's router provider: a preset's id, its roles and context.
pub struct RouterModel {
    pub id: String,
    pub roles: Vec<String>,
    pub context: u64,
}

impl ProviderStore {
    /// The daemon starts and reaches its router through this (set once at startup).
    pub fn set_local_router(&self, hook: Arc<dyn LocalRouter>) {
        *self.local_router.write().unwrap() = Some(hook);
    }

    pub fn local_router(&self) -> Option<Arc<dyn LocalRouter>> {
        self.local_router.read().unwrap().clone()
    }

    /// Before a request to a resolved model: KAgent's router is started when needed and the model gets its live address and key for
    /// this request; the answer holds it in flight. Every caller that turns a model into an address calls this (local-models.md 13.5).
    pub async fn reach(&self, resolved: &mut super::ResolvedModel) -> anyhow::Result<Option<InFlight>> {
        crate::router::reach_entry(self, &mut resolved.provider).await
    }

    /// The same for a provider's own calls (its model list).
    pub async fn reach_provider(&self, provider: &mut ProviderEntry) -> anyhow::Result<Option<InFlight>> {
        crate::router::reach_entry(self, provider).await
    }

    /// KAgent's own router provider, if it was made.
    pub fn kagent_router(&self) -> Option<ProviderEntry> {
        let file = self.file.read().unwrap();
        file.order.iter().filter_map(|id| file.providers.get(id)).find(|p| p.machine == Some(Machine::Kagent)).cloned()
    }

    /// Make or update KAgent's router provider: id `local` (or `local-2` ... when the owner has one of that id), the placeholder address
    /// (never a live port), no key stored; a new preset adds a row (on), a row whose preset is gone is switched off, never deleted.
    pub fn put_kagent_router(&self, models: &[RouterModel]) -> anyhow::Result<ProviderEntry> {
        let id = match self.kagent_router() {
            Some(p) => p.id,
            None => {
                let api = self.catalog.templates.iter().find(|t| t.id == ROUTER_TEMPLATE).map(|t| t.api.clone()).ok_or_else(|| anyhow::anyhow!("unknown template {ROUTER_TEMPLATE}"))?;
                let mut file = self.file.write().unwrap();
                let mut id = "local".to_string();
                let mut n = 2;
                while file.providers.contains_key(&id) {
                    id = format!("local-{n}");
                    n += 1;
                }
                let entry = ProviderEntry { id: id.clone(), name: KAGENT_ROUTER_NAME.into(), template_id: ROUTER_TEMPLATE.into(), enabled: true, api, api_key: String::new(), api_key_ref: None, models: Vec::new(), models_fetched_at: None, last_error: String::new(), caching: None, machine: Some(Machine::Kagent) };
                file.order.push(id.clone());
                file.providers.insert(id.clone(), entry);
                id
            }
        };
        self.update(&id, |p| {
            p.api.base_url = UNREACHED.to_string();
            p.api_key.clear();
            for row in p.models.iter_mut() {
                if !models.iter().any(|m| m.id == row.id) {
                    row.enabled = false;
                }
            }
            for m in models {
                match p.models.iter_mut().find(|r| r.id == m.id) {
                    Some(row) => {
                        row.enabled = true;
                        row.config.context_window = Some(m.context);
                        // The router takes a JSON schema (local-models.md section 13C.1); an owner's value on the row wins.
                        row.config.supports_json_schema.get_or_insert(true);
                        // A row reads images only with its projector (the `vision` role); the vision model's picker lists such rows.
                        row.config.supports_image.get_or_insert(m.roles.iter().any(|r| r == "vision"));
                    }
                    None => p.models.push(ModelEntry {
                        id: m.id.clone(),
                        name: m.id.clone(),
                        enabled: true,
                        roles: m.roles.clone(),
                        smart: true,
                        config: ModelConfigPatch { context_window: Some(m.context), supports_json_schema: Some(true), supports_image: Some(m.roles.iter().any(|r| r == "vision")), ..Default::default() },
                        api_type: None,
                        details: None,
                        capabilities: Default::default(),
                        roles_pinned: true,
                    }),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &std::path::Path) -> ProviderStore {
        ProviderStore::load(dir.join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap()
    }

    #[test]
    fn the_router_provider_is_made_once_keeps_no_key_and_switches_off_a_row_whose_preset_left() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        let rows = |ids: &[&str]| ids.iter().map(|i| RouterModel { id: i.to_string(), roles: vec!["chat".into()], context: 8192 }).collect::<Vec<_>>();
        let p = s.put_kagent_router(&rows(&["a", "b"])).unwrap();
        assert_eq!((p.id.as_str(), p.template_id.as_str(), p.machine, p.api_key.as_str(), p.name.as_str()), ("local", "llama-router", Some(Machine::Kagent), "", KAGENT_ROUTER_NAME));
        assert!(crate::local::is_local(&p) && crate::local::is_router(&p));
        let again = s.put_kagent_router(&rows(&["b", "c"])).unwrap();
        assert_eq!(again.id, p.id, "one provider");
        assert_eq!(again.api.base_url, "http://127.0.0.1:0/v1", "a live port is never saved");
        let state: Vec<(String, bool)> = again.models.iter().map(|m| (m.id.clone(), m.enabled)).collect();
        assert_eq!(state, vec![("a".into(), false), ("b".into(), true), ("c".into(), true)]);
        assert!(again.models.iter().all(|m| m.config.supports_json_schema == Some(true)), "the router takes a JSON schema");
        let eyes = s.put_kagent_router(&[RouterModel { id: "eyes".into(), roles: vec!["chat".into(), "vision".into()], context: 8192 }]).unwrap();
        let image = |p: &ProviderEntry, id: &str| p.models.iter().find(|m| m.id == id).unwrap().config.supports_image;
        assert_eq!((image(&eyes, "eyes"), image(&eyes, "b")), (Some(true), Some(false)), "only a row with its projector reads images");
        s.put_kagent_router(&rows(&["b", "c"])).unwrap();
        s.update(&p.id, |p| p.models[1].config.supports_json_schema = Some(false)).unwrap();
        let owner = s.put_kagent_router(&rows(&["b", "c"])).unwrap();
        assert_eq!(owner.models[1].config.supports_json_schema, Some(false), "the owner's value on the row wins");
        let on_disk = std::fs::read_to_string(dir.path().join("providers.json")).unwrap();
        assert!(on_disk.contains("\"machine\": \"kagent\""), "{on_disk}");
    }

    #[test]
    fn only_the_owner_ticks_own_machine_on_a_router_and_nobody_marks_or_unmarks_kagents_own() {
        use crate::store::{ProviderPatch, Refused};
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        let patch = |v: serde_json::Value| serde_json::from_value::<ProviderPatch>(v).unwrap();
        let remote = s.add_from_template("llama-router", Some("Box".into()), Some("https://box.example.net/v1".into()), None, Default::default(), None).unwrap();
        assert!(!crate::local::is_local(&remote), "a router at a public address is not local until the owner says so");
        let own = s.patch(&remote.id, &patch(serde_json::json!({"machine": "own"})), &[]).unwrap();
        assert!(own.machine == Some(Machine::Own) && crate::local::is_local(&own));
        // Another port of the same host keeps the tick; another host clears it, unless the same patch ticks it again.
        let moved = s.patch(&remote.id, &patch(serde_json::json!({"baseUrl": "https://BOX.example.net:8443/v1"})), &[]).unwrap();
        assert_eq!(moved.machine, Some(Machine::Own));
        let elsewhere = s.patch(&remote.id, &patch(serde_json::json!({"baseUrl": "http://192.168.1.77:9932/v1"})), &[]).unwrap();
        assert!(elsewhere.machine.is_none() && !crate::local::is_local(&elsewhere), "another host is not the machine the owner ticked");
        let again = s.patch(&remote.id, &patch(serde_json::json!({"baseUrl": "http://192.168.1.20:9931/v1", "machine": "own"})), &[]).unwrap();
        assert_eq!(again.machine, Some(Machine::Own));
        let cleared = s.patch(&remote.id, &patch(serde_json::json!({"machine": null})), &[]).unwrap();
        assert!(cleared.machine.is_none() && !crate::local::is_local(&cleared));
        let refused = |r: Result<ProviderEntry, Refused>| matches!(r, Err(Refused::Invalid(m)) if m.starts_with("machine:"));
        assert!(refused(s.patch(&remote.id, &patch(serde_json::json!({"machine": "kagent"})), &[])), "only the daemon marks its own router");
        let mine = s.put_kagent_router(&[]).unwrap();
        assert!(refused(s.patch(&mine.id, &patch(serde_json::json!({"machine": null})), &[])), "KAgent's own stays KAgent's");
        let ollama = s.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
        assert!(refused(s.patch(&ollama.id, &patch(serde_json::json!({"machine": "own"})), &[])), "the tick is for a llama.cpp router");
        assert_eq!(s.provider(&mine.id).unwrap().machine, Some(Machine::Kagent));
    }

    #[test]
    fn kagents_own_router_takes_no_address_key_or_headers_from_a_patch() {
        use crate::store::{ProviderPatch, Refused};
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        let patch = |v: serde_json::Value| serde_json::from_value::<ProviderPatch>(v).unwrap();
        let mine = s.put_kagent_router(&[]).unwrap();
        for (body, field) in [(serde_json::json!({"baseUrl": "http://127.0.0.1:9999/v1"}), "baseUrl"), (serde_json::json!({"apiKey": "sk-x"}), "apiKey"), (serde_json::json!({"headers": {"x-a": "b"}}), "headers")] {
            let r = s.patch(&mine.id, &patch(body), &[]);
            assert!(matches!(&r, Err(Refused::Invalid(m)) if m.starts_with(&format!("{field}: KAgent's own router"))), "{field}: {r:?}");
        }
        // The same values again, and a name, are fine: a form that sends every field does not fail.
        let same = serde_json::json!({"baseUrl": mine.api.base_url, "apiKey": "", "headers": {}, "name": "Mine"});
        assert_eq!(s.patch(&mine.id, &patch(same), &[]).unwrap().name, "Mine");
        assert_eq!(s.provider(&mine.id).unwrap().api.base_url, "http://127.0.0.1:0/v1");
    }
}
