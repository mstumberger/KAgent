//! Memory search by meaning (memory.md section 9): the vectors of one model are never mixed with another's.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use async_trait::async_trait;
use serde_json::json;

use super::testing::{hub_with, new};
use super::vectors::{cosine, hash_of};
use super::*;
use crate::settings::Settings;

/// Makes the vector of a text from the words it holds, in a space that depends on the model: two models never agree.
struct Fake {
    calls: AtomicUsize,
    seen: Mutex<Vec<(String, usize)>>,
    fail: bool,
}

impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self { calls: AtomicUsize::new(0), seen: Mutex::new(Vec::new()), fail: false })
    }
}

#[async_trait]
impl Embedder for Fake {
    async fn embed(&self, model_ref: &str, inputs: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push((model_ref.to_string(), inputs.len()));
        anyhow::ensure!(!self.fail, "provider error 503: down");
        let rotate = if model_ref.ends_with("b") { 3 } else { 0 };
        Ok(inputs
            .iter()
            .map(|t| {
                let mut v = vec![0.0f32; 8];
                for w in t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2) {
                    let slot = (w.bytes().map(usize::from).sum::<usize>() + rotate) % 8;
                    v[slot] += 1.0;
                }
                v
            })
            .collect())
    }
}

fn hub_on(model: &str) -> (Arc<MemoryHub>, tempfile::TempDir, Arc<RwLock<Settings>>) {
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    settings.write().unwrap().patch(json!({"memory": {"embeddingModel": model}})).unwrap();
    let (hub, dir, _) = hub_with(Arc::new(OnceLock::from(settings.clone())));
    (hub, dir, settings)
}

fn fill(hub: &MemoryHub) {
    for (name, body) in [("printer", "the printer is a brother laser at the office"), ("router", "mikrotik router at the cabin"), ("coffee", "espresso beans from the market")] {
        hub.save(&new(name, MemoryType::Machine, body), None, SaveMode::Overwrite).unwrap();
    }
}

#[test]
fn the_hash_is_stable_and_cosine_is_zero_for_vectors_that_cannot_be_compared() {
    assert_eq!(hash_of(""), "cbf29ce484222325");
    assert_eq!(hash_of("a"), "af63dc4c8601ec8c");
    assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
    assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
    assert_eq!((cosine(&[1.0], &[1.0, 1.0]), cosine(&[], &[]), cosine(&[0.0, 0.0], &[1.0, 1.0])), (0.0, 0.0, 0.0));
}

#[tokio::test]
async fn with_no_model_nothing_is_embedded_and_search_is_by_words() {
    let (hub, _dir, _) = hub_on("");
    let fake = Fake::new();
    hub.set_embedder(fake.clone());
    fill(&hub);
    assert_eq!(hub.sync_vectors().await.unwrap(), 0);
    assert_eq!(hub.search_semantic("brother laser", 5).await.len(), 1);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0, "the default: no embedding model, no call");
    assert_eq!(hub.index_status().indexed, 0);
}

#[tokio::test]
async fn the_vectors_are_made_once_and_found_by_meaning() {
    let (hub, _dir, _) = hub_on("p::a");
    let fake = Fake::new();
    hub.set_embedder(fake.clone());
    fill(&hub);
    assert_eq!(hub.index_status().stale, 3, "none made yet: all waiting");
    assert_eq!(hub.sync_vectors().await.unwrap(), 3);
    assert_eq!((hub.index_status().indexed, hub.index_status().stale), (3, 0));
    assert_eq!(hub.sync_vectors().await.unwrap(), 0, "nothing changed: nothing is made again");
    // Words the keyword scorer does not match: the fake puts a word in a slot by its letters, so anagrams share a slot.
    let by_words = hub.search("retour kitrokim nibac", 5);
    assert!(by_words.is_empty(), "the keywords find nothing");
    let found = hub.search_semantic("retour kitrokim nibac", 5).await;
    assert!(found.iter().any(|m| m.name == "router"), "{:?}", found.iter().map(|m| &m.name).collect::<Vec<_>>());
    // A changed memory is made again, the others are not.
    hub.save(&new("coffee", MemoryType::Machine, "espresso beans from the cabin shop"), None, SaveMode::Overwrite).unwrap();
    assert_eq!(hub.index_status().stale, 1);
    let before = fake.seen.lock().unwrap().len();
    assert_eq!(hub.sync_vectors().await.unwrap(), 1);
    assert!(fake.seen.lock().unwrap()[before..].iter().all(|(_, n)| *n == 1));
}

#[tokio::test]
async fn a_change_of_the_model_makes_every_vector_stale_and_two_models_are_never_mixed() {
    let (hub, _dir, settings) = hub_on("p::a");
    let fake = Fake::new();
    hub.set_embedder(fake.clone());
    fill(&hub);
    hub.sync_vectors().await.unwrap();
    assert_eq!(hub.index_status().indexed, 3);

    settings.write().unwrap().patch(json!({"memory": {"embeddingModel": "p::b"}})).unwrap();
    let status = hub.index_status();
    assert_eq!((status.indexed, status.stale), (0, 3), "the vectors of model a are stale for model b");
    // Before they are made again, a search by meaning has only the keywords: model a's vectors are not compared with b's query.
    assert!(hub.search_semantic("retour kitrokim nibac", 5).await.is_empty());
    assert!(hub.vectors.scores("p::b", &[0.0; 8]).is_empty());
    // They are made again with b, all of them; then only b's are used.
    assert_eq!(hub.sync_vectors().await.unwrap(), 3);
    assert!(fake.seen.lock().unwrap().iter().filter(|(m, _)| m == "p::b").map(|(_, n)| n).sum::<usize>() >= 3);
    assert_eq!(hub.index_status().indexed, 3);
    assert!(hub.vectors.scores("p::a", &[1.0; 8]).is_empty(), "nothing of model a is left to compare");
    assert!(!hub.vectors.scores("p::b", &[1.0; 8]).is_empty());
    // The size of a vector matters too: a query of another size is compared with nothing.
    assert!(hub.vectors.scores("p::b", &[1.0; 5]).is_empty());
}

#[tokio::test]
async fn an_embedding_that_fails_leaves_the_keyword_hits_and_the_stale_vectors() {
    let (hub, _dir, _) = hub_on("p::a");
    let fake = Arc::new(Fake { calls: AtomicUsize::new(0), seen: Mutex::new(Vec::new()), fail: true });
    hub.set_embedder(fake);
    fill(&hub);
    assert!(hub.sync_vectors().await.is_err());
    assert_eq!(hub.index_status().indexed, 0);
    assert_eq!(hub.search_semantic("brother laser", 5).await.len(), 1);
}

#[test]
fn the_vectors_survive_a_restart_and_a_deleted_memory_loses_its_vector() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory-vectors.json");
    let index = vectors::VectorIndex::new(Some(path.clone()));
    index.put("a", "p::a", "h", vec![1.0, 2.0]);
    index.put("b", "p::a", "h", vec![3.0, 4.0]);
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    let again = vectors::VectorIndex::new(Some(path));
    assert_eq!(again.scores("p::a", &[1.0, 2.0]).len(), 2);
    again.keep_only(&["a".to_string()].into_iter().collect());
    assert_eq!(again.scores("p::a", &[1.0, 2.0]).len(), 1);
}
