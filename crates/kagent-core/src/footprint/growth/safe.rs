//! The only way the sweep touches the disk (docs/specs/footprint.md section 7.2): a root that is canonicalised once, folders listed with
//! `read_dir`, `symlink_metadata` everywhere (a symbolic link is never followed, counted or removed through), and a removal that checks
//! the file again at the moment it removes it.

use std::io;
use std::path::{Path, PathBuf};

/// Entries one walk may list, and its depth (a folder deeper than this is not entered).
pub const MAX_ENTRIES: usize = 100_000;
pub const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub len: u64,
    /// Unix seconds of the last modification.
    pub mtime: i64,
}

#[derive(Debug, Clone)]
pub struct Root {
    canon: PathBuf,
}

fn mtime_of(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

impl Root {
    /// The data folder, canonicalised. An error when it does not exist (nothing is swept then).
    pub fn new(data: &Path) -> io::Result<Self> {
        Ok(Self { canon: std::fs::canonicalize(data)? })
    }

    pub fn path(&self) -> &Path {
        &self.canon
    }

    /// A store folder `rel` (one name, or `a/b`): `Ok(None)` when it is not there, `Err(why)` when it is a symbolic link or not a
    /// folder inside the root, `Ok(Some(path))` for a real folder.
    pub fn store_dir(&self, rel: &str) -> Result<Option<PathBuf>, String> {
        if rel.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return Err(format!("{rel} is not a plain folder name"));
        }
        let mut at = self.canon.clone();
        for part in rel.split('/') {
            at.push(part);
            match std::fs::symlink_metadata(&at) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("{}: {e}", at.display())),
                Ok(m) if m.file_type().is_symlink() => return Err(format!("{} is a symbolic link: not swept", at.display())),
                Ok(m) if !m.is_dir() => return Err(format!("{} is not a folder", at.display())),
                Ok(_) => {}
            }
        }
        Ok(Some(at))
    }

    /// The regular files under `dir` (which must come from `store_dir` or a listing of one), to `depth` folders down. Symbolic links
    /// and everything that is neither file nor folder are left out.
    pub fn files(&self, dir: &Path, depth: usize) -> Vec<Entry> {
        let mut out = Vec::new();
        self.walk(dir, depth.min(MAX_DEPTH), &mut out);
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn walk(&self, dir: &Path, depth: usize, out: &mut Vec<Entry>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            if out.len() >= MAX_ENTRIES {
                return;
            }
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            let ft = m.file_type();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                out.push(Entry { path: e.path(), len: m.len(), mtime: mtime_of(&m) });
            } else if ft.is_dir() && depth > 0 {
                self.walk(&e.path(), depth - 1, out);
            }
        }
    }

    /// The names of the real folders directly under `dir` (symbolic links left out).
    pub fn subdirs(&self, dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()))
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    }

    /// Remove one regular file. It is looked at again here: not a symbolic link, a file, and its canonical parent is inside the root.
    pub fn remove(&self, e: &Entry) -> io::Result<()> {
        let m = std::fs::symlink_metadata(&e.path)?;
        if m.file_type().is_symlink() || !m.is_file() {
            return Err(io::Error::other(format!("{} is not a regular file any more", e.path.display())));
        }
        let parent = e.path.parent().ok_or_else(|| io::Error::other("no parent"))?;
        if !std::fs::canonicalize(parent)?.starts_with(&self.canon) {
            return Err(io::Error::other(format!("{} is outside the data folder", e.path.display())));
        }
        std::fs::remove_file(&e.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_neither_listed_nor_followed_nor_removed_through() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("precious"), "x").unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("shots")).unwrap();
        std::fs::write(data.join("shots/a.png"), "12345").unwrap();
        std::os::unix::fs::symlink(outside.path(), data.join("shots/link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("precious"), data.join("shots/file-link")).unwrap();
        let root = Root::new(&data).unwrap();
        let dir_ = root.store_dir("shots").unwrap().unwrap();
        let files = root.files(&dir_, 3);
        assert_eq!(files.iter().map(|e| e.path.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["a.png"]);
        // A removal of a link that was swapped in after the listing is refused.
        let fake = Entry { path: data.join("shots/file-link"), len: 1, mtime: 0 };
        assert!(root.remove(&fake).is_err());
        assert!(outside.path().join("precious").exists());
        // A folder that is a link is not a store.
        std::os::unix::fs::symlink(outside.path(), data.join("logs")).unwrap();
        assert!(root.store_dir("logs").unwrap_err().contains("symbolic link"));
        assert_eq!(root.store_dir("nothing").unwrap(), None);
        assert!(root.store_dir("../x").is_err() && root.store_dir("").is_err());
    }

    #[test]
    fn a_file_outside_the_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("f"), "x").unwrap();
        let root = Root::new(dir.path()).unwrap();
        assert!(root.remove(&Entry { path: other.path().join("f"), len: 1, mtime: 0 }).is_err());
        assert!(other.path().join("f").exists());
    }
}
