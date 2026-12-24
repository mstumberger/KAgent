//! `admit` and `destination` (`models-folder.md` section 3): a path is resolved, then walked FROM THE ROOT'S HELD HANDLE one name at a
//! time, each name opened relative to the folder opened before it (`/proc/self/fd/<n>/<name>`) without following a link, and checked on
//! what was opened (`fstat`): a folder swapped for a link between the resolve and the walk fails the open, and a swap above the root
//! cannot move the walk because it never goes through the root's path again. Names found in the folder are data: they are only compared.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use super::{clean_absolute, ModelsRoot};
use crate::fsperm::{self, Meta};

/// Linux `O_NOFOLLOW` and `O_NONBLOCK` (x86_64 and aarch64 alike; the constants of `kagent_core::sandbox::confine`). `O_NONBLOCK` keeps a
/// FIFO swapped in from blocking the open.
const O_NOFOLLOW: i32 = 0o400000;
const O_NONBLOCK: i32 = 0o4000;
/// `ELOOP`: the name is a link and `O_NOFOLLOW` refused it.
const ELOOP: i32 = 40;

/// What `admit` must find at the end of the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    File,
    Folder,
}

/// A path admitted: the real path (what goes into a preset or an argument), its identity, whether it is under KAgent's own
/// `<root>/kagent/`, and the open handle the daemon reads through.
#[derive(Debug)]
pub struct Admitted {
    pub real: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub own: bool,
    pub handle: File,
}

/// Why a path is not used. The text carries the path, never a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

impl From<super::Unavailable> for Refused {
    fn from(u: super::Unavailable) -> Self {
        Refused(u.to_string())
    }
}

/// Open `path` read-only without following a link at its last name.
pub(super) fn open_nofollow(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path)
}

/// `name` inside the folder `dir` is held open: the kernel resolves the path from that folder, not from its name.
pub(super) fn under(dir: &File, name: &OsStr) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
}

impl ModelsRoot {
    fn refuse(&self, path: &Path, why: impl std::fmt::Display) -> Refused {
        Refused(format!("{} is not used: only files inside the models folder {} are used ({why})", path.display(), self.path.display()))
    }

