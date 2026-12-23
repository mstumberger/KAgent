//! The programs on the router's start path, `llama-server` and the `systemd-run` wrapper, only from places nobody else can write
//! (local-models.md section 13.1). A program is looked up in the absolute entries of PATH, resolved through its links to its real file,
//! and accepted only when that file, every folder above it up to `/`, and every folder above the PATH entry it was found in belong to
//! the owner or root and can be written by neither other users nor a group, except the owner's own private group. The rules are pure
//! functions over metadata and over the text of `/etc/passwd` and `/etc/group`, so tests feed them a made-up tree.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A program found, refused with the reason, or not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binary {
    Found(PathBuf),
    Refused { path: PathBuf, why: String },
    Missing,
}

/// What decides whether a file or folder can be changed by someone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
}

/// The daemon's user: its uid, and its primary group when that group is its own (no other member).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub private_gid: Option<u32>,
}

/// `uid`'s primary group from `passwd`, when it is private: the group database lists no member of it but the user, and no other user
/// has it as primary group.
pub fn private_gid(uid: u32, passwd: &str, group: &str) -> Option<u32> {
    let users: Vec<(String, u32, u32)> = passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() >= 4).then(|| Some((f[0].to_string(), f[2].parse().ok()?, f[3].parse().ok()?))).flatten()
        })
        .collect();
    let (name, _, gid) = users.iter().find(|(_, u, _)| *u == uid)?.clone();
    if users.iter().any(|(_, u, g)| *g == gid && *u != uid) {
        return None;
    }
    let line = group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() >= 4 && f[2].parse::<u32>().ok() == Some(gid))?;
    line[3].split(',').map(str::trim).filter(|m| !m.is_empty()).all(|m| m == name).then_some(gid)
}

impl Owner {
    /// The user this daemon runs as, from `/etc/passwd` and `/etc/group`. Unreadable: no group is private.
    pub fn of_this_process() -> Owner {
        let uid = kagent_core::sandbox::grants::uid();
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Owner { uid, private_gid: private_gid(uid, &read("/etc/passwd"), &read("/etc/group")) }
    }
}

/// Why `path` (with `m`) could be changed by someone other than the owner, root or the owner's private group, with the command that
/// fixes it.
fn loose(path: &Path, m: Meta, owner: &Owner) -> Option<String> {
    let shown = path.display();
    if m.uid != owner.uid && m.uid != 0 {
        return Some(format!("{shown} belongs to another user (uid {})", m.uid));
    }
    let others = m.mode & 0o002 != 0;
    let group = m.mode & 0o020 != 0 && Some(m.gid) != owner.private_gid;
    match (group, others) {
        (true, true) => Some(format!("{shown} can be written by its group and by other users; run: chmod go-w '{shown}'")),
        (true, false) => Some(format!("{shown} can be written by its group (gid {}); run: chmod g-w '{shown}'", m.gid)),
        (false, true) => Some(format!("{shown} can be written by other users; run: chmod o-w '{shown}'")),
        (false, false) => None,
    }
}

/// `path` and every folder above it, up to and with `stop` (a test's temporary folder) or to `/`.
fn upwards(path: &Path, stop: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in path.ancestors() {
        out.push(p.to_path_buf());
        if stop == Some(p) {
            break;
        }
    }
    out
}

/// What must be safe for `real` (the resolved program) found as `candidate`: the real file and the folders above it, and the folders
/// above the folder the candidate (a link) sits in.
pub fn chain(candidate_folder: &Path, real: &Path, stop: Option<&Path>) -> Vec<PathBuf> {
    let mut out = upwards(real, stop);
    for p in upwards(candidate_folder, stop) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// The first reason in `paths` why the program is not used, or `Ok`.
pub fn check(paths: &[PathBuf], owner: &Owner, meta: impl Fn(&Path) -> Option<Meta>) -> Result<(), String> {
    for p in paths {
        let m = meta(p).ok_or_else(|| format!("{} cannot be read", p.display()))?;
        if let Some(why) = loose(p, m, owner) {
            return Err(why);
        }
    }
    Ok(())
}

pub(crate) fn fs_meta(p: &Path) -> Option<Meta> {
    std::fs::metadata(p).ok().map(|m| Meta { uid: m.uid(), gid: m.gid(), mode: m.mode() })
}

/// `configured` (a test's program) or `name` in the absolute entries of `path_var`, resolved and checked (`chain`, `check`). `stop`
/// ends the walk at a test's temporary folder; the daemon passes `None` and walks to `/`.
pub fn find_binary(name: &str, configured: Option<&Path>, search: bool, path_var: Option<OsString>, owner: &Owner, stop: Option<&Path>) -> Binary {
    let candidate = match configured {
        Some(p) => Some(p.to_path_buf()),
        None if search => path_var.and_then(|v| std::env::split_paths(&v).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|p| p.is_file())),
        None => None,
    };
    let Some(candidate) = candidate else { return Binary::Missing };
    let refuse = |why: String| Binary::Refused { why: format!("{} is not used: {why}", candidate.display()), path: candidate.clone() };
    let (real, folder) = match (std::fs::canonicalize(&candidate), candidate.parent().map(std::fs::canonicalize)) {
        (Ok(r), Some(Ok(f))) => (r, f),
        (Err(e), _) | (_, Some(Err(e))) => return refuse(format!("it cannot be resolved ({e})")),
        (_, None) => return refuse("it has no folder".into()),
    };
    if !real.is_file() {
        return refuse("it is not a file".into());
    }
    match check(&chain(&folder, &real, stop), owner, fs_meta) {
        Ok(()) => Binary::Found(real),
        Err(why) => refuse(why),
    }
}

#[cfg(test)]
#[path = "router_binary_tests.rs"]
mod tests;
