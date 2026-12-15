//! The usage scan of the Disk page (docs/specs/health.md section 7): sizes of a folder under the home as a tree to a depth, and the
//! largest folders and files. Blocks actually used; never follows a symlink; never leaves the scan root's file system; skips
//! other users' entries and virtual file systems; a time limit and a cancel flag. `Probe` is the seam: the tests fake the device
//! and the owner of a path, because they cannot mount a file system or be another user.

use std::collections::BinaryHeap;
use std::cmp::Reverse;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// What a path is on: its device and its owner. The real one reads the metadata.
pub trait Probe: Send + Sync {
    fn dev(&self, _path: &Path, m: &Metadata) -> u64 {
        m.dev()
    }
    fn uid(&self, _path: &Path, m: &Metadata) -> u32 {
        m.uid()
    }
}

pub struct RealProbe;
impl Probe for RealProbe {}

#[derive(Debug, Clone)]
pub struct Options {
    /// Levels of the tree below the root that are kept (1 to 4).
    pub depth: usize,
    pub limit: Duration,
    /// Rows of each list.
    pub top: usize,
    /// Children kept per folder; the rest is one "other" row.
    pub max_children: usize,
    /// Only entries of this user are read (`None`: every owner).
    pub only_uid: Option<u32>,
    /// Mount points of virtual file systems: not entered.
    pub virtual_mounts: Vec<PathBuf>,
}

impl Options {
    pub fn new(depth: usize) -> Self {
        Self { depth: depth.clamp(1, 4), limit: Duration::from_secs(90), top: 20, max_children: 24, only_uid: None, virtual_mounts: vec![] }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub dir: bool,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Skipped {
    pub path: String,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub root: String,
    pub tree: Node,
    pub top_dirs: Vec<Item>,
    pub top_files: Vec<Item>,
    pub entries: u64,
    pub unreadable: u64,
    pub skipped: Vec<Skipped>,
    pub skipped_count: u64,
    /// The time limit or a cancel cut the walk: every number is a lower bound.
    pub partial: bool,
    pub took_ms: u64,
}

/// Progress, readable from another thread while the walk runs.
#[derive(Default)]
pub struct Progress {
    pub entries: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
}

struct Walk<'a> {
    opts: &'a Options,
    probe: &'a dyn Probe,
    progress: &'a Progress,
    dev: u64,
    deadline: Instant,
    cut: bool,
    entries: u64,
    unreadable: u64,
    skipped: Vec<Skipped>,
    skipped_count: u64,
    dirs: BinaryHeap<Reverse<(u64, String)>>,
    files: BinaryHeap<Reverse<(u64, String)>>,
}

fn keep(heap: &mut BinaryHeap<Reverse<(u64, String)>>, top: usize, bytes: u64, path: &Path) {
    if heap.len() < top || heap.peek().is_some_and(|Reverse((b, _))| bytes > *b) {
        heap.push(Reverse((bytes, path.display().to_string())));
        if heap.len() > top {
            heap.pop();
        }
    }
}

fn sorted(heap: BinaryHeap<Reverse<(u64, String)>>) -> Vec<Item> {
    let mut v: Vec<Item> = heap.into_iter().map(|Reverse((bytes, path))| Item { path, bytes }).collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    v
}

fn blocks_bytes(m: &Metadata) -> u64 {
    m.blocks() * 512
}

impl Walk<'_> {
    fn skip(&mut self, path: &Path, reason: &'static str) {
        self.skipped_count += 1;
        if self.skipped.len() < 20 {
            self.skipped.push(Skipped { path: path.display().to_string(), reason });
        }
    }

    fn stop(&mut self) -> bool {
        if !self.cut && (self.progress.cancel.load(Ordering::Relaxed) || (self.entries.is_multiple_of(256) && Instant::now() > self.deadline)) {
            self.cut = true;
        }
        self.cut
    }

