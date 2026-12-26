//! Stable preset ids (local-models.md section 13.2): a file keeps the id it was given once, kept in `<data>/models/preset-ids.json`
//! (id to path). A new file gets its name as the id, or, when another file has that name, its name and a short hash of its path, never
//! a number by the order it was found. A plain id whose file is gone comes back to a new file of the same name (the file was moved or
//! downloaded again); an id with a hash belongs to its path only. A damaged file is kept aside as `preset-ids.json.damaged`, the owner
//! is told once, and the ids are made again from the paths alone (`rebuilt`), so a plain id never lands on another file.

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
        // The plain id of a file that is gone: given back to this file of the same name.
        if map.get(&base).is_some_and(|old| !paths.contains(old)) {
            map.insert(base, p.clone());
            continue;
        }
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

/// The ids of `paths` from the paths alone (a damaged map): a name only one file has is its id, a name several files share gets the
/// hash of each path, so no plain id is guessed for one of them.
pub fn rebuilt(paths: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut map = BTreeMap::new();
    let mut sorted: Vec<&PathBuf> = paths.iter().collect();
    sorted.sort();
    sorted.dedup();
    for p in &sorted {
        let base = presets::model_id(p);
        let shared = sorted.iter().filter(|q| presets::model_id(q) == base).count() > 1;
        let mut id = if shared { format!("{base}-{}", path_hash(p, 6)) } else { base.clone() };
        let mut len = 8;
        while map.contains_key(&id) {
            id = format!("{base}-{}", path_hash(p, len));
            len += 2;
        }
        map.insert(id, (*p).clone());
    }
    map
}

