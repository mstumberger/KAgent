//! Ollama's store read as data (local-models.md section 13D.1; facts: plans/facts-ollama-store.md). Security work: every manifest,
//! name, tag, layer type, config blob and GGUF header here is untrusted. A manifest is read only as a regular file of at most 64 KB at
//! depth exactly 4 of `manifests/` or `manifests-v2/`, the walk never follows a link, a blob path is BUILT from a validated digest and
//! never taken from the manifest, and every blob is opened read-only with `O_NOFOLLOW` and checked to be the file under the canonical
//! `blobs` folder that the manifest describes. Nothing here writes anywhere.

use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::super::gguf;

/// Linux `O_NOFOLLOW` (x86_64 and aarch64 alike; the same constant as `kagent_core::sandbox::confine`).
pub const O_NOFOLLOW: i32 = 0o400000;
pub const MAX_MANIFEST: u64 = 64 * 1024;
pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_LAYERS: usize = 64;
const MAX_NAME: usize = 200;
/// The two manifest trees, the one Ollama looks in first first (facts 2).
pub const TREES: [&str; 2] = ["manifests-v2", "manifests"];

pub const MODEL: &str = "application/vnd.ollama.image.model";
pub const PROJECTOR: &str = "application/vnd.ollama.image.projector";
/// Ollama's own small layers: not moved, not a reason to refuse (facts 3).
const OWN: [&str; 7] = [
    "application/vnd.ollama.image.template",
    "application/vnd.ollama.image.system",
    "application/vnd.ollama.image.license",
    "application/vnd.ollama.image.params",
    "application/vnd.ollama.image.messages",
    "application/vnd.ollama.image.prompt",
    "application/vnd.ollama.image.embed",
];
const LIST: &str = "application/vnd.ollama.manifest.list.v2+json";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layer {
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    size: u64,
}

/// Ollama's manifest (facts 2): its format, not KAgent's config, so unknown fields are ignored.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    config: Option<Layer>,
    #[serde(default)]
    layers: Vec<Layer>,
    #[serde(default)]
    runner: String,
    #[serde(default)]
    format: String,
    #[serde(default)]
    manifests: Vec<Manifest>,
}

/// A blob named by a validated digest: its hex and the size the manifest gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blob {
    pub hex: String,
    pub size: u64,
}

impl Blob {
    /// The only way a blob's path is made: from the validated hex.
    pub fn path(&self, blobs: &Path) -> PathBuf {
        blobs.join(format!("sha256-{}", self.hex))
    }
}

/// A `.model` layer with its header; a split model has several, ordered by `split.no`.
#[derive(Debug, Clone)]
pub struct Shard {
    pub blob: Blob,
    pub header: gguf::Header,
}

/// One tag of the store.
#[derive(Debug, Clone)]
pub struct StoreModel {
    /// As `/api/tags` and the Ollama provider's rows name it.
    pub name: String,
    pub model: String,
    pub tag: String,
    pub shards: Vec<Shard>,
    pub projector: Option<Blob>,
    /// More projector layers than the first (Ollama uses only the first, facts 6).
    pub more_projectors: usize,
    /// Why it cannot be moved, in words; `None`: it can be offered.
    pub cannot: Option<String>,
}

impl StoreModel {
    /// The digest that names the model: its first shard's.
    pub fn digest(&self) -> &str {
        self.shards.first().map(|s| s.blob.hex.as_str()).unwrap_or("")
    }
    pub fn header(&self) -> Option<&gguf::Header> {
        self.shards.first().map(|s| &s.header)
    }
    pub fn size_bytes(&self) -> u64 {
        self.shards.iter().map(|s| s.blob.size).sum::<u64>() + self.projector.as_ref().map_or(0, |p| p.size)
    }
}

/// What was read: the folder and its blobs folder (both canonical), the models, and the notes on what was skipped.
#[derive(Debug, Clone)]
pub struct Store {
    pub folder: PathBuf,
    pub blobs: PathBuf,
    pub models: Vec<StoreModel>,
    pub notes: Vec<String>,
}

