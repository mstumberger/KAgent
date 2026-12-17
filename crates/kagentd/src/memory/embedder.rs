//! The daemon's `Embedder`: the embeddings client of `kagent-providers` over the provider of a model reference.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_providers::ProviderStore;

use super::Embedder;

pub struct ProviderEmbedder {
    providers: Arc<ProviderStore>,
    http: reqwest::Client,
}

impl ProviderEmbedder {
    pub fn new(providers: Arc<ProviderStore>) -> Self {
        Self { providers, http: reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).connect_timeout(std::time::Duration::from_secs(10)).build().expect("reqwest client") }
    }

    /// Over `http` (the tests: a client that resolves the fake remote provider's name to loopback).
    #[cfg(test)]
    pub fn with_http(providers: Arc<ProviderStore>, http: reqwest::Client) -> Self {
        Self { providers, http }
    }
}

#[async_trait]
impl Embedder for ProviderEmbedder {
    async fn embed(&self, model_ref: &str, inputs: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let resolved = self.providers.resolve(model_ref)?;
        anyhow::ensure!(resolved.model.enabled, "model '{model_ref}' is switched off");
        // An embedding of a project is under its rule (routes.md section 12.5): a memory search inside a project's turn carries the
        // turn's project, the vector of a memory carries the memory's (memory.md section 12.2).
        if let Some(why) = kagent_core::model::current_project().and_then(|p| self.providers.refusal_of(&p, &resolved)) {
            anyhow::bail!(why);
        }
        kagent_providers::embeddings::embed(&self.http, &resolved.provider, &resolved.model.id, inputs).await
    }
}
