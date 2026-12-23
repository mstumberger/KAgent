//! A fake Ollama store for the tests, written from plans/facts-ollama-store.md: FROM DOCUMENTATION, NOT RECORDED (no real manifest or
//! config blob was seen; the layout and the fields are those of Ollama v0.40.21's Go source). Blobs are small hand-made GGUF files. The
//! folder is always a temporary one passed in; nothing here looks at a real home.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::store::{MODEL, PROJECTOR};

pub const TEMPLATE: &str = "application/vnd.ollama.image.template";
pub const CONFIG: &str = "application/vnd.docker.container.image.v1+json";
pub const MANIFEST: &str = "application/vnd.docker.distribution.manifest.v2+json";

fn kv_str(out: &mut Vec<u8>, key: &str, v: &str) {
    out.extend((key.len() as u64).to_le_bytes());
    out.extend(key.as_bytes());
    out.extend(8u32.to_le_bytes());
    out.extend((v.len() as u64).to_le_bytes());
    out.extend(v.as_bytes());
}

fn kv_u16(out: &mut Vec<u8>, key: &str, v: u16) {
    out.extend((key.len() as u64).to_le_bytes());
    out.extend(key.as_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend(v.to_le_bytes());
}

/// A GGUF v3 header with no tensors: the architecture, a name (which makes the bytes unique), a chat template or not, and the split keys
/// `(split.no, split.count)` (u16, facts 8).
pub fn gguf(arch: &str, name: &str, template: bool, split: Option<(u16, u16)>) -> Vec<u8> {
    let mut kv = Vec::new();
    let mut n = 2u64;
    kv_str(&mut kv, "general.architecture", arch);
    kv_str(&mut kv, "general.name", name);
    if template {
        kv_str(&mut kv, "tokenizer.chat_template", "{{ messages }}");
        n += 1;
    }
    if let Some((no, count)) = split {
        kv_u16(&mut kv, "split.no", no);
        kv_u16(&mut kv, "split.count", count);
        n += 2;
    }
    let mut out = b"GGUF".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(kv);
    out
}

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A layer of a manifest.
pub fn layer(media: &str, hex: &str, size: usize) -> Value {
    json!({"mediaType": media, "digest": format!("sha256:{hex}"), "size": size})
}

pub struct FakeStore {
    pub folder: PathBuf,
}

impl FakeStore {
    /// A store under `root`, which must be a temporary folder (never a real home).
    pub fn new(root: &Path) -> Self {
        assert!(root.starts_with(std::env::temp_dir()), "the fake store lives in a temporary folder: {}", root.display());
        if let Ok(home) = std::env::var("HOME") {
            assert!(!root.starts_with(&home) || home.starts_with(std::env::temp_dir().to_string_lossy().as_ref()), "never the real home");
        }
        let folder = root.join("ollama-models");
        std::fs::create_dir_all(folder.join("blobs")).unwrap();
        Self { folder }
    }

    pub fn blobs(&self) -> PathBuf {
        self.folder.join("blobs")
    }

    /// Write a blob, named by its SHA-256; answers the hex.
    pub fn blob(&self, bytes: &[u8]) -> String {
        let hex = sha(bytes);
        std::fs::write(self.blobs().join(format!("sha256-{hex}")), bytes).unwrap();
        hex
    }

    /// The config blob of a GGUF model (facts 5).
    pub fn config(&self, extra: Value) -> Value {
        let mut c = json!({"model_format": "gguf", "model_family": "qwen2", "file_type": "Q4_K_M"});
        if let (Some(c), Value::Object(e)) = (c.as_object_mut(), extra) {
            c.extend(e);
        }
        let bytes = serde_json::to_vec(&c).unwrap();
        let hex = self.blob(&bytes);
        layer(CONFIG, &hex, bytes.len())
    }

    /// A manifest file at `<tree>/<host>/<namespace>/<model>/<tag>` with these bytes.
    pub fn manifest_bytes(&self, tree: &str, parts: [&str; 4], bytes: &[u8]) -> PathBuf {
        let dir = self.folder.join(tree).join(parts[0]).join(parts[1]).join(parts[2]);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(parts[3]);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// A manifest with a config and these layers.
    pub fn manifest(&self, tree: &str, parts: [&str; 4], layers: Vec<Value>, top: Value) -> PathBuf {
        let mut m = json!({"schemaVersion": 2, "mediaType": MANIFEST, "config": self.config(json!({})), "layers": layers});
        if let (Some(m), Value::Object(t)) = (m.as_object_mut(), top) {
            m.extend(t);
        }
        self.manifest_bytes(tree, parts, &serde_json::to_vec(&m).unwrap())
    }

    /// A one-file model `library/<model>:<tag>` of the default host in the legacy tree; answers the weights' hex.
    pub fn simple(&self, model: &str, tag: &str, arch: &str, template: bool) -> String {
        self.simple_in("library", model, tag, arch, template)
    }

    /// The same in another namespace of the default host.
    pub fn simple_in(&self, namespace: &str, model: &str, tag: &str, arch: &str, template: bool) -> String {
        let w = gguf(arch, &format!("{namespace}/{model}:{tag}"), template, None);
        let hex = self.blob(&w);
        let t = self.blob(b"{{ .Prompt }}");
        self.manifest("manifests", ["registry.ollama.ai", namespace, model, tag], vec![layer(MODEL, &hex, w.len()), layer(TEMPLATE, &t, 13)], json!({}));
        hex
    }

    /// A vision model with a separate projector layer; answers (weights, projector).
    pub fn vision(&self, model: &str, tag: &str) -> (String, String) {
        let w = gguf("qwen25vl", &format!("{model}:{tag}"), true, None);
        let p = gguf("clip", &format!("{model}:{tag} projector"), false, None);
        let (wh, ph) = (self.blob(&w), self.blob(&p));
        self.manifest("manifests", ["registry.ollama.ai", "library", model, tag], vec![layer(MODEL, &wh, w.len()), layer(PROJECTOR, &ph, p.len())], json!({}));
        (wh, ph)
    }

    /// A split model of `n` shards whose manifest lists them in `order` (0-based shard numbers); answers the hex of each shard by number.
    pub fn split(&self, model: &str, tag: &str, n: u16, order: &[u16]) -> Vec<String> {
        let bytes: Vec<Vec<u8>> = (0..n).map(|k| gguf("qwen3moe", &format!("{model}:{tag} part {k}"), k == 0, Some((k, n)))).collect();
        let hexes: Vec<String> = bytes.iter().map(|b| self.blob(b)).collect();
        let layers = order.iter().map(|k| layer(MODEL, &hexes[*k as usize], bytes[*k as usize].len())).collect();
        self.manifest("manifests", ["registry.ollama.ai", "library", model, tag], layers, json!({}));
        hexes
    }

    /// The usual store: a chat model, a vision model, a split pair (listed out of order), an embedding model and a model KAgent registered.
    pub fn standard(&self) {
        self.simple("qwen2.5", "7b-instruct", "qwen2", true);
        self.vision("qwen2.5vl", "7b");
        self.split("qwen4", "35b", 2, &[1, 0]);
        self.simple("nomic-embed-text", "latest", "nomic-bert", false);
        self.simple_in("kagent", "mine", "latest", "llama", true);
        // Ollama's own other names in blobs/ are never read (facts 4).
        std::fs::create_dir_all(self.blobs().join(".ollama-split-0123456789ab-x")).unwrap();
        std::fs::write(self.blobs().join(".ollama-split-0123456789ab-x/model-00001-of-00002.gguf"), b"GGUF").unwrap();
        std::fs::write(self.blobs().join(format!("sha256-{}-partial", "0".repeat(64))), b"part").unwrap();
    }

    /// Every entry under the store, never followed: its path, type, size, inode, modification time and a hash of a file's bytes (or a
    /// link's target). Equal before and after means nothing in the store was written, renamed or removed.
    pub fn snapshot(&self) -> Vec<(PathBuf, String, u64, u64, i64, i64, String)> {
        use std::os::unix::fs::MetadataExt;
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, String, u64, u64, i64, i64, String)>) {
            let mut list: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
            list.sort_by_key(|e| e.file_name());
            for e in list {
                let p = e.path();
                let m = std::fs::symlink_metadata(&p).unwrap();
                let t = m.file_type();
                let (kind, what) = if t.is_symlink() {
                    ("link", std::fs::read_link(&p).unwrap().display().to_string())
                } else if t.is_dir() {
                    ("dir", String::new())
                } else {
                    ("file", sha(&std::fs::read(&p).unwrap()))
                };
                out.push((p.clone(), kind.to_string(), m.len(), m.ino(), m.mtime(), m.mtime_nsec(), what));
                if t.is_dir() {
                    walk(&p, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.folder, &mut out);
        out
    }
}
