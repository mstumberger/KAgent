//! The snapshot of a run's protected paths (workflows.md section 31.3, security work): what the patterns match in a task's folder, by
//! hash. It does not use git, never follows a link out of the folder, never blocks on a FIFO, and what it cannot read is an error, never
//! "unchanged". Pure functions over a folder; they do disk work, so the engine calls them on a blocking thread.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::writeset::{self, RESERVED};
use crate::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};

/// Protected files at most; more is an error.
pub const MAX_FILES: usize = 5000;
/// Read-only binds of one sandboxed command at most (section 31.4).
pub const MAX_BINDS: usize = 500;
/// Names looked at, bytes hashed and folders inside folders at most.
const MAX_SEEN: usize = 500_000;
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 256;
const TOO_LARGE: &str = "the protected files are larger than 4 GiB together: narrow the patterns";

/// The protected paths of a folder: path to what was there (a hash, `link:<hash>`, `folder`, `absent`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Snapshot {
    #[serde(default)]
    pub entries: BTreeMap<String, String>,
}

/// The paths that differ between two snapshots: changed, new or gone.
pub fn changed(old: &Snapshot, new: &Snapshot) -> Vec<String> {
    let what = |s: &Snapshot, p: &str| s.entries.get(p).cloned().unwrap_or_else(|| "absent".into());
    let names: BTreeSet<&String> = old.entries.keys().chain(new.entries.keys()).collect();
    names.into_iter().filter(|p| what(old, p) != what(new, p)).cloned().collect()
}

/// `base` with what `fresh` (a snapshot of added patterns) knows and it does not. What the `old` patterns covered already (`now`: their
/// snapshot at the same moment, which names the links they pass through too) and is not in `base` came during the round: it stays out, so
/// it is still a violation.
pub fn grow(base: &mut Snapshot, old: &[String], now: &Snapshot, fresh: Snapshot) {
    for (path, what) in fresh.entries {
        if what == "folder" || !(writeset::matches_any(old, &path) || now.entries.contains_key(&path)) {
            base.entries.entry(path).or_insert(what);
        }
    }
}

/// One pattern, walked one name at a time: a bit per position of the pattern that the names so far can stand at.
struct Pattern {
    parts: Vec<String>,
}

impl Pattern {
    fn close(&self, mut at: u128) -> u128 {
        for (i, p) in self.parts.iter().enumerate() {
            if at & (1 << i) != 0 && p == "**" {
                at |= 1 << (i + 1);
            }
        }
        at
    }

    fn start(&self) -> u128 {
        self.close(1)
    }

    fn step(&self, at: u128, name: &str) -> u128 {
        let end = 1 << self.parts.len();
        // A pattern that is used up covers everything under it.
        let mut next = at & end;
        for (i, p) in self.parts.iter().enumerate().filter(|(i, _)| at & (1 << i) != 0) {
            if p == "**" {
                next |= 1 << i;
            } else if writeset::comp_eq(p, name) {
                next |= 1 << (i + 1);
            }
        }
        self.close(next)
    }

    fn covers(&self, at: u128) -> bool {
        at & (1 << self.parts.len()) != 0
    }
}

struct Walk {
    root: PathBuf,
    patterns: Vec<Pattern>,
    out: Snapshot,
    /// Collect what a sandbox binds read-only, in place of hashes: a protected folder is one entry and is not read.
    binds: Option<BTreeSet<PathBuf>>,
    seen: usize,
    probed: usize,
    /// Whether something protected lies in a folder entered at these positions: each asked once.
    holds: HashMap<((u64, u64), Vec<u128>), bool>,
    bytes: u64,
    /// The folders being read now with the positions they were entered at: the same pair again is a loop of links.
    open: Vec<((u64, u64), Vec<u128>)>,
}

/// A hash as the snapshot keeps it.
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A name that is not UTF-8 stays one name of its own.
fn shown(name: &std::ffi::OsStr) -> String {
    name.to_str().map_or_else(|| name.as_bytes().escape_ascii().to_string(), str::to_string)
}

/// Nothing is there: no such name, a file where a folder should be, or links that lead in a circle.
fn nothing(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) || e.raw_os_error() == Some(libc::ELOOP)
}

