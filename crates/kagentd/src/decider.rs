//! The daemon's way to a decision model (decision.md section 3): what a request to any other model is checked for, in the same order as
//! the memory embedder's, then the call of `kagent_providers::decide`, counted by the usage module. Every error is only that: a caller
//! takes its own documented fallback and never reads one as an answer.

use std::sync::Arc;

use kagent_core::protocol::Usage;
use kagent_providers::decide::{DecisionAnswers, DecisionRequest};
use kagent_providers::usage::UsageSink;
use kagent_providers::ProviderStore;

pub struct Decider {
    providers: Arc<ProviderStore>,
    usage: Arc<dyn UsageSink>,
    http: reqwest::Client,
}

impl Decider {
    /// Its client follows no redirect: the state would go to an address no rule was asked about.
    pub fn new(providers: Arc<ProviderStore>, usage: Arc<dyn UsageSink>) -> Self {
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().expect("reqwest client");
        Self { providers, usage, http }
    }

    /// Over `http` (the tests: a client that resolves the fake remote provider's name to loopback).
    #[cfg(test)]
    pub fn with_http(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    pub async fn decide(&self, model_ref: &str, request: &DecisionRequest) -> anyhow::Result<DecisionAnswers> {
        let mut resolved = self.providers.decision_model(model_ref)?;
        // A bad request does not start the router.
        request.check()?;
        // What is asked inside a project's turn is under its rule (routes.md section 12.5).
        if let Some(why) = kagent_core::model::current_project().and_then(|p| self.providers.refusal_of(&p, &resolved)) {
            anyhow::bail!(why);
        }
        // KAgent's router: its live address and key for this request (local-models.md section 13.5).
        let _flight = self.providers.reach(&mut resolved).await?;
        let got = kagent_providers::decide::decide(&self.http, &resolved.provider, &resolved.model.id, request).await?;
        let usage = Usage { input_tokens: got.input_tokens, ..Default::default() };
        self.usage.counted(&resolved.account(), &resolved.model.id, kagent_core::model::current_source(), &usage);
        Ok(got)
    }
}

#[cfg(test)]
mod tests;
