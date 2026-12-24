//! "Find duplicate model files" (models-folder.md section 7, health.md section 7): the model files of the models folder that are stored
//! more than once. READ ONLY by construction: files are opened for reading through the guard (`ModelsRoot::admit`), nothing is renamed,
//! removed, linked or written, and the result offers no action. Size first, then SHA-256 of the files whose size occurs for more than one
//! inode; two names of one inode (hard links) are "one file, several names", never wasted space. Names found on disk are data.

use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::models_folder::{scan, ModelsRoot, Want};

/// File kinds that are models (plan part 10): GGUF, and `.bin` / `.onnx` (speech and OCR packages).
const KINDS: [&str; 3] = ["gguf", "bin", "onnx"];
/// One read of a file: a cancel takes effect within one chunk.
const CHUNK: usize = 1 << 20;
/// The walk may run longer than the library's (it is the owner's click, off the async runtime).
const WALK_TIME: Duration = Duration::from_secs(60);

fn is_model(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// One name of a file, tagged KAgent's (under `<root>/kagent/`) or foreign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Name {
    pub path: String,
    pub own: bool,
}

/// One file (one inode) with all its names found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub names: Vec<Name>,
}

/// Several files with the same size and the same SHA-256: the bytes are stored `copies.len()` times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub size_bytes: u64,
    pub sha256: String,
    pub copies: Vec<Stored>,
    pub wasted_bytes: u64,
}

/// One file with several names (hard links): stored once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    pub size_bytes: u64,
    pub names: Vec<Name>,
}

/// A root that was not searched, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub groups: Vec<Group>,
    pub linked: Vec<Linked>,
    pub skipped: Vec<Skipped>,
    /// Files left out or limits met, one sentence each.
    pub notes: Vec<String>,
    pub wasted_bytes: u64,
    pub files: u64,
    pub cancelled: bool,
}

/// A place to search: a root that is ready, or one that is not (and why).
pub enum Root {
    Ready(ModelsRoot),
    Unavailable { path: String, reason: String },
}

/// Progress, read by the page while the search runs.
#[derive(Default)]
pub struct Progress {
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    pub files_total: AtomicU64,
    pub files_done: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
}

#[derive(Clone)]
struct Seen {
    path: PathBuf,
    own: bool,
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
}

fn stamp(m: &std::fs::Metadata) -> (i64, i64) {
    (m.mtime(), m.mtime_nsec())
}

/// SHA-256 of `file`, one chunk at a time; `None` when cancelled. Reads only.
fn hash(mut file: &std::fs::File, p: &Progress) -> std::io::Result<Option<String>> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        if p.cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = match file.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            return Ok(Some(hex(&h.finalize())));
        }
        h.update(&buf[..n]);
        p.done_bytes.fetch_add(n as u64, Ordering::Relaxed);
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The model files under one ready root, each admitted by the guard; a refusal or a vanished file is a note.
fn collect(root: &ModelsRoot, rep: &mut Report) -> Vec<Seen> {
    let walked = scan::walk_root_with(root.real(), &is_model, scan::ENTRY_CAP, WALK_TIME);
    if walked.cut {
        rep.notes.push(format!("{}: the folder was searched in part (too many entries or too long); some files may be missing from the list.", root.path().display()));
    }
    let mut out = Vec::new();
    for (path, _) in walked.files {
        let shown = path.display();
        match root.admit(&path, Want::File) {
            Ok(a) => match a.handle.metadata() {
                Ok(m) => out.push(Seen { path: a.real, own: a.own, dev: a.dev, ino: a.ino, size: m.len(), mtime: stamp(&m) }),
                Err(e) => rep.notes.push(format!("{shown} was left out: it could not be read ({e}).")),
            },
            Err(r) => rep.notes.push(format!("{shown} was left out: {r}")),
        }
    }
    out
}

/// Search `roots`. Blocking and long: call it on a thread of its own, never on the async runtime's workers.
pub fn search(roots: Vec<Root>, p: &Progress) -> Report {
    search_with(roots, p, &|_| {})
}