impl Walk {
    fn covered(&self, at: &[u128]) -> bool {
        self.patterns.iter().zip(at).any(|(p, a)| p.covers(*a))
    }

    fn step(&self, at: &[u128], name: &str) -> Vec<u128> {
        self.patterns.iter().zip(at).map(|(p, a)| p.step(*a, name)).collect()
    }

    fn unread(&self, path: &Path, e: &std::io::Error) -> String {
        format!("{} cannot be read: {e}", path.strip_prefix(&self.root).unwrap_or(path).display())
    }

    fn put(&mut self, path: String, what: String) -> Result<(), String> {
        if self.out.entries.len() >= MAX_FILES {
            return Err(format!("more than {MAX_FILES} files are protected: narrow the patterns"));
        }
        // Two names that are shown alike (one is not UTF-8) share an entry that holds both.
        self.out.entries.entry(path).and_modify(|v| *v = format!("{v}+{what}")).or_insert(what);
        Ok(())
    }

    /// In the walk for the binds: `path` (real) is bound. `false`: this walk hashes.
    fn bind(&mut self, path: &Path) -> Result<bool, String> {
        let Some(binds) = self.binds.as_mut() else { return Ok(false) };
        binds.insert(path.to_path_buf());
        if binds.len() > MAX_BINDS {
            return Err(format!("the protected paths need more than {MAX_BINDS} read-only binds: protect folders, not each file"));
        }
        Ok(true)
    }

