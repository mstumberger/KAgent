//! A bounded walk for the groups that look for files: a deadline, a cancel flag, a cap on entries, one file system, no symlink followed.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::Budget;

/// The most directory entries one walk reads.
pub const MAX_ENTRIES: usize = 200_000;

#[derive(Debug, Default)]
pub struct WalkEnd {
    pub partial: Option<&'static str>,
    pub entries: usize,
}

pub enum Visit {
    Go,
    /// Do not enter this directory.
    Skip,
}

/// Walk `root` to `max_depth` (1 = its children). `visit` gets every entry (a symlink is passed as itself, never entered) with its
/// metadata and depth, and says whether to enter a directory.
pub fn walk(root: &Path, max_depth: usize, budget: &Budget, visit: &mut dyn FnMut(&Path, &std::fs::Metadata, usize) -> Visit) -> WalkEnd {
    let mut end = WalkEnd::default();
    let Ok(rm) = std::fs::symlink_metadata(root) else { return end };
    let dev = rm.dev();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if let Some(why) = budget.stop() {
            end.partial = Some(why);
            break;
        }
        if depth >= max_depth {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            end.entries += 1;
            if end.entries > MAX_ENTRIES {
                end.partial = Some("entry limit");
                return end;
            }
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.dev() != dev {
                continue;
            }
            let go = matches!(visit(&p, &m, depth + 1), Visit::Go);
            if m.is_dir() && go {
                stack.push((p, depth + 1));
            }
        }
    }
    end
}

/// The newest modification time inside `path` (itself and its children, `depth` levels), unix seconds; `None` when it holds nothing.
pub fn newest_mtime(path: &Path, depth: usize, budget: &Budget) -> Option<i64> {
    let mut newest = std::fs::symlink_metadata(path).ok().map(|m| m.mtime());
    walk(path, depth, budget, &mut |_, m, _| {
        newest = newest.max(Some(m.mtime()));
        Visit::Go
    });
    newest
}

/// The newest access or modification time inside `path`.
pub fn newest_use(path: &Path, depth: usize, budget: &Budget) -> Option<i64> {
    let mut newest = std::fs::symlink_metadata(path).ok().map(|m| m.mtime().max(m.atime()));
    walk(path, depth, budget, &mut |_, m, _| {
        newest = newest.max(Some(m.mtime().max(m.atime())));
        Visit::Go
    });
    newest
}
