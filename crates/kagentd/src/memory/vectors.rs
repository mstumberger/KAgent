//! The vectors of the memories (memory.md section 9): one per memory, made by one embedding model, kept in a file next to the
//! daemon's data. Every entry names the model that made it. A vector of another model is never compared with the query's: it is
//! stale, and is made again.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::Memory;

/// A vector is made from this much of a memory.
const TEXT_CHARS: usize = 6000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// The model reference that made `vector`.
    model: String,
    /// What the vector was made from (`hash_of` its text).
    hash: String,
    vector: Vec<f32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    entries: BTreeMap<String, Entry>,
}

pub struct VectorIndex {
    path: Option<PathBuf>,
    inner: Mutex<Stored>,
}

/// What `GET /api/memory/embedding` says of the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub total: usize,
    /// Memories with a vector of the model in use, made from their present text.
    pub indexed: usize,
    /// Memories whose vector is of another model, or of an older text, or none: waiting to be made again.
    pub stale: usize,
}

/// The text a memory is embedded from.
pub fn text_of(m: &Memory) -> String {
    let text = format!("{}\n{}\n{}", m.name.replace('-', " "), m.description, m.body);
    text.chars().take(TEXT_CHARS).collect()
}

/// FNV-1a 64 of the text, as hex: stable across versions of Rust, unlike the std hasher.
pub fn hash_of(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

impl VectorIndex {
    /// `path` None: kept in memory only (tests).
    pub fn new(path: Option<PathBuf>) -> Self {
        let stored = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, inner: Mutex::new(stored) }
    }

    fn save(&self, stored: &Stored) {
        let Some(path) = &self.path else { return };
        let tmp = path.with_extension("tmp");
        use std::os::unix::fs::PermissionsExt;
        // Vectors of what the owner wrote about himself: 0600 like the memory files.
        let written = serde_json::to_vec(stored)
            .map_err(std::io::Error::other)
            .and_then(|b| std::fs::write(&tmp, b))
            .and_then(|()| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)))
            .and_then(|()| std::fs::rename(&tmp, path));
        if let Err(e) = written {
            tracing::warn!("memory vectors: {e}");
        }
    }

    pub fn status(&self, memories: &[Memory], model: &str) -> IndexStatus {
        let stored = self.inner.lock().unwrap();
        let fresh = |m: &Memory| stored.entries.get(&m.name).is_some_and(|e| e.model == model && e.hash == hash_of(&text_of(m)));
        let indexed = if model.is_empty() { 0 } else { memories.iter().filter(|m| fresh(m)).count() };
        IndexStatus { total: memories.len(), indexed, stale: if model.is_empty() { 0 } else { memories.len() - indexed } }
    }

    /// The memories that need a vector of `model`: none yet, one of another model, or one of an older text. `(name, text, hash)`.
    pub fn needing(&self, memories: &[Memory], model: &str) -> Vec<(String, String, String)> {
        let stored = self.inner.lock().unwrap();
        memories
            .iter()
            .filter_map(|m| {
                let (text, hash) = (text_of(m), hash_of(&text_of(m)));
                let fresh = stored.entries.get(&m.name).is_some_and(|e| e.model == model && e.hash == hash);
                (!fresh).then_some((m.name.clone(), text, hash))
            })
            .collect()
    }

    /// Store the vector of a memory made by `model` (it replaces whatever was there).
    pub fn put(&self, name: &str, model: &str, hash: &str, vector: Vec<f32>) {
        let mut stored = self.inner.lock().unwrap();
        stored.entries.insert(name.to_string(), Entry { model: model.to_string(), hash: hash.to_string(), vector });
        self.save(&stored);
    }

    /// Drop the entries of memories that are gone.
    pub fn keep_only(&self, names: &HashSet<String>) {
        let mut stored = self.inner.lock().unwrap();
        let before = stored.entries.len();
        stored.entries.retain(|n, _| names.contains(n));
        if stored.entries.len() != before {
            self.save(&stored);
        }
    }

    /// The cosine of `query` with each vector made by `model` (the same one that made the query's): vectors of any other model, and
    /// ones of another size, are not compared.
    pub fn scores(&self, model: &str, query: &[f32]) -> Vec<(String, f32)> {
        let stored = self.inner.lock().unwrap();
        stored.entries.iter().filter(|(_, e)| e.model == model && e.vector.len() == query.len()).map(|(n, e)| (n.clone(), cosine(&e.vector, query))).collect()
    }
}
