//! Reading what a llama.cpp server on this machine says about itself (local-models.md section 13D.2).

use super::ProvidersClient;

impl ProvidersClient {
    /// Ask a server on this machine for its window after a request to it (local-models.md section 13D.2): the daemon turns this on.
    pub fn with_server_facts(mut self) -> Self {
        self.server_facts = true;
        self
    }

    /// Read `/props` of the server the request went to, when that is due; what it says is kept for the model's config. Never fails the turn.
    /// Answers whether something new was read.
    pub(super) async fn learn(&self, resolved_id: (&str, &str), base: &str, key: &str) -> bool {
        let (provider, model) = resolved_id;
        if !self.server_facts || !self.store.facts.due(provider, model) {
            return false;
        }
        let facts = crate::server_facts::read(&self.http, base, key, model).await;
        let learned = facts.is_some();
        self.store.facts.put(provider, model, facts);
        learned
    }
}