/// `sha256:<64 lower-case hex>` gives the hex; anything else nothing.
pub fn hex_of(digest: &str) -> Option<&str> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some(hex)
}

/// A name of the store as KAgent shows it: at most 200 bytes, no control character, not `.`/`..`, no leading `.`.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.starts_with('.') && !name.chars().any(char::is_control) && !name.contains('/')
}

/// Open a file of the store read-only, never through a link: its own entry a regular file, `O_NOFOLLOW`, its canonical path the path
/// given (whose folder is canonical), the same inode open as listed.
fn open_plain(path: &Path) -> Result<File, String> {
    let shown = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = std::fs::symlink_metadata(path).map_err(|_| format!("{shown} is missing"))?;
    if !meta.file_type().is_file() {
        return Err(format!("{shown} is not a regular file (a link or a folder)"));
    }
    let f = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(path).map_err(|e| format!("{shown} cannot be opened ({e})"))?;
    let real = std::fs::canonicalize(path).map_err(|e| format!("{shown} cannot be resolved ({e})"))?;
    let open = f.metadata().map_err(|e| format!("{shown} cannot be read ({e})"))?;
    if real != path || (open.dev(), open.ino()) != (meta.dev(), meta.ino()) {
        return Err(format!("{shown} is not the file it was listed as"));
    }
    Ok(f)
}

/// Open the blob of `b` under the canonical `blobs` folder: a regular file reached through no link, of the size the manifest says.
pub fn open_blob(blobs: &Path, b: &Blob) -> Result<File, String> {
    let f = open_plain(&b.path(blobs))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len != b.size {
        return Err(format!("the blob sha256-{}... is {len} bytes, the manifest says {}", &b.hex[..12], b.size));
    }
    Ok(f)
}

/// A small file (a manifest, a config blob): at most 64 KB.
fn read_small(mut f: File, what: &str) -> Result<Vec<u8>, String> {
    if f.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > MAX_MANIFEST {
        return Err(format!("{what} is over 64 KB"));
    }
    let mut out = Vec::new();
    (&mut f).take(MAX_MANIFEST + 1).read_to_end(&mut out).map_err(|e| format!("{what} cannot be read ({e})"))?;
    if out.len() as u64 > MAX_MANIFEST {
        return Err(format!("{what} is over 64 KB"));
    }
    Ok(out)
}

/// The name `/api/tags` gives a tag (section 13D.1).
pub fn display_name(tree: &str, host: &str, namespace: &str, model: &str, tag: &str) -> String {
    let host = if tree == "manifests-v2" { host.replace("%3A", ":") } else { host.to_string() };
    let default_host = host == "registry.ollama.ai" || host == "ollama.com";
    match (default_host, namespace == "library") {
        (true, true) => format!("{model}:{tag}"),
        (true, false) => format!("{namespace}/{model}:{tag}"),
        _ => format!("{host}/{namespace}/{model}:{tag}"),
    }
}