    /// The hash of a file, with a mark when it is executable; what is not a regular file is named by its kind and never opened.
    fn file(&mut self, path: &Path, meta: &Metadata) -> Result<String, String> {
        if !meta.is_file() {
            let t = meta.file_type();
            let kind = if t.is_fifo() { "fifo" } else if t.is_socket() { "socket" } else { "device" };
            return Ok(format!("{kind}:{}", meta.rdev()));
        }
        let mut f = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path).map_err(|e| self.unread(path, &e))?;
        let now = f.metadata().map_err(|e| self.unread(path, &e))?;
        if !now.is_file() {
            return Err(format!("{} was replaced while it was read", path.display()));
        }
        // Over the cap by its size already: not read at all (a file that grows while it is read is caught in `sum`).
        if self.bytes.saturating_add(now.len()) > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let sum = self.sum(&mut f, path)?;
        Ok(if now.mode() & 0o111 != 0 { format!("x:{sum}") } else { sum })
    }

    fn sum(&mut self, f: &mut File, path: &Path) -> Result<String, String> {
        let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 64 * 1024]);
        loop {
            let n = match f.read(&mut buf) {
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(self.unread(path, &e)),
            };
            if n == 0 {
                return Ok(format!("{:x}", hasher.finalize()));
            }
            self.bytes += n as u64;
            if self.bytes > MAX_BYTES {
                return Err(TOO_LARGE.into());
            }
            hasher.update(&buf[..n]);
        }
    }

    /// The folder `dir` (a real path), known as `rel`, entered at the positions `at`.
    fn folder(&mut self, dir: &Path, rel: &str, at: &[u128]) -> Result<(), String> {
        let meta = match std::fs::symlink_metadata(dir) {
            Ok(m) => m,
            Err(e) if nothing(&e) => return Ok(()),
            Err(e) => return Err(self.unread(dir, &e)),
        };
        let here = ((meta.dev(), meta.ino()), at.to_vec());
        if self.open.contains(&here) {
            return Ok(());
        }
        if self.open.len() >= MAX_DEPTH {
            return Err(format!("the folders under {} are more than {MAX_DEPTH} deep", rel.chars().take(80).collect::<String>()));
        }
        let read = match std::fs::read_dir(dir).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
            Ok(r) => r,
            Err(e) if nothing(&e) => return Ok(()),
            Err(e) => return Err(self.unread(dir, &e)),
        };
        let mut names: Vec<_> = read.into_iter().map(|e| e.file_name()).collect();
        names.sort();
        self.open.push(here);
        for name in names {
            self.seen += 1;
            if self.seen > MAX_SEEN {
                return Err(format!("the patterns make KAgent look at more than {MAX_SEEN} names: narrow them"));
            }
            // The repository's own folder and the engine's at the top: no pattern covers them.
            if dir == self.root && RESERVED.iter().any(|r| name == *r) {
                continue;
            }
            let next = self.step(at, &name.to_string_lossy());
            if next.iter().all(|a| *a == 0) {
                continue;
            }
            let path = dir.join(&name);
            let known = if rel.is_empty() { shown(&name) } else { format!("{rel}/{}", shown(&name)) };
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if nothing(&e) => continue,
                Err(e) => return Err(self.unread(&path, &e)),
            };
            if meta.file_type().is_symlink() {
                self.link(&path, known, &next)?;
            } else if self.covered(&next) && self.bind(&path)? {
                continue;
            } else if meta.is_dir() {
                self.folder(&path, &known, &next)?;
            } else if self.covered(&next) {
                let what = self.file(&path, &meta)?;
                self.put(known, what)?;
            }
        }
        self.open.pop();
        Ok(())
    }

    /// Whether a protected name lies in the folder `dir` when it is entered at the positions `at`. No file is read and no link followed: one
    /// that leads on to a folder counts as if there were.
    fn holds(&mut self, dir: &Path, at: &[u128], depth: usize) -> Result<bool, String> {
        let meta = match std::fs::symlink_metadata(dir) {
            Ok(m) => m,
            Err(e) if nothing(&e) => return Ok(false),
            Err(e) => return Err(self.unread(dir, &e)),
        };
        let here = ((meta.dev(), meta.ino()), at.to_vec());
        if let Some(known) = self.holds.get(&here) {
            return Ok(*known);
        }
        if depth >= MAX_DEPTH {
            return Err(format!("the folders of the project are more than {MAX_DEPTH} deep"));
        }
        let read = match std::fs::read_dir(dir).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
            Ok(r) => r,
            Err(e) if nothing(&e) => return Ok(false),
            Err(e) => return Err(self.unread(dir, &e)),
        };
        let mut found = false;
        for entry in read {
            self.probed += 1;
            if self.probed > MAX_SEEN {
                return Err(format!("the patterns make KAgent look at more than {MAX_SEEN} names behind links: narrow them"));
            }
            let name = entry.file_name();
            if dir == self.root && RESERVED.iter().any(|r| name == *r) {
                continue;
            }
            let next = self.step(at, &name.to_string_lossy());
            if next.iter().all(|a| *a == 0) {
                continue;
            }
            let path = dir.join(&name);
            let kind = entry.file_type().map_err(|e| self.unread(&path, &e))?;
            found = self.covered(&next) || if kind.is_symlink() { path.is_dir() } else { kind.is_dir() && self.holds(&path, &next, depth + 1)? };
            if found {
                break;
            }
        }
        self.holds.insert(here, found);
        Ok(found)
    }

    /// A symlink on a protected path. It is recorded by its text and, when it leads to a file inside the folder, by that file; a folder it
    /// leads to inside the folder is read under the link's name, unless the walk covers the same there under the folder's own name. A link
    /// that is not protected itself is recorded when a protected name can be reached through it: pointing it elsewhere changes that name.
    fn link(&mut self, path: &Path, known: String, at: &[u128]) -> Result<(), String> {
        let text = std::fs::read_link(path).map_err(|e| self.unread(path, &e))?;
        let real = std::fs::canonicalize(path);
        let leads_on = real.as_ref().is_ok_and(|t| t.is_dir());
        let target = match real {
            Ok(t) => t.strip_prefix(&self.root).ok().map(Path::to_path_buf).filter(|r| !r.components().next().is_some_and(|c| RESERVED.iter().any(|x| c.as_os_str() == *x))),
            Err(e) if nothing(&e) => None,
            Err(e) => return Err(self.unread(path, &e)),
        };
        let mut own: Vec<u128> = self.patterns.iter().map(Pattern::start).collect();
        for c in target.iter().flat_map(|t| t.components()) {
            own = self.step(&own, &c.as_os_str().to_string_lossy());
        }
        let beyond = at.iter().zip(&own).any(|(a, o)| a & !o != 0);
        if !beyond && !self.covered(at) {
            let through = match &target {
                Some(rel) => leads_on && self.binds.is_none() && self.holds(&self.root.join(rel), at, 0)?,
                // Out of the folder: what is there is not read, so the link itself is what is kept.
                None => leads_on,
            };
            if !through {
                return Ok(());
            }
        }
        if self.binds.is_some() {
            // A link cannot be a mount point: what it leads to inside the folder is bound.
            let Some(real) = target.filter(|t| !t.as_os_str().is_empty()).map(|t| self.root.join(t)) else { return Ok(()) };
            if self.covered(at) {
                return self.bind(&real).map(|_| ());
            }
            return if real.is_dir() { self.folder(&real, &known, at) } else { Ok(()) };
        }
        let mut what = format!("link:{}", hash(text.as_os_str().as_bytes()));
        let mut into = None;
        if let Some(rel) = target {
            let real = self.root.join(rel);
            let meta = std::fs::symlink_metadata(&real).map_err(|e| self.unread(&real, &e))?;
            if meta.is_dir() {
                into = beyond.then_some(real);
            } else {
                what = format!("{what}:{}", self.file(&real, &meta)?);
            }
        }
        self.put(known.clone(), what)?;
        match into {
            Some(real) => self.folder(&real, &known, at),
            None => Ok(()),
        }
    }

    /// What a pattern without a wildcard names, when the walk found no file there.
    fn named(&self, rel: &str) -> Result<String, String> {
        let path = self.root.join(rel);
        match std::fs::canonicalize(&path) {
            Ok(real) if !real.starts_with(&self.root) => Ok(format!("elsewhere:{}", hash(real.as_os_str().as_bytes()))),
            Ok(real) if real.is_dir() => Ok("folder".into()),
            Ok(_) => Ok("absent".into()),
            Err(e) if nothing(&e) => Ok("absent".into()),
            Err(e) => Err(self.unread(&path, &e)),
        }
    }
}

