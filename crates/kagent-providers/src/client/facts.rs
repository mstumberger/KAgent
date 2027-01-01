//! Reading what a llama.cpp server on this machine says about itself (local-models.md section 13E.2).

use super::ProvidersClient;
use crate::config::{ApiType, Machine};

impl ProvidersClient {
    /// Ask a server on this machine for its window after a request to it (local-models.md section 13E.2): the daemon turns this on.
    pub fn with_server_facts(mut self) -> Self {
        self.server_facts = true;
        self
    }

    /// A full window (the server's own error) shows it runs with another window than the one it said: what was read is dropped, so the
    /// next `learn` (the 400 itself, then the retry after compaction) asks the server again.
    pub(super) fn forget_facts(&self, resolved_id: (&str, &str)) {
        self.store.facts.forget(resolved_id.0, resolved_id.1);
    }

    /// The window of `model_ref` when it is known (resources.md section 1): the owner's `contextWindow`, else the server's own
    /// word, else what a router on this machine lists for a model it has not loaded yet. Reading that list loads nothing.
    pub(super) async fn window_of(&self, model_ref: &str) -> Option<usize> {
        let resolved = self.store.resolve(model_ref).ok()?;
        let (provider, model) = (resolved.provider.id.as_str(), resolved.model.id.as_str());
        let said = || self.store.facts.get(provider, model)?.n_ctx;
        if let Some(window) = resolved.model.config.context_window.or_else(said) {
            return (window > 0).then_some(window as usize);
        }
        // KAgent's own router has its presets' windows on its rows, and its address here is no address.
        let listable = self.server_facts && resolved.provider.enabled && resolved.provider.machine != Some(Machine::Kagent) && resolved.api_type() == ApiType::OpenaiChatCompletions;
        if listable && self.store.facts.presets_due(provider) && crate::router::ensure_reached(&resolved.provider).is_ok() {
            let windows = crate::server_facts::read_preset_windows(&resolved.provider.api.base_url, &resolved.provider.api_key).await;
            self.store.facts.put_presets(provider, windows);
        }
        self.store.facts.preset(provider, model).map(|w| w as usize)
    }

    /// Read `/props` of the server the request went to, when that is due; what it says is kept for the model's config. Never fails the turn.
    /// Answers whether something new was read.
    pub(super) async fn learn(&self, resolved_id: (&str, &str), base: &str, key: &str) -> bool {
        let (provider, model) = resolved_id;
        if !self.server_facts || !self.store.facts.due(provider, model) {
            return false;
        }
        let facts = crate::server_facts::read(base, key, model).await;
        let learned = facts.is_some();
        self.store.facts.put(provider, model, facts);
        learned
    }

    /// The servers the daemon reads at start, as `<providerId>::<modelId>`: one model per enabled provider that speaks chat completions, is
    /// not a router and has an address `server_facts::is_readable` accepts (local-models.md section 13E.2a). Nothing is sent here.
    pub fn start_targets(&self) -> Vec<String> {
        let file = self.store.providers();
        file.order
            .iter()
            .filter_map(|id| file.providers.get(id))
            .chain(file.providers.values().filter(|p| !file.order.contains(&p.id)))
            .filter(|p| p.enabled && !crate::local::is_router(p) && p.api.api_type == ApiType::OpenaiChatCompletions && crate::server_facts::is_readable(&p.api.base_url))
            .filter_map(|p| p.models.iter().find(|m| m.enabled && m.api_type.unwrap_or(p.api.api_type) == ApiType::OpenaiChatCompletions).map(|m| format!("{}::{}", p.id, m.id)))
            .collect()
    }

    /// Read the facts of the servers on this machine once, when the daemon starts (local-models.md section 13E.2a). One GET per server through
    /// `server_facts::read_bare` (`GET /props`, no model name); a server that is down leaves the default rule and is read on first use. Never fails.
    pub async fn read_facts_at_start(&self) {
        if !self.server_facts {
            return;
        }
        for target in self.start_targets() {
            let Ok(resolved) = self.store.resolve(&target) else { continue };
            if crate::router::ensure_reached(&resolved.provider).is_err() {
                continue;
            }
            let (provider, model) = (resolved.provider.id.as_str(), resolved.model.id.as_str());
            // A failed read is not recorded (`learn` would hold the next one back for a minute): a server that is not up yet is read on first use.
            // No model is named: a router cannot be made to load one. Only an answer that carries a window is kept (a router's own answer says 0).
            if let Some(facts) = crate::server_facts::read_bare(&resolved.provider.api.base_url, &resolved.provider.api_key).await.filter(|f| f.n_ctx.is_some()) {
                self.store.facts.put(provider, model, Some(facts));
            }
        }
    }
}