/// Read the store at `folder` (an absolute path to a folder that is not a link).
pub fn read(folder: &Path) -> Result<Store, String> {
    if !folder.is_absolute() {
        return Err(format!("{} is not an absolute path", folder.display()));
    }
    let meta = std::fs::symlink_metadata(folder).map_err(|_| format!("no Ollama models folder at {}", folder.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a link: type the folder it points to", folder.display()));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let folder = std::fs::canonicalize(folder).map_err(|e| format!("{} cannot be resolved ({e})", folder.display()))?;
    let mut notes = Vec::new();
    let blobs = folder.join("blobs");
    match std::fs::symlink_metadata(&blobs) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(format!("{} is not a folder (a link?): nothing is read through it", blobs.display())),
        Err(_) => return Err(format!("{} has no blobs folder: it is not Ollama's models folder", folder.display())),
    }
    let mut entries = 0usize;
    let mut models: Vec<StoreModel> = Vec::new();
    for tree in TREES {
        let root = folder.join(tree);
        match std::fs::symlink_metadata(&root) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                notes.push(format!("{tree} is not a folder (a link?): skipped"));
                continue;
            }
            Err(_) => continue,
        }
        let mut found = Vec::new();
        walk(&root, 0, &mut Vec::new(), &mut entries, &mut found, &mut notes);
        for (parts, path) in found {
            let [host, namespace, model, tag] = [&parts[0], &parts[1], &parts[2], &parts[3]];
            let name = display_name(tree, host, namespace, model, tag);
            if models.iter().any(|m| m.name == name) {
                continue; // `manifests-v2` was read first and wins (facts 2).
            }
            let mut m = StoreModel { name: name.clone(), model: model.clone(), tag: tag.clone(), shards: Vec::new(), projector: None, more_projectors: 0, cannot: None };
            match open_plain(&path).and_then(|f| read_small(f, &format!("the manifest of {name}"))) {
                Ok(bytes) => fill(&mut m, &bytes, &blobs),
                Err(e) => m.cannot = Some(e),
            }
            models.push(m);
        }
    }
    if entries >= MAX_ENTRIES {
        notes.push(format!("the manifest folders have more than {MAX_ENTRIES} entries: the rest were not read"));
    }
    Ok(Store { folder, blobs, models, notes })
}

/// The manifests at depth exactly 4 (`<host>/<namespace>/<model>/<tag>`), by their own entry types (never followed).
fn walk(dir: &Path, depth: usize, parts: &mut Vec<String>, entries: &mut usize, out: &mut Vec<(Vec<String>, PathBuf)>, notes: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut list: Vec<_> = rd.flatten().collect();
    list.sort_by_key(|e| e.file_name());
    for e in list {
        if *entries >= MAX_ENTRIES {
            return;
        }
        *entries += 1;
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            notes.push("a name in the manifest folders is not UTF-8: skipped".into());
            continue;
        };
        if !plain_name(&name) {
            notes.push(format!("\"{}\" in the manifest folders is not a plain name: skipped", name.chars().filter(|c| !c.is_control()).take(60).collect::<String>()));
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        let shown = format!("{}/{name}", parts.join("/"));
        if t.is_symlink() {
            notes.push(format!("{} is a link: skipped", shown.trim_start_matches('/')));
        } else if depth < 3 && t.is_dir() {
            parts.push(name);
            walk(&e.path(), depth + 1, parts, entries, out, notes);
            parts.pop();
        } else if depth == 3 && t.is_file() {
            let mut p = parts.clone();
            p.push(name);
            out.push((p, e.path()));
        } else {
            notes.push(format!("{} is not where a manifest is: skipped", shown.trim_start_matches('/')));
        }
    }
}

/// The child of a manifest list that llama.cpp can run: `llamacpp`, else `ggml` (facts 2).
fn pick(m: Manifest) -> Result<Manifest, String> {
    if m.media_type != LIST && m.manifests.is_empty() {
        return Ok(m);
    }
    let runners: Vec<String> = m.manifests.iter().map(|c| if c.runner.is_empty() { "none".to_string() } else { c.runner.clone() }).collect();
    let child = ["llamacpp", "ggml"].iter().find_map(|r| m.manifests.iter().find(|c| c.runner == *r)).cloned();
    match child {
        Some(c) if c.manifests.is_empty() && c.media_type != LIST => Ok(c),
        Some(_) => Err("cannot be moved: a manifest list inside a manifest list".into()),
        None => Err(format!("cannot be moved: a manifest list with no GGUF child for llama.cpp (runners: {})", runners.join(", "))),
    }
}

/// The model of one manifest's bytes, or why it cannot be moved.
fn fill(m: &mut StoreModel, bytes: &[u8], blobs: &Path) {
    if let Err(e) = try_fill(m, bytes, blobs) {
        m.cannot = Some(e);
    }
}

