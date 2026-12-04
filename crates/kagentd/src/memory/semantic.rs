//! Memory search by meaning (memory.md section 9): the vectors of `vectors.rs`, made by the embedding model the owner chose in
//! Settings -> Memory (`memory.embeddingModel`, empty: none, the default), blended into `memory_search` and the search route.
//! The prompt's recall stays keywords only: a turn pays no latency for it.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::model::{is_rule_refusal, CALL_PROJECT, NOT_SENT};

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

    pub(super) fn topics(&self) -> Vec<Memory> {
        let today = today();
        self.all().into_iter().filter(|m| !m.is_core() && m.recalled(today)).collect()
    }

    /// Make the vectors that are missing or stale for the model in use. A change of model makes every vector stale, and they
    /// are made again here; a failure leaves what is stale as it is and is returned.
    ///
    /// A request holds the memories of one project and carries that project (memory.md section 12.2), so the provider layer applies
    /// the project's rule to it as to a turn's request. A memory the rule refuses is not sent: it is marked, and asked about again at
    /// the next sync (the start, a save, any change of the settings).
    pub async fn sync_vectors(&self) -> anyhow::Result<usize> {
        let model = self.embedding_model();
        let Some(embedder) = self.embedder.get().filter(|_| !model.is_empty()) else { return Ok(0) };
        let all = self.topics();
        self.vectors.keep_only(&all.iter().map(|m| m.name.clone()).collect::<HashSet<_>>());
        let mut by_project: BTreeMap<Option<String>, Vec<(String, String, String)>> = BTreeMap::new();
        for item in self.vectors.needing(&all, &model) {
            let project = all.iter().find(|m| m.name == item.0).and_then(|m| m.project.clone());
            by_project.entry(project).or_default().push(item);
        }
        let mut made = 0;
        for (project, items) in by_project {
            for chunk in items.chunks(CHUNK) {
                let texts: Vec<String> = chunk.iter().map(|(_, text, _)| text.clone()).collect();
                // Always a scope, none for a memory without a project: a caller's scope never stands in for the memory's.
                let vectors = match CALL_PROJECT.scope(project.clone(), embedder.embed(&model, &texts)).await {
                    Ok(vectors) => vectors,
                    Err(e) if is_rule_refusal(&format!("{e:#}")) => {
                        let why = not_embedded(&format!("{e:#}"));
                        tracing::info!("memory vectors: {why}");
                        for (name, _, hash) in &items {
                            self.vectors.refuse(name, &model, hash, &why);
                        }
                        break;
                    }
                    Err(e) => return Err(e),
                };
                // The model may have been changed while this ran: what it made is of the model it was asked for, and is stored as such.
                for ((name, _, hash), vector) in chunk.iter().zip(vectors) {
                    self.vectors.put(name, &model, hash, vector);
                    made += 1;
                }
            }
        }
        Ok(made)
    }

    /// Why the vector of `m` is not made with the model in use: its project's rule refused that model (memory.md section 12.2).
    pub fn not_embedded(&self, m: &Memory) -> Option<String> {
        let model = self.embedding_model();
        (!model.is_empty()).then(|| self.vectors.refusal(m, &model)).flatten()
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
        self.search_semantic_for(query, limit, &|_| true).await
    }

    /// `search_semantic` over the memories `keep` lets through (a turn's: memory.md section 12.3).
    pub async fn search_semantic_for(&self, query: &str, limit: usize, keep: &(dyn Fn(&Memory) -> bool + Sync)) -> Vec<Memory> {
        let mut hits = self.search_for(query, limit, keep);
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
        let current: Vec<Memory> = self.topics().into_iter().filter(|m| keep(m)).collect();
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

/// The mark of a memory the rule refused, from the provider layer's sentence ("not sent: project acme allows only local providers; m is
/// at R (url)"): "not embedded: project acme allows only local providers; the embedding model m is at R (url). It is found by words
/// only until an embedding model the rule allows is set."
pub fn not_embedded(refusal: &str) -> String {
    let rest = refusal.find(NOT_SENT).map_or(refusal, |i| &refusal[i + NOT_SENT.len()..]);
    let rest = if rest.starts_with("project ") { rest.replacen("; ", "; the embedding model ", 1) } else { rest.to_string() };
    format!("not embedded: {rest}. It is found by words only until an embedding model the rule allows is set.")
}
