//! The models folder (`models-folder.md`): the one folder every model file is loaded from and written to. `ModelsRoot::open` gives the
//! folder's state against its pin (ready, missing, changed, unsafe), `ModelsRoot::admit` is the one check before a model file is read or
//! handed to a runtime, `ModelsRoot::destination` the one check before one is written (`admit.rs`); `refuse` holds the values the setting
//! may never take. Paths only: the setting is the daemon's.

mod admit;
pub mod refuse;
pub mod scan;

#[cfg(test)]
mod tests;

use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::fsperm::{self, Meta, Owner};
use refuse::{refused, Places};

pub use admit::{Admitted, Refused, Want};

/// Where the folder's pin is kept, under the daemon's data folder: `<data>/models/root.json`.
pub const PIN_FILE: &str = "root.json";

/// What the owner's save (or the first sight of an existing folder) recorded: the folder as configured, its canonical path and its
/// identity on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    pub schema_version: u32,
    pub path: PathBuf,
    pub real: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub pinned_at: String,
}

impl Pin {
    /// The pin in `file`; `None` when there is none or it does not read.
    pub fn load(file: &Path) -> Option<Pin> {
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// Written 0600 to a temporary name and renamed.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::atomic::write_with(file, &serde_json::to_vec_pretty(self).unwrap_or_default(), crate::atomic::Options::PRIVATE)
    }
}

/// Why the folder is not ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// Nothing at the path: the disk is not mounted.
    Missing,
    /// Something is at the path, but not the pinned folder.
    Changed,
    /// The trust rule (or a refused value) fails, with the sentence that says why.
    Unsafe(String),
}

/// The folder is not ready: nothing is loaded and nothing is downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable {
    pub path: PathBuf,
    pub why: Why,
}

impl Unavailable {
    /// `missing`, `changed` or `unsafe`, for the page.
    pub fn state(&self) -> &'static str {
        match self.why {
            Why::Missing => "missing",
            Why::Changed => "changed",
            Why::Unsafe(_) => "unsafe",
        }
    }

    fn reason(&self) -> String {
        match &self.why {
            Why::Missing => "nothing is there: is its disk mounted?".into(),
            Why::Changed => "it is not the folder you chose".into(),
            Why::Unsafe(why) => why.clone(),
        }
    }
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The models folder {} is not available ({}): no model is loaded and nothing is downloaded.", self.path.display(), self.reason())
    }
}

impl std::error::Error for Unavailable {}

/// The models folder, open and checked: its path as configured, its canonical path, its identity, and a handle of the folder that was
/// checked (every walk of `admit` starts from it).
#[derive(Debug, Clone)]
pub struct ModelsRoot {
    path: PathBuf,
    real: PathBuf,
    dev: u64,
    ino: u64,
    owner: Owner,
    dir: Arc<File>,
}

/// An absolute path with no `..` or `.` part.
fn clean_absolute(path: &Path) -> bool {
    path.is_absolute() && path.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// What is at `path` now: its canonical path, a handle of the folder, and the folder's metadata. The handle's identity must be what
/// the path opened at the same moment, else the folder changed while it was looked at.
fn look(path: &Path) -> Result<(PathBuf, File, std::fs::Metadata), Why> {
    let unsafe_ = |e: std::io::Error| Why::Unsafe(format!("{} cannot be read ({e})", path.display()));
    let m = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Why::Missing),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => return Err(Why::Changed),
        Err(e) => return Err(unsafe_(e)),
    };
    if !m.is_dir() {
        return Err(Why::Changed);
    }
    let real = std::fs::canonicalize(path).map_err(|_| Why::Missing)?;
    let dir = admit::open_nofollow(&real).map_err(unsafe_)?;
    let held = dir.metadata().map_err(unsafe_)?;
    if !held.is_dir() || (held.dev(), held.ino()) != (m.dev(), m.ino()) {
        return Err(Why::Changed);
    }
    Ok((real, dir, held))
}

impl ModelsRoot {
    /// The folder at `path` against its `pin`: `ready` (an open root), else why not. Nothing is created.
    pub fn open(path: &Path, pin: &Pin, owner: &Owner, places: &Places) -> Result<ModelsRoot, Unavailable> {
        let no = |why: Why| Unavailable { path: path.to_path_buf(), why };
        if !clean_absolute(path) {
            return Err(no(Why::Unsafe(format!("{} is not an absolute folder name", path.display()))));
        }
        // A value the setting refuses stays refused when it got into the file by hand (the check at the save does not see that).
        if let Some(why) = refused(path, places) {
            return Err(no(Why::Unsafe(why)));
        }
        if pin.path != path {
            return Err(no(Why::Changed));
        }
        let (real, dir, held) = look(path).map_err(no)?;
        if (held.dev(), held.ino()) != (pin.dev, pin.ino) {
            return Err(no(Why::Changed));
        }
        if let Some(why) = fsperm::writable_problem(&real, Meta::of(&held), owner) {
            return Err(no(Why::Unsafe(why)));
        }
        Ok(ModelsRoot { path: path.to_path_buf(), real, dev: held.dev(), ino: held.ino(), owner: owner.clone(), dir: Arc::new(dir) })
    }

    /// The first sight of a folder that has no pin (an upgrade, or a path changed by hand): it must exist, be a folder and pass the trust
    /// rule; then it is pinned as it is now (the caller saves the pin).
    pub fn first_sight(path: &Path, owner: &Owner, places: &Places) -> Result<(ModelsRoot, Pin), Unavailable> {
        let no = |why: Why| Unavailable { path: path.to_path_buf(), why };
        if !clean_absolute(path) {
            return Err(no(Why::Unsafe(format!("{} is not an absolute folder name", path.display()))));
        }
        if let Some(why) = refused(path, places) {
            return Err(no(Why::Unsafe(why)));
        }
        let (real, _, held) = look(path).map_err(no)?;
        let pin = Pin { schema_version: 1, path: path.to_path_buf(), real, dev: held.dev(), ino: held.ino(), pinned_at: chrono::Utc::now().to_rfc3339() };
        Ok((ModelsRoot::open(path, &pin, owner, places)?, pin))
    }

    /// The default folder (`~/models`), made 0700 when it is not there: the only folder KAgent creates, and only inside a home folder
    /// that exists (the parent is never created).
    pub fn make_default(path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        match std::fs::DirBuilder::new().mode(0o700).create(path) { // not a program
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            other => other,
        }
    }

    /// The folder as configured.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder's canonical path.
    pub fn real(&self) -> &Path {
        &self.real
    }

    /// Whether the configured path still opens the pinned folder (a swap of the root itself, or an unmount, since `open`).
    pub fn still(&self) -> Result<(), Unavailable> {
        let no = |why: Why| Unavailable { path: self.path.clone(), why };
        let (real, _, held) = look(&self.path).map_err(no)?;
        if (held.dev(), held.ino()) != (self.dev, self.ino) || real != self.real {
            return Err(no(Why::Changed));
        }
        Ok(())
    }
}
