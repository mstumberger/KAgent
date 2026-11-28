//! Memory search by meaning (memory.md section 9): the vectors of `vectors.rs`, made by the embedding model the owner chose in
//! Settings -> Memory (`memory.embeddingModel`, empty: none, the default), blended into `memory_search` and the search route.
//! The prompt's recall stays keywords only: a turn pays no latency for it.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;

use super::vectors::{IndexStatus, VectorIndex};
use super::{today, Memory, MemoryHub};

/// From this cosine on a memory is close in meaning to the query.
pub const MIN_COSINE: f32 = 0.45;
/// How many memories are embedded in one request.
const CHUNK: usize = 32;

/// Makes vectors with the model `model_ref` (`<providerId>::<modelId>`). The daemon's is over the providers.
#[async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, model_ref: &str, inputs: &[String]) -> anyhow::Result<Vec<Vec<f32>>>;
}

impl MemoryHub {
    /// The vectors of this hub (a file under the daemon's data folder; none: in memory).
    pub fn with_vectors(mut self, index: VectorIndex) -> Self {
        self.vectors = Arc::new(index);
        self
    }

    pub fn set_embedder(&self, embedder: Arc<dyn Embedder>) {
        let _ = self.embedder.set(embedder);
    }

    /// The embedding model in use, or empty.
    pub fn embedding_model(&self) -> String {
        self.section().embedding_model
    }

    pub fn index_status(&self) -> IndexStatus {
        let all = self.topics();
        self.vectors.status(&all, &self.embedding_model())
    }

    fn topics(&self) -> Vec<Memory> {
        let today = today();
        self.all().into_iter().filter(|m| !m.is_core() && !m.superseded(today)).collect()
    }

    /// Make the vectors that are missing or stale for the model in use. A change of model makes every vector stale, and they
    /// are made again here; a failure leaves what is stale as it is and is returned.
    pub async fn sync_vectors(&self) -> anyhow::Result<usize> {
        let model = self.embedding_model();
        let Some(embedder) = self.embedder.get().filter(|_| !model.is_empty()) else { return Ok(0) };
        let all = self.topics();
        self.vectors.keep_only(&all.iter().map(|m| m.name.clone()).collect::<HashSet<_>>());
        let mut made = 0;
        for chunk in self.vectors.needing(&all, &model).chunks(CHUNK) {
            let texts: Vec<String> = chunk.iter().map(|(_, text, _)| text.clone()).collect();
            let vectors = embedder.embed(&model, &texts).await?;
            // The model may have been changed while this ran: what it made is of the model it was asked for, and is stored as such.
            for ((name, _, hash), vector) in chunk.iter().zip(vectors) {
                self.vectors.put(name, &model, hash, vector);
                made += 1;
            }
        }
        Ok(made)
    }

    /// `sync_vectors` without waiting: after a change of the model, a save, and at the start.
    pub fn sync_in_background(&self) {
        if self.embedding_model().is_empty() || self.embedder.get().is_none() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let hub = self.clone();
        runtime.spawn(async move {
            match hub.sync_vectors().await {
                Ok(0) => {}
                Ok(n) => tracing::info!("memory: {n} vectors made with {}", hub.embedding_model()),
                Err(e) => tracing::warn!("memory vectors: {e:#}"),
            }
        });
    }

    /// `search`, and after the keyword hits the memories close in meaning to the query (an embedding model is chosen and has
    /// vectors). An embedding that fails is logged and the keyword hits stand.
    pub async fn search_semantic(&self, query: &str, limit: usize) -> Vec<Memory> {
        let mut hits = self.search(query, limit);
        let model = self.embedding_model();
        let Some(embedder) = self.embedder.get().filter(|_| !model.is_empty() && hits.len() < limit) else { return hits };
        let query_vector = match embedder.embed(&model, &[query.to_string()]).await {
            Ok(mut v) if v.len() == 1 => v.remove(0),
            Ok(_) => return hits,
            Err(e) => {
                tracing::warn!("memory search by meaning: {e:#}");
                return hits;
            }
        };
        let mut close: Vec<(String, f32)> = self.vectors.scores(&model, &query_vector).into_iter().filter(|(_, s)| *s >= MIN_COSINE).collect();
        close.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let current = self.topics();
        for (name, _) in close {
            if hits.len() >= limit {
                break;
            }
            if let Some(m) = current.iter().find(|m| m.name == name).filter(|m| !hits.iter().any(|h| h.name == m.name)) {
                hits.push(m.clone());
            }
        }
        hits
    }
}