fn try_fill(m: &mut StoreModel, bytes: &[u8], blobs: &Path) -> Result<(), String> {
    let man: Manifest = serde_json::from_slice(bytes).map_err(|_| "cannot be moved: its manifest is not one KAgent reads".to_string())?;
    let man = pick(man)?;
    match man.runner.as_str() {
        "" | "llamacpp" | "ggml" => {}
        r => return Err(format!("cannot be moved: {} is not a GGUF model llama.cpp reads", r.chars().take(40).collect::<String>())),
    }
    match man.format.as_str() {
        "" | "gguf" => {}
        f => return Err(format!("cannot be moved: its format {} is not GGUF", f.chars().take(40).collect::<String>())),
    }
    if man.layers.len() > MAX_LAYERS {
        return Err(format!("cannot be moved: more than {MAX_LAYERS} layers"));
    }
    let blob_of = |l: &Layer| hex_of(&l.digest).map(|h| Blob { hex: h.to_string(), size: l.size }).ok_or_else(|| "cannot be moved: a digest is not sha256:<64 lower-case hex>".to_string());
    let config = man.config.as_ref().ok_or("cannot be moved: its manifest has no config")?;
    let config = blob_of(config)?;
    let cfg_bytes = open_blob(blobs, &config).and_then(|f| read_small(f, "its config"))?;
    let cfg: serde_json::Value = serde_json::from_slice(&cfg_bytes).map_err(|_| "cannot be moved: its config is not JSON".to_string())?;
    if cfg["remote_host"].as_str().is_some_and(|h| !h.is_empty()) {
        return Err("cannot be moved: no weights on this machine (a cloud model)".into());
    }
    match cfg["model_format"].as_str().unwrap_or("") {
        "" | "gguf" => {}
        f => return Err(format!("cannot be moved: its format {} is not GGUF", f.chars().take(40).collect::<String>())),
    }
    let mut weights = Vec::new();
    let mut projectors = Vec::new();
    for l in &man.layers {
        let b = blob_of(l)?;
        match l.media_type.as_str() {
            MODEL => weights.push(b),
            PROJECTOR => projectors.push(b),
            t if OWN.contains(&t) => {}
            t => return Err(format!("cannot be moved: it has a layer of type {}", t.chars().filter(|c| !c.is_control()).take(80).collect::<String>())),
        }
    }
    if weights.is_empty() {
        return Err("cannot be moved: no weights on this machine".into());
    }
    let mut shards = Vec::new();
    for b in weights {
        let f = open_blob(blobs, &b).map_err(|e| format!("cannot be moved: {e}"))?;
        let header = gguf::read_from(f).map_err(|e| format!("cannot be moved: its weights are not a GGUF llama.cpp reads ({e})"))?;
        shards.push(Shard { blob: b, header });
    }
    m.shards = order_shards(shards)?;
    m.more_projectors = projectors.len().saturating_sub(1);
    m.projector = projectors.into_iter().next();
    if let Some(p) = &m.projector {
        open_blob(blobs, p).map_err(|e| format!("cannot be moved: its projector: {e}"))?;
    }
    Ok(())
}

/// The shards ordered by `split.no`; a set that is incomplete or inconsistent is refused (section 13D.1).
pub fn order_shards(mut shards: Vec<Shard>) -> Result<Vec<Shard>, String> {
    let n = shards.len() as u64;
    if n == 1 {
        let count = shards[0].header.split_count.unwrap_or(1);
        if count > 1 {
            return Err(format!("cannot be moved: one shard of a split set of {count}: the set is incomplete"));
        }
        return Ok(shards);
    }
    let bad = || format!("cannot be moved: its {n} weight layers are not one complete split set (split.no and split.count)");
    if shards.iter().any(|s| s.header.split_count != Some(n) || s.header.split_no.is_none_or(|k| k >= n)) {
        return Err(bad());
    }
    shards.sort_by_key(|s| s.header.split_no);
    if shards.iter().enumerate().any(|(i, s)| s.header.split_no != Some(i as u64)) {
        return Err(bad());
    }
    Ok(shards)
}
