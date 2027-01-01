//! The folder of the backups (backup.md sections 2 and 4): who may write in it, the lock, the room, and what an interrupted run left.

use std::fs::File;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_core::platform::open_flags::O_NOFOLLOW;

use super::tidy::time_of;
use crate::paths::Paths;

const LOCK: &str = ".lock";
const WORK: &str = ".work-";
const PARTIAL: &str = ".partial";
/// Free space beyond the size of the files: a tenth of it, at least this.
const SPARE: u64 = 200 << 20;

/// The default folder: `kagent-backups` beside `<data>`.
pub fn default_dir(paths: &Paths) -> PathBuf {
    kagent_core::agent::hooks::protect::backups_folder(&paths.data)
}

/// The path without links as far as it exists.
fn real(path: &Path) -> PathBuf {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let there = full.ancestors().find_map(|a| std::fs::canonicalize(a).ok().map(|r| (r, full.strip_prefix(a).map(PathBuf::from).unwrap_or_default())));
    there.map_or(full.clone(), |(r, rest)| if rest.as_os_str().is_empty() { r } else { r.join(rest) })
}

/// A backup folder must not lie in what is backed up.
pub fn allowed(dir: &Path, paths: &Paths) -> Result<(), String> {
    let at = real(dir);
    match [&paths.config, &paths.data].into_iter().find(|p| at.starts_with(real(p))) {
        Some(p) => Err(format!("{} lies in KAgent's own folder {}: choose another one", dir.display(), p.display())),
        None => Ok(()),
    }
}

/// Whether `dir` has room for `bytes` and the spare.
pub fn room(dir: &Path, bytes: u64) -> Result<(), String> {
    let need = bytes.saturating_add((bytes / 10).max(SPARE));
    let out = kagent_core::footprint::std_command("df").arg("-Pk").arg(dir).output().ok().filter(|o| o.status.success());
    // A disk that does not say how much is free is not a reason to refuse: a full one ends the run cleanly.
    match out.and_then(|o| crate::local_models::pull::parse_df_free_mb(&String::from_utf8_lossy(&o.stdout))) {
        Some(free) if (free << 20) < need => Err(format!("{} has {free} MB free and {} MB are needed", dir.display(), need >> 20)),
        _ => Ok(()),
    }
}

pub struct Folder {
    pub dir: PathBuf,
    /// Held as long as the run: the lock ends with the file.
    _lock: File,
}

impl Folder {
    pub fn open(dir: &Path, paths: &Paths) -> Result<Self, String> {
        allowed(dir, paths)?;
        let said = |e: std::io::Error| format!("{}: {e}", dir.display());
        if !dir.exists() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(said)?;
        }
        let dir = std::fs::canonicalize(dir).map_err(said)?;
        let meta = std::fs::metadata(&dir).map_err(said)?;
        if !meta.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        if meta.uid() != kagent_core::sandbox::grants::uid() || meta.permissions().mode() & 0o022 != 0 {
            return Err(format!("{} belongs to another user, or others can write in it: choose another folder", dir.display()));
        }
        let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).custom_flags(O_NOFOLLOW).open(dir.join(LOCK)).map_err(|e| format!("{}: {e}", dir.display()))?;
        if lock.metadata().is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
            return Err(format!("the disk of {} cannot keep a file private to you (its file system has no user rights)", dir.display()));
        }
        // A program that is just being started holds a copy of every open file for a moment: a second is waited.
        let free = (0..20).any(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(50));
            }
            lock.try_lock().is_ok()
        });
        if !free {
            return Err(format!("another backup is being made in {}", dir.display()));
        }
        let it = Self { dir, _lock: lock };
        it.clean();
        Ok(it)
    }

    /// What a killed run left: nobody else works here, the lock says so.
    fn clean(&self) {
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_file() && name.strip_suffix(PARTIAL).is_some_and(|n| time_of(n).is_some()) {
                let _ = std::fs::remove_file(e.path());
            } else if kind.is_dir() && name.strip_prefix(WORK).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    pub fn work(&self) -> Result<Work, String> {
        let path = self.dir.join(format!("{WORK}{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Work { path })
    }

    pub fn partial(&self, name: &str) -> Result<Partial, String> {
        let path = self.dir.join(format!("{name}{PARTIAL}"));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Partial { path, file })
    }

    /// Whether KAgent's data lies on the same file system.
    pub fn same_disk(&self, paths: &Paths) -> bool {
        let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
        dev(&self.dir).is_some() && dev(&self.dir) == dev(&paths.data)
    }
}

/// The private folder of a run, gone with it.
pub struct Work {
    pub path: PathBuf,
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The file while it is written, removed unless it was finished.
pub struct Partial {
    pub path: PathBuf,
    pub file: File,
}

impl Partial {
    /// Give it its name; one that is taken is never replaced.
    pub fn finish(self, folder: &Folder, name: &str) -> Result<PathBuf, String> {
        let dir = File::open(&folder.dir).map_err(|e| e.to_string())?;
        let own = self.path.file_name().expect("a partial file has a name");
        kagent_core::platform::rename_at::rename_at(&dir, own, &dir, name.as_ref()).map_err(|e| format!("{name}: {e}"))?;
        let _ = dir.sync_all();
        Ok(folder.dir.join(name))
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // After `finish` the name is gone and there is nothing to remove.
        let _ = std::fs::remove_file(&self.path);
    }
}