/// `before_read` runs just before each file is opened for hashing (tests change the folder there).
pub(super) fn search_with(roots: Vec<Root>, p: &Progress, before_read: &dyn Fn(&Path)) -> Report {
    let mut rep = Report::default();
    let mut seen: Vec<(usize, Seen)> = Vec::new();
    let mut ready: Vec<ModelsRoot> = Vec::new();
    for r in roots {
        match r {
            Root::Unavailable { path, reason } => rep.skipped.push(Skipped { path, reason }),
            Root::Ready(root) => match root.still() {
                Err(u) => rep.skipped.push(Skipped { path: root.path().display().to_string(), reason: u.to_string() }),
                Ok(()) => {
                    let i = ready.len();
                    seen.extend(collect(&root, &mut rep).into_iter().map(|s| (i, s)));
                    ready.push(root);
                }
            },
        }
    }
    rep.files = seen.len() as u64;
    // One entry per inode (a file system id and an inode), with all its names.
    let mut inodes: BTreeMap<(u64, u64), Vec<(usize, Seen)>> = BTreeMap::new();
    for (i, s) in seen {
        inodes.entry((s.dev, s.ino)).or_default().push((i, s));
    }
    let mut by_size: BTreeMap<u64, Vec<Vec<(usize, Seen)>>> = BTreeMap::new();
    for (_, names) in inodes {
        by_size.entry(names[0].1.size).or_default().push(names);
    }
    let names_of = |v: &[(usize, Seen)]| -> Vec<Name> {
        let mut n: Vec<Name> = v.iter().map(|(_, s)| Name { path: s.path.display().to_string(), own: s.own }).collect();
        n.sort_by(|a, b| a.path.cmp(&b.path));
        n
    };
    // Bytes to read: one name of each inode whose size occurs for more than one inode (an empty file is never read).
    let todo: Vec<&Vec<Vec<(usize, Seen)>>> = by_size.iter().filter(|(s, v)| **s > 0 && v.len() > 1).map(|(_, v)| v).collect();
    p.total_bytes.store(todo.iter().map(|v| v[0][0].1.size * v.len() as u64).sum(), Ordering::Relaxed);
    p.files_total.store(todo.iter().map(|v| v.len() as u64).sum(), Ordering::Relaxed);
    let mut in_group = std::collections::BTreeSet::new();
    'sizes: for copies in todo {
        let mut by_hash: BTreeMap<String, Vec<&Vec<(usize, Seen)>>> = BTreeMap::new();
        for names in copies {
            let (i, s) = &names[0];
            if let Ok(mut g) = p.current.lock() {
                *g = s.path.display().to_string();
            }
            before_read(&s.path);
            let Ok(a) = ready[*i].admit(&s.path, Want::File) else {
                rep.notes.push(format!("{} was left out: it vanished or changed while the search ran.", s.path.display()));
                p.files_done.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            let same = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), stamp(m)) == (s.dev, s.ino, s.size, s.mtime);
            if !a.handle.metadata().is_ok_and(|m| same(&m)) {
                rep.notes.push(format!("{} was left out: it changed while the search ran.", s.path.display()));
                p.files_done.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            match hash(&a.handle, p) {
                Ok(Some(h)) if a.handle.metadata().is_ok_and(|m| same(&m)) => by_hash.entry(h).or_default().push(names),
                Ok(Some(_)) => rep.notes.push(format!("{} was left out: it changed while the search ran.", s.path.display())),
                Ok(None) => {
                    rep.cancelled = true;
                    break 'sizes;
                }
                Err(e) => rep.notes.push(format!("{} was left out: it could not be read ({e}).", s.path.display())),
            }
            p.files_done.fetch_add(1, Ordering::Relaxed);
        }
        for (sha, same) in by_hash.into_iter().filter(|(_, v)| v.len() > 1) {
            let size = same[0][0].1.size;
            let mut stored: Vec<Stored> = same.iter().map(|n| Stored { names: names_of(n) }).collect();
            stored.sort_by(|a, b| a.names[0].path.cmp(&b.names[0].path));
            let wasted = size * (stored.len() as u64 - 1);
            rep.wasted_bytes += wasted;
            in_group.extend(same.iter().map(|n| (n[0].1.dev, n[0].1.ino)));
            rep.groups.push(Group { size_bytes: size, sha256: sha, copies: stored, wasted_bytes: wasted });
        }
    }
    // One file with several names, outside any duplicate group.
    for v in by_size.values().flatten().filter(|n| n.len() > 1 && !in_group.contains(&(n[0].1.dev, n[0].1.ino))) {
        rep.linked.push(Linked { size_bytes: v[0].1.size, names: names_of(v) });
    }
    rep.groups.sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes).then_with(|| a.copies[0].names[0].path.cmp(&b.copies[0].names[0].path)));
    rep.linked.sort_by(|a, b| a.names[0].path.cmp(&b.names[0].path));
    rep
}