/// What `patterns` match in the folder `dir` now. `Err`: it could not all be read, or it is too much.
pub fn snapshot(dir: &Path, patterns: &[String]) -> Result<Snapshot, String> {
    if patterns.is_empty() {
        return Ok(Snapshot::default());
    }
    let mut walk = walked(dir, patterns, None)?;
    let plain: Vec<String> = walk.patterns.iter().filter(|p| !p.parts.iter().any(|c| writeset::has_glob(c))).map(|p| p.parts.join("/")).collect();
    for rel in plain {
        if !walk.out.entries.contains_key(&rel) {
            let what = walk.named(&rel)?;
            walk.put(rel, what)?;
        }
    }
    Ok(walk.out)
}

/// The protected paths of `dir` that exist, as real paths inside it, for a sandbox to bind read-only (section 31.4).
pub fn binds(dir: &Path, patterns: &[String]) -> Result<Vec<PathBuf>, String> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    Ok(walked(dir, patterns, Some(BTreeSet::new()))?.binds.unwrap_or_default().into_iter().collect())
}

fn walked(dir: &Path, patterns: &[String], binds: Option<BTreeSet<PathBuf>>) -> Result<Walk, String> {
    let root = std::fs::canonicalize(dir).map_err(|e| format!("the task's folder cannot be read: {e}"))?;
    let patterns: Vec<Pattern> = patterns.iter().map(|p| Pattern { parts: writeset::components(p).into_iter().map(str::to_string).collect() }).collect();
    // `writeset::pattern_problem` allows 200 characters, so at most 100 components: a bit each.
    if patterns.iter().any(|p| p.parts.is_empty() || p.parts.len() > 120) {
        return Err("a pattern is empty or has too many components".into());
    }
    let start: Vec<u128> = patterns.iter().map(Pattern::start).collect();
    let mut walk = Walk { root: root.clone(), patterns, out: Snapshot::default(), binds, seen: 0, probed: 0, holds: HashMap::new(), bytes: 0, open: Vec::new() };
    walk.folder(&root, "", &start)?;
    Ok(walk)
}

#[cfg(test)]
#[path = "protect_walk_tests.rs"]
mod tests;
