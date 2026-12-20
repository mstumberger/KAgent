//! The client's side of KAgent's llama.cpp router (local-models.md section 13.5): the "loading" line while an answer has not started,
//! and what a router's failed answer means: asked once more (reached again first: a crashed router answers at a new address), "not in
//! the library", or a plain refusal.

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use kagent_core::model::ModelDelta;

use super::{util, ProvidersClient};
use crate::router::{Failure, InFlight};
use crate::store::ResolvedModel;

/// A request's state with the router: its flight (in flight until the request ends), whether it was asked once more, and where its
/// status lines and the owner's Stop come from.
pub(super) struct RouterTurn {
    pub flight: Option<InFlight>,
    pub retried: bool,
    pub deltas: mpsc::UnboundedSender<ModelDelta>,
    pub cancel: CancellationToken,
}

/// What to do after a router's failed answer.
pub(super) enum Next {
    /// Send the request again: the router was reached again.
    Again,
    /// Not one of the router's own answers: the general handling goes on.
    General,
}

impl ProvidersClient {
    /// While a router's answer has not started: "loading <model>" once its `GET /models` says the model is not loaded. Never ends.
    pub(super) async fn watch_loading(&self, router: bool, resolved: &ResolvedModel, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        if !router {
            return std::future::pending().await;
        }
        let d = deltas.clone();
        let (base, key, model) = (resolved.provider.api.base_url.clone(), resolved.provider.api_key.clone(), resolved.model.id.clone());
        crate::router::watch_loading(self.http.clone(), base, key, model, move |line| {
            let _ = d.send(ModelDelta::Status(line));
        })
        .await
    }

    /// Before a request to the router is sent again: the router may have been started again meanwhile (a crash), so its address and
    /// key are reached again. The old flight ends first: a restart past its bound must not wait for this request while it waits at the
    /// gate.
    pub(super) async fn reach_again(&self, resolved: &mut ResolvedModel, turn: &mut RouterTurn) -> anyhow::Result<()> {
        turn.flight = None;
        turn.flight = tokio::select! {
            r = self.store.reach(resolved) => r?,
            _ = turn.cancel.cancelled() => anyhow::bail!("cancelled"),
        };
        crate::router::ensure_reached(&resolved.provider)
    }

    /// A failed answer of the router: a model process that was not ready is asked once more, after a pause and at the address the
    /// router answers now; the router's own unknown-model answer is "not in the library"; any other 404 says the address answered 404.
    pub(super) async fn after_router_failure(&self, resolved: &mut ResolvedModel, turn: &mut RouterTurn, status: reqwest::StatusCode, detail: &str) -> anyhow::Result<Next> {
        match crate::router::classify(status.as_u16(), detail) {
            Failure::RetryOnce if !turn.retried => {
                turn.retried = true;
                tracing::warn!(%status, "the local model was not ready, asking again: {}", util::short(detail));
                let _ = turn.deltas.send(ModelDelta::Status("the local model was not ready: asking again".into()));
                tokio::select! {
                    _ = tokio::time::sleep(crate::router::RETRY_PAUSE) => {}
                    _ = turn.cancel.cancelled() => anyhow::bail!("cancelled"),
                }
                self.reach_again(resolved, turn).await?;
                Ok(Next::Again)
            }
            Failure::RetryOnce => anyhow::bail!("provider error {status}: {}", util::short(detail)),
            Failure::Unknown => anyhow::bail!("{} is not in the library of {} (HTTP {})", resolved.model.id, resolved.provider.name, status.as_u16()),
            Failure::Other if status.as_u16() == 404 => anyhow::bail!("{}: the address answered 404: {}", resolved.provider.name, util::short(detail)),
            Failure::Other => Ok(Next::General),
        }
    }
}
