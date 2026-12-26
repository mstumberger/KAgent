//! The walk of the models folder (`models-folder.md` section 4): the one list of where model files may be, used by the library and the
//! Disk page. KAgent's own folders (`<root>/kagent/hf`, `from-ollama`, `trained`) and every other entry of the root (other programs'
//! folders) are walked to the same depth; regular files only, never through a link, hidden names skipped, with a cap on the entries read
//! and on the time, so a huge shared folder cannot hold a scan. Names found here are untrusted data: never interpreted.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// KAgent's own folder under the models folder.
pub const OWN: &str = "kagent";
/// How many folder levels below a base are searched: `<base>/<author>/<repo>/<file>`.
pub const DEPTH: usize = 3;
/// At most this many directory entries are read in one scan.
pub const ENTRY_CAP: usize = 20_000;
/// A scan stops after this long.
pub const TIME_CAP: Duration = Duration::from_secs(2);

/// What a scan found: the files with whether their place is KAgent's (under `<root>/kagent/`), and how far it got.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Walked {
    pub files: Vec<(PathBuf, bool)>,
    /// Directory entries read.
    pub entries: usize,
    /// The scan stopped at a cap: the folder was searched in part.
    pub cut: bool,
}

struct Budget {
    entries: usize,
    cap: usize,
    until: Instant,
    cut: bool,
}

impl Budget {
    /// One more entry; false (and `cut`) when a cap is reached.
    fn take(&mut self) -> bool {
        if self.entries >= self.cap || Instant::now() >= self.until {
            self.cut = true;
            return false;
        }
        self.entries += 1;
        true
    }
}

fn walk(dir: &Path, depth: usize, own: bool, b: &mut Budget, keep: &dyn Fn(&Path) -> bool, out: &mut Vec<(PathBuf, bool)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if !b.take() {
            return;
        }
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < DEPTH {
            walk(&p, depth + 1, own, b, keep, out);
        } else if t.is_file() && keep(&p) {
            out.push((p, own));
        }
    }
}

/// The files `keep` accepts under the models folder `root`: KAgent's own folders first, then every other entry of the root (the
/// `kagent` folder itself is read only through its three own folders, so nothing else in it is a model).
pub fn walk_root(root: &Path, keep: &dyn Fn(&Path) -> bool) -> Walked {
    walk_root_with(root, keep, ENTRY_CAP, TIME_CAP)
}

pub fn walk_root_with(root: &Path, keep: &dyn Fn(&Path) -> bool, cap: usize, time: Duration) -> Walked {
    let mut b = Budget { entries: 0, cap, until: Instant::now() + time, cut: false };
    let mut files = Vec::new();
    for sub in ["hf", "from-ollama", "trained"] {
        walk(&root.join(OWN).join(sub), 0, true, &mut b, keep, &mut files);
    }
    if let Ok(rd) = std::fs::read_dir(root) {
        let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_name() != OWN).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if !b.take() {
                break;
            }
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                walk(&p, 1, false, &mut b, keep, &mut files);
            } else if t.is_file() && keep(&p) {
                files.push((p, false));
            }
        }
    }
    Walked { files, entries: b.entries, cut: b.cut }
}

/// Whether `path` lies in one of KAgent's own folders: `<root>/kagent/...`.
pub fn is_own_place(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| rel.starts_with(OWN))
}
