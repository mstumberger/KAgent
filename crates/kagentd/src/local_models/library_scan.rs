//! The library scan (local-models.md section 9): the `.gguf` files under a folder to depth 3, never through a link, projectors apart.
//! What the scan finds is only a candidate: `LocalModels::found` admits each through the models folder (`models-folder.md` section 3).

use std::path::{Path, PathBuf};

use serde::Serialize;

/// How deep a folder is searched: `<dir>/<author>/<repo>/<file>`.
const DEPTH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// Under the models folder.
    Downloaded,
    /// A file or folder the owner pointed at.
    Disk,
}

/// A model file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub source: Source,
    /// A projector (`mmproj`) file sits next to it: the model reads images.
    pub has_projector: bool,
}

pub(crate) fn is_gguf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

fn is_projector(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().contains("mmproj"))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < DEPTH {
            walk(&p, depth + 1, out);
        } else if t.is_file() && is_gguf(&p) {
            out.push(p);
        }
    }
}

/// Every `.gguf` under `dir` (a folder, depth 3) or `dir` itself (a file); projector files are not models.
pub fn scan(root: &Path, source: Source) -> Vec<Found> {
    let mut files = Vec::new();
    if root.is_file() {
        if is_gguf(root) {
            files.push(root.to_path_buf());
        }
    } else {
        walk(root, 0, &mut files);
    }
    let projectors: Vec<PathBuf> = files.iter().filter(|p| is_projector(p)).cloned().collect();
    files
        .into_iter()
        .filter(|p| !is_projector(p))
        .map(|p| {
            let has_projector = projectors.iter().any(|m| m.parent() == p.parent());
            Found { path: p, source, has_projector }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_scanned_three_levels_deep_and_projectors_are_not_models() {
        let d = tempfile::tempdir().unwrap();
        let deep = d.path().join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("m-Q4.gguf"), b"x").unwrap();
        std::fs::write(deep.join("m.mmproj-f16.gguf"), b"x").unwrap();
        std::fs::write(deep.join("notes.txt"), b"x").unwrap();
        std::fs::write(d.path().join("top.GGUF"), b"x").unwrap();
        let too_deep = d.path().join("a/b/c/d");
        std::fs::create_dir_all(&too_deep).unwrap();
        std::fs::write(too_deep.join("lost.gguf"), b"x").unwrap();
        let found = scan(d.path(), Source::Downloaded);
        let names: Vec<_> = found.iter().map(|f| f.path.file_name().unwrap().to_str().unwrap().to_string()).collect();
        assert_eq!(names, vec!["m-Q4.gguf", "top.GGUF"], "{names:?}");
        assert!(found[0].has_projector && !found[1].has_projector);
        assert_eq!(scan(&deep.join("m-Q4.gguf"), Source::Disk).len(), 1, "a file is itself");
        assert!(scan(&deep.join("notes.txt"), Source::Disk).is_empty());
        assert!(scan(&d.path().join("missing"), Source::Disk).is_empty());
    }
}