    /// One folder: its size, and (while `levels` is left) its tree node.
    fn dir(&mut self, path: &Path, own: &Metadata, levels: usize, want_node: bool) -> (u64, u64, Option<Node>) {
        let mut bytes = blocks_bytes(own);
        let mut files = 1u64;
        let mut kids: Vec<Node> = Vec::new();
        match std::fs::read_dir(path) {
            Err(_) => self.unreadable += 1,
            Ok(rd) => {
                if let Ok(mut c) = self.progress.current.lock() {
                    *c = path.display().to_string();
                }
                for e in rd.flatten() {
                    if self.stop() {
                        break;
                    }
                    let p = e.path();
                    let Ok(m) = std::fs::symlink_metadata(&p) else {
                        self.unreadable += 1;
                        continue;
                    };
                    self.entries += 1;
                    self.progress.entries.store(self.entries, Ordering::Relaxed);
                    if self.probe.dev(&p, &m) != self.dev {
                        self.skip(&p, "another file system");
                        continue;
                    }
                    if self.opts.only_uid.is_some_and(|u| self.probe.uid(&p, &m) != u) {
                        self.skip(&p, "another user's");
                        continue;
                    }
                    if self.opts.virtual_mounts.iter().any(|v| p.starts_with(v)) {
                        self.skip(&p, "a virtual file system");
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().into_owned();
                    let (b, f, node) = if m.is_dir() {
                        let (b, f, n) = self.dir(&p, &m, levels.saturating_sub(1), levels > 0);
                        keep(&mut self.dirs, self.opts.top, b, &p);
                        (b, f, n)
                    } else {
                        // A file, or a symlink counted as itself (a link is never followed).
                        let b = blocks_bytes(&m);
                        if m.is_file() {
                            keep(&mut self.files, self.opts.top, b, &p);
                        }
                        (b, 1, (levels > 0).then(|| Node { name, path: p.display().to_string(), bytes: b, files: 1, dir: false, children: vec![] }))
                    };
                    self.progress.bytes.fetch_add(b, Ordering::Relaxed);
                    bytes += b;
                    files += f;
                    if let Some(n) = node {
                        kids.push(n);
                    }
                }
            }
        }
        // The progress counts a folder's files once, in the loop; the folder's own blocks are in `bytes`.
        let node = want_node.then(|| {
            kids.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
            if kids.len() > self.opts.max_children {
                let rest = kids.split_off(self.opts.max_children);
                kids.push(Node { name: format!("(other: {} items)", rest.len()), path: path.display().to_string(), bytes: rest.iter().map(|n| n.bytes).sum(), files: rest.iter().map(|n| n.files).sum(), dir: false, children: vec![] });
            }
            Node { name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string()), path: path.display().to_string(), bytes, files, dir: true, children: kids }
        });
        (bytes, files, node)
    }
}

/// Scan `root` (a folder). Cancelled or timed out: what was read, `partial: true`.
pub fn scan(root: &Path, opts: &Options, probe: &dyn Probe, progress: &Progress) -> Result<Usage, String> {
    let started = Instant::now();
    let meta = std::fs::symlink_metadata(root).map_err(|e| format!("cannot read {}: {e}", root.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let mut w = Walk {
        opts,
        probe,
        progress,
        dev: probe.dev(root, &meta),
        deadline: started + opts.limit,
        cut: false,
        entries: 0,
        unreadable: 0,
        skipped: vec![],
        skipped_count: 0,
        dirs: BinaryHeap::new(),
        files: BinaryHeap::new(),
    };
    let (bytes, files, node) = w.dir(root, &meta, opts.depth, true);
    let mut tree = node.unwrap_or(Node { name: root.display().to_string(), path: root.display().to_string(), bytes, files, dir: true, children: vec![] });
    tree.name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
    Ok(Usage { root: root.display().to_string(), tree, top_dirs: sorted(w.dirs), top_files: sorted(w.files), entries: w.entries, unreadable: w.unreadable, skipped: w.skipped, skipped_count: w.skipped_count, partial: w.cut, took_ms: started.elapsed().as_millis() as u64 })
}

/// The mount points of the virtual file systems of `/proc/self/mounts`.
pub fn virtual_mounts(mounts: &str) -> Vec<PathBuf> {
    const VIRTUAL: [&str; 17] = ["proc", "sysfs", "devtmpfs", "devpts", "cgroup", "cgroup2", "securityfs", "debugfs", "tracefs", "configfs", "bpf", "pstore", "fusectl", "autofs", "mqueue", "binfmt_misc", "fuse.portal"];
    mounts.lines().filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() >= 3 && (VIRTUAL.contains(&f[2]) || f[2] == "fuse.gvfsd-fuse")).then(|| PathBuf::from(f[1].replace("\\040", " ")))
    }).collect()
}

/// A root for the scan: the home or a folder below it, after resolving symlinks.
pub fn resolve_root(path: Option<&str>, home: &Path) -> Result<PathBuf, String> {
    let home = home.canonicalize().map_err(|e| format!("the home folder cannot be read: {e}"))?;
    let want = match path.filter(|p| !p.is_empty()) {
        Some(p) => Path::new(p).canonicalize().map_err(|e| format!("{p}: {e}"))?,
        None => home.clone(),
    };
    if !want.starts_with(&home) {
        return Err(format!("{} is not under the home folder: the usage view scans the home only", want.display()));
    }
    if !want.is_dir() {
        return Err(format!("{} is not a folder", want.display()));
    }
    Ok(want)
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
