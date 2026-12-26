//! The bounded walk of a folder of KAgent's own (`<previous>/kagent`, a trained model's folder) for the Move's plan: regular files only,
//! never through a link (a link is listed as skipped), at most `DEPTH` levels and `ENTRY_CAP` entries. Names read here are data.

use std::path::{Path, PathBuf};

/// How deep below the walked folder: `kagent/ocr/models/ocria-nano/runtime/<file>` is five.
pub const DEPTH: usize = 6;
pub const ENTRY_CAP: usize = 20_000;

#[derive(Debug, Default)]
pub struct Walked {
    pub files: Vec<PathBuf>,
    /// Paths that are not moved, with why.
    pub skipped: Vec<(PathBuf, String)>,
    pub cut: bool,
}

/// The regular files under `dir` that `skip` does not name (`skip` answers why a path is left out).
pub fn files(dir: &Path, skip: &dyn Fn(&Path) -> Option<&'static str>) -> Walked {
    let mut w = Walked::default();
    let mut seen = 0usize;
    go(dir, 0, skip, &mut seen, &mut w);
    w
}

fn go(dir: &Path, depth: usize, skip: &dyn Fn(&Path) -> Option<&'static str>, seen: &mut usize, w: &mut Walked) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if *seen >= ENTRY_CAP {
            w.cut = true;
            return;
        }
        *seen += 1;
        let p = e.path();
        if let Some(why) = skip(&p) {
            w.skipped.push((p, why.into()));
            continue;
        }
        // The entry's own type: a link is never followed.
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() {
            w.skipped.push((p, "a link: only regular files are moved".into()));
        } else if t.is_dir() {
            if depth + 1 < DEPTH {
                go(&p, depth + 1, skip, seen, w);
            } else {
                w.skipped.push((p, "deeper than the Move looks".into()));
            }
        } else if t.is_file() {
            w.files.push(p);
        } else {
            w.skipped.push((p, "not a regular file".into()));
        }
    }
}

/// Why a file found is not moved by its name alone: unfinished downloads and temps.
pub fn unfinished(p: &Path) -> Option<&'static str> {
    let name = p.file_name()?.to_string_lossy();
    [".part", ".moving", ".migrating"].iter().any(|x| name.ends_with(x)).then_some("an unfinished file (a download or a move that did not end)")
}
