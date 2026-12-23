//! Where a model of Ollama's store goes in the library, and what the preview says about it (local-models.md section 13D.2): the slug and
//! the folder `<models.dir>/kagent/from-ollama/<slug>/`, the shard and projector names, a clash, and whether a link is expected. Pure but for
//! reading the metadata of the targets that already exist.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::super::{library, shards::Known};
use super::store::{Blob, StoreModel};

/// The architectures whose Ollama files may hold the projector inside the model file (facts 6, `compatClipArches`).
pub const MERGED_VISION: [&str; 12] = ["gemma3", "gemma4", "qwen35", "qwen35moe", "qwen25vl", "qwen3vl", "qwen3vlmoe", "mistral3", "deepseekocr", "glmocr", "llama4", "nemotron_h_omni"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Chat,
    Vision,
    Embedding,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Link,
    CopyIfAllowed,
    AlreadyInLibrary,
    AlreadyMigrated,
    Skip,
}

impl Action {
    /// A model whose references can move.
    pub fn moves(self) -> bool {
        !matches!(self, Action::Skip)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Projector {
    Separate,
    None,
    MaybeMerged,
}

/// `<model>-<tag>`, lower-case, every character outside `a-z 0-9 . _ -` a hyphen, no leading `.` or `-`, at most 100 characters; empty:
/// `model`.
pub fn slug(model: &str, tag: &str) -> String {
    let raw = format!("{model}-{tag}").to_ascii_lowercase();
    let clean: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let s: String = clean.trim_start_matches(['.', '-']).chars().take(100).collect();
    if s.is_empty() { "model".into() } else { s }
}

/// The file names of a model in its folder: the shards (`<slug>.gguf`, or `<slug>-0000k-of-0000N.gguf`), then the projector
/// `mmproj-<slug>.gguf`.
pub fn file_names(slug: &str, shards: usize, projector: bool) -> Vec<String> {
    let mut v: Vec<String> = if shards <= 1 { vec![format!("{slug}.gguf")] } else { (1..=shards).map(|k| format!("{slug}-{k:05}-of-{shards:05}.gguf")).collect() };
    if projector {
        v.push(format!("mmproj-{slug}.gguf"));
    }
    v
}

/// The blobs of a model in the order of `file_names`.
pub fn blobs_of(m: &StoreModel) -> Vec<Blob> {
    m.shards.iter().map(|s| s.blob.clone()).chain(m.projector.clone()).collect()
}

/// `(dev, ino)` of a path's own entry, when it is a regular file.
pub fn file_id(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::symlink_metadata(p).ok()?;
    m.file_type().is_file().then(|| (m.dev(), m.ino()))
}

/// Whether `target` already holds this blob: the same inode, or a copy KAgent checked (`shards.json`).
pub fn holds(target: &Path, blob: &Blob, blob_id: Option<(u64, u64)>, known: &[Known], dir: &Path) -> bool {
    let same_inode = blob_id.is_some() && file_id(target) == blob_id;
    same_inode || known.iter().any(|k| k.path == target && k.sha256 == blob.hex && k.size_bytes == blob.size && super::super::shards::usable(k, dir))
}

/// The targets chosen for a model (in its own folder), and whether they already hold the blobs.
pub struct Chosen {
    pub targets: Vec<PathBuf>,
    pub done: bool,
}

/// Pick the folder of `m` under `<dir>/kagent/from-ollama/`: its slug, or the slug with 6 hex of the digest when another model of this plan
/// has it or its folder holds anything else. `taken` maps a slug to the blobs (their hexes) that have it.
pub fn choose(m: &StoreModel, dir: &Path, blobs: &Path, known: &[Known], taken: &mut HashMap<String, String>) -> Result<Chosen, String> {
    let digest = m.digest().to_string();
    let blobs_list = blobs_of(m);
    // A model is its blobs: two tags with the same blobs share one folder.
    let key: String = blobs_list.iter().map(|b| b.hex.as_str()).collect::<Vec<_>>().join(",");
    let base = slug(&m.model, &m.tag);
    let shared = taken.iter().find(|(_, k)| **k == key).map(|(s, _)| s.clone());
    let candidates: Vec<String> = shared.into_iter().chain([base.clone(), format!("{base}-{}", &digest[..6.min(digest.len())])]).collect();
    for s in candidates {
        library::safe_part(&s).map_err(|e| format!("not moved: {e}"))?;
        if taken.get(&s).is_some_and(|k| *k != key) {
            continue;
        }
        let folder = dir.join("kagent").join("from-ollama").join(&s);
        let names = file_names(&s, m.shards.len(), m.projector.is_some());
        let targets: Vec<PathBuf> = names.iter().map(|n| folder.join(n)).collect();
        let held: Vec<bool> = targets.iter().zip(&blobs_list).map(|(t, b)| holds(t, b, file_id(&b.path(blobs)), known, dir)).collect();
        // Anything in the folder that is not one of these targets holding its blob is another file: the folder is taken.
        let other = match std::fs::symlink_metadata(&folder) {
            Err(_) => false,
            // A link or a file where the folder goes: never written through.
            Ok(meta) if !meta.is_dir() => true,
            Ok(_) => match std::fs::read_dir(&folder) {
                Ok(rd) => rd.flatten().any(|e| match targets.iter().position(|t| *t == e.path()) {
                    Some(i) => !held[i],
                    None => true,
                }),
                Err(_) => true,
            },
        };
        if other && taken.get(&s) != Some(&key) {
            continue;
        }
        taken.insert(s.clone(), key.clone());
        return Ok(Chosen { done: held.iter().all(|h| *h), targets });
    }
    Err(format!("not moved: the folders from-ollama/{base} and from-ollama/{base}-{} are taken", &digest[..6.min(digest.len())]))
}

/// The device of `p` or of its nearest folder that exists.
pub fn dev_of(p: &Path) -> Option<u64> {
    let mut at = p.to_path_buf();
    loop {
        if let Ok(m) = std::fs::symlink_metadata(&at) {
            return Some(m.dev());
        }
        if !at.pop() {
            return None;
        }
    }
}

/// Link or copy: a link is expected when the blob is on the device of the models folder and belongs to this user.
pub fn link_or_copy(blob: &Path, models_dev: Option<u64>, uid: u32) -> (Action, Option<String>) {
    let Ok(m) = std::fs::symlink_metadata(blob) else { return (Action::Skip, Some("not moved: its blob is missing".into())) };
    if Some(m.dev()) != models_dev {
        return (Action::CopyIfAllowed, Some("Ollama's folder is on another file system than the models folder: a link is not possible, so it is copied only when you tick Copy".into()));
    }
    if m.uid() != uid {
        return (Action::CopyIfAllowed, Some("its blob belongs to another user (Ollama's service): fs.protected_hardlinks may refuse a link; a link is tried first, and it is copied only when you tick Copy".into()));
    }
    (Action::Link, None)
}

/// The kind of a model that can be read.
pub fn kind_of(m: &StoreModel) -> Kind {
    match m.header() {
        None => Kind::Unknown,
        Some(h) if h.architecture.to_ascii_lowercase().contains("bert") => Kind::Embedding,
        Some(_) if m.projector.is_some() => Kind::Vision,
        Some(_) => Kind::Chat,
    }
}

pub fn projector_of(m: &StoreModel) -> Projector {
    match (m.projector.is_some(), m.header()) {
        (true, _) => Projector::Separate,
        (false, Some(h)) if MERGED_VISION.contains(&h.architecture.to_ascii_lowercase().as_str()) => Projector::MaybeMerged,
        _ => Projector::None,
    }
}
