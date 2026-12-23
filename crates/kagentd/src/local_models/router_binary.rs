//! The programs on the router's start path, `llama-server` and the `systemd-run` wrapper, only from places nobody else can write
//! (local-models.md section 13.1). A program is looked up in the absolute entries of PATH, resolved through its links to its real file,
//! and accepted only when that file, every folder above it up to `/`, and every folder above the PATH entry it was found in belong to
//! the owner or root and can be written by neither other users nor a group, except the owner's own private group. The rules are pure
//! functions over metadata and over the text of `/etc/passwd` and `/etc/group`, so tests feed them a made-up tree.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A program found, refused with the reason, or not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binary {
    Found(PathBuf),
    Refused { path: PathBuf, why: String },
    Missing,
}

// The rule itself is shared with the models folder (`models-folder.md` section 6): `kagent_core::fsperm`.
pub use kagent_core::fsperm::{Meta, Owner};

fn loose(path: &Path, m: Meta, owner: &Owner) -> Option<String> {
    kagent_core::fsperm::writable_problem(path, m, owner)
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
    std::fs::metadata(p).ok().map(|m| Meta::of(&m))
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
