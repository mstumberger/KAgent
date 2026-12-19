//! Stable preset ids (local-models.md section 13.2): a file keeps the id it was given once, kept in `<data>/models/preset-ids.json`
//! (id to path). A new file gets its name as the id, or, when another file has that name, its name and a short hash of its path, never
//! a number by the order it was found. An id whose file is gone stays reserved for that file: it is "not in the library", and it never
//! moves to another file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{library, presets, LocalModels};

/// `len` hex characters of the SHA-256 of the path.
fn path_hash(path: &Path, len: usize) -> String {
    let d = Sha256::digest(path.as_os_str().as_encoded_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect::<String>()[..len].to_string()
}

/// The ids of `paths` with `map` (id to path) updated: a known path keeps its id; new paths, taken in sorted order so the order found
/// does not matter, get their name, or their name and 6 (then more) hex characters of their path's hash when the name is taken.
pub fn stable_ids(paths: &[PathBuf], map: &mut BTreeMap<String, PathBuf>) -> Vec<String> {
    let mut new: Vec<&PathBuf> = paths.iter().filter(|p| !map.values().any(|m| m == *p)).collect();
    new.sort();
    new.dedup();
    for p in new {
        let base = presets::model_id(p);
        let mut id = base.clone();
        let mut len = 6;
        while map.contains_key(&id) {
            id = format!("{base}-{}", path_hash(p, len));
            len += 2;
        }
        map.insert(id, p.clone());
    }
    paths.iter().map(|p| map.iter().find(|(_, m)| *m == p).map(|(id, _)| id.clone()).unwrap_or_default()).collect()
}

impl LocalModels {
    fn ids_file(&self) -> PathBuf {
        self.router_dir().join("preset-ids.json")
    }

    /// The files of the library that get a section and their stable ids; the map is written when it changed.
    pub(crate) fn library_ids(&self, found: &[library::Found]) -> Vec<(String, PathBuf)> {
        let paths: Vec<PathBuf> = found.iter().filter(|f| !presets::is_later_shard(&f.path)).map(|f| f.path.clone()).collect();
        let _one = self.ids_lock.lock().unwrap();
        let file = self.ids_file();
        let mut map: BTreeMap<String, PathBuf> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let before = map.clone();
        let ids = stable_ids(&paths, &mut map);
        if map != before {
            let written = std::fs::create_dir_all(self.router_dir()).and_then(|()| kagent_core::atomic::write_with(&file, &serde_json::to_vec_pretty(&map).unwrap_or_default(), kagent_core::atomic::Options::PRIVATE));
            if let Err(e) = written {
                tracing::warn!("the preset ids could not be kept in {}: {e}", file.display());
            }
        }
        ids.into_iter().zip(paths).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn an_id_stays_with_its_file_whatever_the_order_and_a_clash_gets_a_hash_of_the_path() {
        let (a, b) = (p("/disk/one/qwen.gguf"), p("/disk/two/qwen.gguf"));
        let mut m1 = BTreeMap::new();
        let ids1 = stable_ids(&[a.clone(), b.clone()], &mut m1);
        let mut m2 = BTreeMap::new();
        let ids2 = stable_ids(&[b.clone(), a.clone()], &mut m2);
        assert_eq!(m1, m2, "the order found does not matter");
        assert_eq!(ids1, vec!["qwen".to_string(), format!("qwen-{}", path_hash(&b, 6))]);
        assert_eq!(ids2, vec![format!("qwen-{}", path_hash(&b, 6)), "qwen".to_string()]);
        assert!(ids1[1].len() == "qwen-".len() + 6 && ids1[1][5..].chars().all(|c| c.is_ascii_hexdigit()));
        // The first file is gone: its id is not given to the other one, and a new file with the same name gets a hash too.
        let c = p("/disk/three/qwen.gguf");
        let ids = stable_ids(&[b.clone(), c.clone()], &mut m1);
        assert_eq!(ids, vec![format!("qwen-{}", path_hash(&b, 6)), format!("qwen-{}", path_hash(&c, 6))]);
        assert_eq!(m1.get("qwen"), Some(&a), "the gone file keeps its id: it is not in the library, nothing else answers to it");
        // Kept: the same files again give the same ids.
        assert_eq!(stable_ids(&[c.clone(), b.clone()], &mut m1), vec![ids[1].clone(), ids[0].clone()]);
    }

    #[test]
    fn the_hash_grows_when_even_the_suffix_is_taken() {
        let x = p("/m/a/x.gguf");
        let mut map = BTreeMap::from([("x".to_string(), p("/other/x.gguf")), (format!("x-{}", path_hash(&x, 6)), p("/third/x.gguf"))]);
        assert_eq!(stable_ids(std::slice::from_ref(&x), &mut map), vec![format!("x-{}", path_hash(&x, 8))]);
    }
}