    /// `path` as written under the root (its configured or its canonical path): the part below it.
    fn written_under<'a>(&self, path: &'a Path) -> Result<&'a Path, Refused> {
        if !path.is_absolute() {
            return Err(self.refuse(path, "it is not an absolute path"));
        }
        if !clean_absolute(path) {
            return Err(self.refuse(path, "it has a .. or . part"));
        }
        path.strip_prefix(&self.path).or_else(|_| path.strip_prefix(&self.real)).map_err(|_| self.refuse(path, "it is outside the folder"))
    }

    /// Open `name` in the held folder `dir` without following a link, and check what was opened.
    fn step(&self, dir: &File, name: &OsStr, shown: &Path, last: Option<Want>) -> Result<(File, std::fs::Metadata), Refused> {
        let f = open_nofollow(&under(dir, name)).map_err(|e| match e.raw_os_error() {
            Some(ELOOP) => self.refuse(shown, format!("{} is a link that changed while it was checked", shown.display())),
            _ => self.refuse(shown, format!("{} cannot be read ({e})", shown.display())),
        })?;
        let m = f.metadata().map_err(|e| self.refuse(shown, format!("{} cannot be read ({e})", shown.display())))?;
        match last {
            None | Some(Want::Folder) if !m.is_dir() => return Err(self.refuse(shown, format!("{} is not a folder", shown.display()))),
            Some(Want::File) if !m.is_file() => return Err(self.refuse(shown, format!("{} is not a regular file", shown.display()))),
            _ => {}
        }
        if let Some(why) = fsperm::writable_problem(shown, Meta::of(&m), &self.owner) {
            return Err(self.refuse(shown, why));
        }
        Ok((f, m))
    }

    /// The one check before a model file (or folder) is read, handed to a runtime or written into a preset. A link is followed only when
    /// what it points at stays inside the root; the answer's `real` path has no link in it.
    pub fn admit(&self, path: &Path, want: Want) -> Result<Admitted, Refused> {
        self.written_under(path)?;
        self.still()?;
        let real = std::fs::canonicalize(path).map_err(|e| self.refuse(path, format!("it cannot be read ({e})")))?;
        let rel = real.strip_prefix(&self.real).map_err(|_| self.refuse(path, format!("it leads to {}, outside the folder", real.display())))?;
        self.walk_resolved(path, rel, &real, want)
    }

    /// The walk of `admit` over `rel` (the resolved path below the root, `real` whole), from the held handle.
    pub(super) fn walk_resolved(&self, path: &Path, rel: &Path, real: &Path, want: Want) -> Result<Admitted, Refused> {
        let names: Vec<&OsStr> = rel.components().filter_map(|c| if let Component::Normal(n) = c { Some(n) } else { None }).collect();
        let (mut cur, mut meta) = ((*self.dir).try_clone().map_err(|e| self.refuse(path, e))?, None);
        let mut shown = self.real.clone();
        if names.is_empty() && want == Want::File {
            return Err(self.refuse(path, "it is the folder itself"));
        }
        for (i, name) in names.iter().enumerate() {
            shown.push(name);
            let last = (i + 1 == names.len()).then_some(want);
            let (f, m) = self.step(&cur, name, &shown, last)?;
            cur = f;
            meta = Some(m);
        }
        self.still()?;
        let (dev, ino) = meta.map(|m| (m.dev(), m.ino())).unwrap_or((self.dev, self.ino));
        Ok(Admitted { own: rel.starts_with("kagent"), real: real.to_path_buf(), dev, ino, handle: cur })
    }

    /// Walk to the folder `rel` below the root, making each missing folder (0700) relative to the one above it; no part may be a link.
    /// `<root>/kagent/`, made when missing (0700) and walked from the held root: its open handle.
    pub(super) fn own_folder(&self) -> Result<File, Refused> {
        let shown = self.real.join(super::scan::OWN);
        self.still()?;
        self.make_folders(Path::new(super::scan::OWN), &shown)
    }

    fn make_folders(&self, rel: &Path, path: &Path) -> Result<File, Refused> {
        use std::os::unix::fs::DirBuilderExt;
        let mut cur = (*self.dir).try_clone().map_err(|e| self.refuse(path, e))?;
        let mut shown = self.real.clone();
        for c in rel.components() {
            let Component::Normal(name) = c else { return Err(self.refuse(path, "it has a part that is not a name")) };
            shown.push(name);
            match std::fs::DirBuilder::new().mode(0o700).create(under(&cur, name)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(self.refuse(path, format!("{} could not be made ({e})", shown.display()))),
            }
            cur = self.step(&cur, name, &shown, Some(Want::Folder))?.0;
        }
        Ok(cur)
    }

    /// The one check before a model file is written at `path` (which must be under `<root>/kagent/`): every folder from the root down to the file's folder is walked from the
    /// held handle, made when missing (only below the root, never the root), never a link; an existing file there must be a regular file
    /// of its own. The real path to write.
    pub fn destination(&self, path: &Path) -> Result<PathBuf, Refused> {
        let rel = self.written_under(path)?;
        self.still()?;
        let Some(name) = rel.file_name() else { return Err(self.refuse(path, "it is the folder itself")) };
        // KAgent writes only under `<root>/kagent/`: everything else in a shared folder is another program's (models-folder.md section 4).
        if !rel.starts_with(super::scan::OWN) {
            return Err(self.refuse(path, format!("KAgent writes only under {}/{}", self.real.display(), super::scan::OWN)));
        }
        let dir = self.make_folders(rel.parent().unwrap_or(Path::new("")), path)?;
        let shown = self.real.join(rel);
        match open_nofollow(&under(&dir, name)) {
            Ok(_) => {
                self.step(&dir, name, &shown, Some(Want::File))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) if e.raw_os_error() == Some(ELOOP) => return Err(self.refuse(path, format!("{} is a link", shown.display()))),
            Err(e) => return Err(self.refuse(path, format!("{} cannot be read ({e})", shown.display()))),
        }
        self.still()?;
        Ok(shown)
    }

    /// KAgent's own folder `<root>/kagent/<rel>`, made when missing (part 4 of `models-folder.md` puts KAgent's writes there).
    pub fn own(&self, rel: &Path) -> Result<PathBuf, Refused> {
        let shown = self.real.join("kagent").join(rel);
        if rel.is_absolute() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(self.refuse(&shown, "it has a part that is not a name"));
        }
        self.still()?;
        self.make_folders(&Path::new("kagent").join(rel), &shown)?;
        self.still()?;
        Ok(shown)
    }
}
