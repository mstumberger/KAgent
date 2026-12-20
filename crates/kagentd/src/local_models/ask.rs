//! One request of the daemon's own callers (screen watch, the markets reader) to a model of KAgent's router, through the provider layer
//! (local-models.md section 13C): `ProvidersClient` reaches the router (it is started when needed, the request is in flight while it
//! runs), and the router's client rules apply (the wait for a load, the one retry). The answer's text is data for the caller to parse.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::model::{ModelClient, ModelRequest};
use kagent_providers::ProviderStore;
use tokio_util::sync::CancellationToken;

/// A sleeping or unloaded model loads first (25 to 40 s observed, 69 s once): the whole request may take this long.
pub const LIMIT: Duration = Duration::from_secs(240);

/// The answer's text, or the reason in words.
pub async fn ask_router(providers: &Arc<ProviderStore>, request: ModelRequest) -> Result<String, String> {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let client = kagent_providers::ProvidersClient::new(providers.clone());
    let model = request.model_ref.clone();
    match tokio::time::timeout(LIMIT, client.complete(request, tx, CancellationToken::new())).await {
        Ok(Ok(answer)) => Ok(answer.text),
        Ok(Err(e)) => Err(format!("{e:#}")),
        Err(_) => Err(format!("{model} did not answer within {} s", LIMIT.as_secs())),
    }
}
