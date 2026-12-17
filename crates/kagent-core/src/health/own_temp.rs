//! KAgent's own temp files, the only thing the weekly check removes (docs/specs/health.md section 9.4). Two kinds of path and nothing else:
//! `kagent-*` entries directly in a RAM-backed folder, and files directly in `<data>/ocr/tmp/`; each not younger than 24 hours. A link is
//! removed as a link and never followed; the list comes from the directory listing, never from input.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::procfs::Holders;
use super::walk;

/// Nothing younger than this is removed.
pub const MIN_AGE_SECS: i64 = 86_400;
const PREFIX: &str = "kagent-";

/// Where to look; everything is injected so a test runs on temporary folders.
pub struct Spec<'a> {
    pub ram_roots: &'a [PathBuf],
    pub ocr_tmp: Option<&'a Path>,
    pub proc_root: &'a Path,
    pub uid: u32,
    /// Unix seconds.
    pub now: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    /// Entries that matched a row but were kept, with the reason.
    pub kept: Vec<String>,
}

impl Removed {
    pub fn line(&self) -> Option<String> {
        (!self.paths.is_empty()).then(|| format!("removed {} of KAgent's own temp files ({})", self.paths.len(), super::parse::human(self.bytes)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Ram,
    OcrTmp,
}

/// The newest modification time of an entry and of everything inside it; links are looked at, never entered. `None` when something inside is
/// on another file system (the entry is kept whole).
fn newest(path: &Path, dev: u64) -> Option<i64> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if m.dev() != dev {
        return None;
    }
    let mut newest = m.mtime();
    if m.file_type().is_dir() {
        for e in std::fs::read_dir(path).ok()?.flatten() {
            newest = newest.max(self::newest(&e.path(), dev)?);
        }
    }
    Some(newest)
}

fn candidates(spec: &Spec) -> Vec<(PathBuf, PathBuf, Row)> {
    let mut out = Vec::new();
    for root in spec.ram_roots {
        let Ok(rd) = std::fs::read_dir(root) else { continue };
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(PREFIX) {
                out.push((e.path(), root.clone(), Row::Ram));
            }
        }
    }
    if let Some(dir) = spec.ocr_tmp {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                out.push((e.path(), dir.to_path_buf(), Row::OcrTmp));
            }
        }
    }
    out
}

/// Remove what the two rows allow; report what went and what stayed.
pub fn clean(spec: &Spec) -> Removed {
    let list = candidates(spec);
    let holders = if list.iter().any(|c| c.2 == Row::Ram) { Holders::read(spec.proc_root) } else { Holders::default() };
    let mut done = Removed::default();
    for (path, root, row) in list {
        let shown = path.display().to_string();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let is_link = meta.file_type().is_symlink();
        // The parent, once resolved, is the folder of the row: nothing is reached through a link in the path above it.
        match (std::fs::canonicalize(path.parent().unwrap_or(&root)), std::fs::canonicalize(&root)) {
            (Ok(a), Ok(b)) if a == b => {}
            _ => {
                done.kept.push(format!("{shown}: resolves outside its folder"));
                continue;
            }
        }
        if row == Row::OcrTmp && meta.file_type().is_dir() {
            done.kept.push(format!("{shown}: a folder, only files are removed here"));
            continue;
        }
        if row == Row::Ram && meta.uid() != spec.uid {
            done.kept.push(format!("{shown}: not the owner's"));
            continue;
        }
        let root_dev = std::fs::metadata(&root).map(|m| m.dev()).unwrap_or(meta.dev());
        if !is_link && meta.dev() != root_dev {
            done.kept.push(format!("{shown}: on another file system"));
            continue;
        }
        let Some(newest) = (if is_link { Some(meta.mtime()) } else { newest(&path, root_dev) }) else {
            done.kept.push(format!("{shown}: holds another file system"));
            continue;
        };
        if spec.now - newest < MIN_AGE_SECS {
            done.kept.push(format!("{shown}: younger than 24 hours"));
            continue;
        }
        if row == Row::Ram && !is_link && !holders.holding(&path).is_empty() {
            done.kept.push(format!("{shown}: a process holds it"));
            continue;
        }
        let bytes = if is_link { 0 } else { walk::size_of(&path, None).bytes };
        let removed = if meta.file_type().is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        match removed {
            Ok(()) => {
                done.bytes += bytes;
                done.paths.push(path);
            }
            // Gone while it was being removed: not an error.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => done.kept.push(format!("{shown}: {e}")),
        }
    }
    done
}
