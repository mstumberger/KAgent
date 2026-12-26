//! The same file is kept once (models-folder.md section 7): before a byte of a Hub file is fetched, the folder is asked whether a file with
//! the Hub's size and SHA-256 is already in it. The identity of a file is its SHA-256, read from its bytes: never its name, never its size
//! alone. A match is HARD linked to the destination (no second copy, nothing downloaded); the other program's file stays as it was and
//! KAgent's Remove deletes only its own name. A file on another file system (`EXDEV`), a file that changed, a file that cannot be read:
//! nothing is linked and the file is downloaded as before.

use std::path::{Path, PathBuf};

use kagent_core::models_folder::{scan, Want};

use super::shards::{now_of, Origin};
use super::LocalModels;

/// At most this many same-size files of other programs are read whole in one start (a shared folder can hold many alike).
const READ_AT_MOST: usize = 6;

impl LocalModels {
    /// A hard link at `dest` to a file already in the models folder whose SHA-256 and size are these: first a file the lookup of checked
    /// files knows (`link_checked`), else a regular `.gguf` of exactly this size that the bounded scan of the folder finds, read whole
    /// once and recorded as another program's. `None`: nothing was linked, the file must be downloaded. It reads whole files: call it
    /// off the request's thread.
    pub(crate) fn link_existing(&self, sha256: &str, size: u64, dest: &Path) -> Option<PathBuf> {
        self.link_checked(sha256, size, dest).or_else(|| self.link_found(sha256, size, dest))
    }

    /// Whether a file this start would fetch is already in the folder (the disk check does not count its bytes then). Reads nothing.
    pub(crate) fn already_here(&self, sha256: &str, size: u64) -> bool {
        let dir = self.models_dir();
        self.known_files().iter().any(|k| k.sha256 == sha256 && k.size_bytes == size && super::shards::usable(k, &dir))
    }

    /// The search of the folder: a regular `.gguf` of exactly `size` bytes that the lookup holds no usable record of, read whole (its
    /// size and time must be the same after) and recorded with its hash and who made it; the first with `sha256` is linked.
    fn link_found(&self, sha256: &str, size: u64, dest: &Path) -> Option<PathBuf> {
        let root = self.models_root().ok()?;
        let dir = root.path().to_path_buf();
        let parent = dest.parent()?;
        if !dest.starts_with(&dir) || std::fs::symlink_metadata(dest).is_ok() || !super::shards::folder_inside(parent, &dir) {
            return None;
        }
        let same_size = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf")) && std::fs::symlink_metadata(p).is_ok_and(|m| m.len() == size);
        let walked = scan::walk_root(&dir, &same_size);
        let known = self.known_files();
        let mut read = 0;
        for (path, _) in walked.files {
            // A file the lookup already holds a usable record of was weighed by `link_checked` (hash read again, and linked or not).
            let Some(before) = now_of(&path) else { continue };
            if known.iter().any(|k| k.path == path && (k.size_bytes, k.modified_ns) == before) {
                continue;
            }
            if read >= READ_AT_MOST {
                break;
            }
            // Only a file the guard admits: a regular file inside the folder, reached through no link, that the trust rule allows.
            let Ok(admitted) = root.admit(&path, Want::File) else { continue };
            read += 1;
            let Ok(hash) = super::download_run::sha256_file(&admitted.real) else { continue };
            // Size and time are not proof: the file must be the same after it was read, else what was read is not what is there.
            if now_of(&path) != Some(before) {
                continue;
            }
            // A hash and nothing more: reading a file never makes it KAgent's (`Origin::Foreign` is skipped by `recorded_files`).
            self.record_checked_as(&path, &hash, Origin::Foreign);
            if hash != sha256 {
                continue;
            }
            if root.destination(dest).is_err() || !super::shards::inside(parent, &dir) {
                return None;
            }
            let made = match self.forced_link_error() {
                Some(e) => Err(e),
                None => std::fs::hard_link(&path, dest),
            };
            match made {
                Ok(()) => {
                    if now_of(dest).is_some() {
                        self.record_checked_as(dest, sha256, Origin::Link);
                    }
                    return Some(path);
                }
                Err(e) => tracing::info!("{} could not be linked from {} ({e}): it is downloaded", dest.display(), path.display()),
            }
        }
        None
    }

    /// In a test the link can be made to fail the way a second file system does (`EXDEV`); never otherwise.
    pub(crate) fn forced_link_error(&self) -> Option<std::io::Error> {
        self.link_exdev.load(std::sync::atomic::Ordering::SeqCst).then(|| std::io::Error::from_raw_os_error(18))
    }
}
