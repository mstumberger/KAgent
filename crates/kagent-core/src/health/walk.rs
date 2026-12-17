//! Folder sizes by a walk that never follows a symlink and never crosses into another filesystem.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::model::SizedPath;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
    /// The deadline cut the walk: the numbers are a lower bound.
    pub partial: bool,
}

/// The size of a file or a folder (blocks actually used). A symlink counts as itself.
pub fn size_of(path: &Path, deadline: Option<Instant>) -> Size {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return Size::default() };
    let dev = meta.dev();
    let mut total = Size::default();
    let mut stack = vec![(path.to_path_buf(), meta)];
    while let Some((p, m)) = stack.pop() {
        if deadline.is_some_and(|d| Instant::now() > d) {
            total.partial = true;
            break;
        }
        total.bytes += m.blocks() * 512;
        total.files += 1;
        if m.is_dir() && m.dev() == dev {
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    if let Ok(cm) = std::fs::symlink_metadata(e.path()) {
                        stack.push((e.path(), cm));
                    }
                }
            }
        }
    }
    total
}

/// The folders of `root` `depth` levels down (1 = its children) by size, largest first, `limit` rows.
pub fn largest(root: &Path, depth: usize, limit: usize, deadline: Instant) -> (Vec<SizedPath>, bool) {
    let mut level: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut found: Vec<SizedPath> = Vec::new();
    let mut partial = false;
    for _ in 0..depth {
        let mut next = Vec::new();
        for dir in &level {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if !e.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let s = size_of(&p, Some(deadline));
                partial |= s.partial;
                found.push(SizedPath { path: p.clone(), bytes: s.bytes });
                next.push(p);
                if Instant::now() > deadline {
                    partial = true;
                    break;
                }
            }
        }
        level = next;
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    found.truncate(limit);
    (found, partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn counts_files_and_does_not_follow_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("big"), vec![1u8; 1 << 20]).unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        std::fs::write(d.path().join("a/f"), vec![1u8; 8192]).unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("a/link")).unwrap();
        let s = size_of(&d.path().join("a"), None);
        assert!(s.bytes >= 8192 && s.bytes < 1 << 20, "{s:?}");
        let (rows, partial) = largest(d.path(), 1, 5, Instant::now() + Duration::from_secs(5));
        assert!(!partial && rows.len() == 1 && rows[0].path.ends_with("a"));
    }

    #[test]
    fn an_expired_deadline_says_partial() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        let (_, partial) = largest(d.path(), 1, 5, Instant::now() - Duration::from_secs(1));
        assert!(partial);
    }
}