/// In `map`, the id of `from` names `to`, and an id `to` had is dropped; whether anything changed.
pub fn move_id(map: &mut BTreeMap<String, PathBuf>, from: &Path, to: &Path) -> bool {
    let Some(id) = map.iter().find(|(_, p)| *p == from).map(|(id, _)| id.clone()) else { return false };
    map.retain(|_, p| p != to);
    map.insert(id, to.to_path_buf());
    true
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
        let (mut map, before) = match std::fs::read(&file).map(|b| serde_json::from_slice::<BTreeMap<String, PathBuf>>(&b)) {
            Ok(Ok(m)) => (m.clone(), m),
            Ok(Err(e)) => {
                let aside = self.router_dir().join("preset-ids.json.damaged");
                let kept = std::fs::rename(&file, &aside).map(|()| format!("it was kept as {}", aside.display())).unwrap_or_else(|e| format!("it could not be kept aside: {e}"));
                let text = format!("The list of local model ids could not be read ({e}); {kept}. The ids were made again from the file paths: a name two files share now has a hash in its id.");
                tracing::warn!("{text}");
                let _ = self.events.send(kagent_core::protocol::AgentEvent::keyed_notice("warn", text, "local-models:preset-ids"));
                (rebuilt(&paths), BTreeMap::new())
            }
            Err(_) => (BTreeMap::new(), BTreeMap::new()),
        };
        let ids = stable_ids(&paths, &mut map);
        if map != before {
            let written = std::fs::create_dir_all(self.router_dir()).and_then(|()| kagent_core::atomic::write_with(&file, &serde_json::to_vec_pretty(&map).unwrap_or_default(), kagent_core::atomic::Options::PRIVATE));
            if let Err(e) = written {
                tracing::warn!("the preset ids could not be kept in {}: {e}", file.display());
            }
        }
        ids.into_iter().zip(paths).collect()
    }

    /// The Move put the file at `to`: the id that named `from` names `to` (every setting that names the id stays); an id `to` got
    /// meanwhile is dropped. Nothing when no id names `from`.
    pub(crate) fn move_preset_id(&self, from: &Path, to: &Path) {
        let _one = self.ids_lock.lock().unwrap();
        let file = self.ids_file();
        let Some(mut map) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<BTreeMap<String, PathBuf>>(&b).ok()) else { return };
        if !move_id(&mut map, from, to) {
            return;
        }
        if let Err(e) = kagent_core::atomic::write_with(&file, &serde_json::to_vec_pretty(&map).unwrap_or_default(), kagent_core::atomic::Options::PRIVATE) {
            tracing::warn!("preset-ids.json could not follow a moved file: {e}");
        }
    }

    /// The ids the router WOULD give `extra` (files that do not exist yet) next to the library's: `stable_ids` on a copy of the map, and
    /// nothing is written (the preview of section 13D.2). The real id is read after the files exist.
    pub(crate) fn predict_ids(&self, extra: &[PathBuf]) -> Vec<String> {
        let mut paths: Vec<PathBuf> = self.found().into_iter().filter(|f| !presets::is_later_shard(&f.path)).map(|f| f.path).collect();
        for p in extra {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        let mut map = std::fs::read(self.ids_file()).ok().and_then(|b| serde_json::from_slice::<BTreeMap<String, PathBuf>>(&b).ok()).unwrap_or_default();
        let ids = stable_ids(&paths, &mut map);
        extra.iter().map(|e| paths.iter().position(|p| p == e).map(|i| ids[i].clone()).unwrap_or_default()).collect()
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
        // The first file is gone: the other keeps its own id, and the plain id waits for a file of that name.
        let ids = stable_ids(std::slice::from_ref(&b), &mut m1);
        assert_eq!(ids, vec![format!("qwen-{}", path_hash(&b, 6))], "a known file never changes its id");
        assert_eq!(m1.get("qwen"), Some(&a), "nothing else answers to the plain id meanwhile");
        // The file moved (or was downloaded again) to a new folder: it gets the plain id back.
        let c = p("/disk/three/qwen.gguf");
        let ids = stable_ids(&[b.clone(), c.clone()], &mut m1);
        assert_eq!(ids, vec![format!("qwen-{}", path_hash(&b, 6)), "qwen".to_string()]);
        // An id with a hash belongs to its path only: b gone and back elsewhere gets a new hash.
        let d = p("/disk/four/qwen.gguf");
        let ids = stable_ids(&[c.clone(), d.clone()], &mut m1);
        assert_eq!(ids, vec!["qwen".to_string(), format!("qwen-{}", path_hash(&d, 6))]);
        // Kept: the same files again give the same ids.
        assert_eq!(stable_ids(&[d.clone(), c.clone()], &mut m1), vec![ids[1].clone(), ids[0].clone()]);
    }

    #[test]
    fn the_hash_grows_when_even_the_suffix_is_taken() {
        let x = p("/m/a/x.gguf");
        let mut map = BTreeMap::from([("x".to_string(), p("/other/x.gguf")), (format!("x-{}", path_hash(&x, 6)), p("/third/x.gguf"))]);
        assert_eq!(stable_ids(&[p("/other/x.gguf"), p("/third/x.gguf"), x.clone()], &mut map)[2], format!("x-{}", path_hash(&x, 8)));
    }

    #[test]
    fn a_rebuild_gives_a_plain_id_only_to_a_name_one_file_has() {
        let (a, b, c) = (p("/d/one/qwen.gguf"), p("/d/two/qwen.gguf"), p("/d/gemma.gguf"));
        let m = rebuilt(&[b.clone(), c.clone(), a.clone()]);
        assert_eq!(m, rebuilt(&[a.clone(), b.clone(), c.clone()]), "the order found does not matter");
        assert_eq!(m.get("gemma"), Some(&c));
        assert_eq!(m.get(&format!("qwen-{}", path_hash(&a, 6))), Some(&a));
        assert_eq!(m.get(&format!("qwen-{}", path_hash(&b, 6))), Some(&b));
        assert!(!m.contains_key("qwen"), "no file is guessed to be the one that had the plain id");
    }
}
