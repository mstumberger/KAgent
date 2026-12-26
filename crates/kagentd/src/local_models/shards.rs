//! The lookup of checked model files (local-models.md section 13B.3): every file the downloader checked against the Hub's SHA-256, and
//! every link made, kept in `<data>/models/shards.json` (0600). It is shared by every quantisation and repository, so a shard that two
//! sets have in common (Qwen4's second shard, measured) comes down once and is HARD linked for the second set. A candidate is linked
//! only when it is still the file that was checked, a regular file under the models folder reached through no link, and its SHA-256
//! read again just before the link equals the shard's.

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use kagent_core::models_folder::Want;

use super::LocalModels;

/// One reader and writer of the lookup at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// Who made the file: the record is what says a file outside `<root>/kagent/` is KAgent's (`models-folder.md` section 4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// KAgent's own checked download (every row written before this field existed is one: only checked downloads and links were recorded).
    #[default]
    Download,
    /// A hard link KAgent made to a checked file.
    Link,
    /// A file the Ollama migration placed.
    Migrate,
    /// Another program's file the search for a duplicate read and hashed. It is a record of a HASH only: it never makes the file KAgent's
    /// (`recorded_files` skips it), so Remove and the Disk page never touch it.
    Foreign,
}

/// A file that was checked: where it is, its hash, and its size and modification time at the check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Known {
    pub path: PathBuf,
    pub sha256: String,
    pub size_bytes: u64,
    pub modified_ns: u64,
    #[serde(default)]
    pub origin: Origin,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Table {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    files: Vec<Known>,
}

fn modified_ns(meta: &std::fs::Metadata) -> Option<u64> {
    let t = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(t.as_nanos()).ok()
}

/// What a file is now, `None` when it is not a regular file of its own (missing, a folder, a symbolic link).
pub(super) fn now_of(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.file_type().is_file().then_some(())?;
    Some((meta.len(), modified_ns(&meta)?))
}

/// Whether `path` lies under `dir` and is reached through no link: written without `..` under it, and its real path is the real path of
/// `dir` joined with the same relative path.
pub fn inside(path: &Path, dir: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(dir) else { return false };
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return false;
    }
    match (std::fs::canonicalize(path), std::fs::canonicalize(dir)) {
        (Ok(real), Ok(real_dir)) => real == real_dir.join(rel),
        _ => false,
    }
}

/// Whether the folder `parent` (it may not exist yet) is the models folder or under it, reached through no link: written without `..`,
/// and the nearest folder of it that exists is `dir` or `inside` it. Checked before any folder is created.
pub(crate) fn folder_inside(parent: &Path, dir: &Path) -> bool {
    let Ok(rel) = parent.strip_prefix(dir) else { return false };
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return false;
    }
    let mut at = parent;
    while std::fs::symlink_metadata(at).is_err() {
        match at.parent() {
            Some(up) if up.starts_with(dir) => at = up,
            _ => return false,
        }
    }
    at == dir || (std::fs::symlink_metadata(at).is_ok_and(|m| m.is_dir()) && inside(at, dir))
}

/// Whether a known file is still the one that was checked, and may be linked: inside the models folder, a regular file, the same size
/// and modification time.
pub fn usable(k: &Known, dir: &Path) -> bool {
    inside(&k.path, dir) && now_of(&k.path) == Some((k.size_bytes, k.modified_ns))
}

impl LocalModels {
    pub(crate) fn shards_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("shards.json")
    }

    fn load_known(&self) -> Table {
        std::fs::read(self.shards_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save_known(&self, mut t: Table) {
        t.schema_version = 1;
        let file = self.shards_file();
        let text = serde_json::to_vec_pretty(&t).unwrap_or_default();
        let saved = std::fs::create_dir_all(self.dirs.data.join("models")).and_then(|()| kagent_core::atomic::write_with(&file, &text, kagent_core::atomic::Options::PRIVATE));
        if let Err(e) = saved {
            tracing::warn!("the lookup of checked model files could not be saved: {e}");
        }
    }

    /// Record a file whose SHA-256 was just checked (or linked to one that was).
    pub(crate) fn record_checked(&self, path: &Path, sha256: &str) {
        self.record_checked_as(path, sha256, Origin::Download);
    }

    /// The same with who made the file.
    pub(crate) fn record_checked_as(&self, path: &Path, sha256: &str, origin: Origin) {
        let Some((size_bytes, modified_ns)) = now_of(path) else { return };
        let _one = LOCK.lock().unwrap();
        let mut t = self.load_known();
        t.files.retain(|k| k.path != path);
        t.files.push(Known { path: path.to_path_buf(), sha256: sha256.to_string(), size_bytes, modified_ns, origin });
        self.save_known(t);
    }

    /// A file the Move put at `to`: the row of `from` names `to` with its size and time now (a row already at `to` gives way). Nothing
    /// when no row names `from`.
    pub(crate) fn move_checked(&self, from: &Path, to: &Path) {
        let _one = LOCK.lock().unwrap();
        let mut t = self.load_known();
        let Some(at) = t.files.iter().position(|k| k.path == from) else { return };
        let mut k = t.files.remove(at);
        t.files.retain(|o| o.path != to);
        if let Some((size_bytes, modified_ns)) = now_of(to) {
            (k.path, k.size_bytes, k.modified_ns) = (to.to_path_buf(), size_bytes, modified_ns);
            t.files.push(k);
        }
        self.save_known(t);
    }

    /// The files KAgent deleted leave the lookup.
    pub(crate) fn forget_checked(&self, paths: &[PathBuf]) {
        let _one = LOCK.lock().unwrap();
        let mut t = self.load_known();
        let before = t.files.len();
        t.files.retain(|k| !paths.contains(&k.path));
        if t.files.len() != before {
            self.save_known(t);
        }
    }

    /// The files KAgent's own records say it made, still as they were recorded (size and modification time): what makes a file outside
    /// `<root>/kagent/` KAgent's. A file that changed since is not trusted as KAgent's.
    pub(crate) fn recorded_files(&self) -> std::collections::HashSet<PathBuf> {
        let _one = LOCK.lock().unwrap();
        self.load_known().files.into_iter().filter(|k| k.origin != Origin::Foreign && now_of(&k.path) == Some((k.size_bytes, k.modified_ns))).map(|k| k.path).collect()
    }

    /// Every checked file the lookup holds.
    pub(crate) fn known_files(&self) -> Vec<Known> {
        let _one = LOCK.lock().unwrap();
        self.load_known().files
    }

    /// Whether `path` itself is a checked file with this hash and size, unchanged since.
    pub(crate) fn is_checked(&self, path: &Path, sha256: &str, size: u64) -> bool {
        let dir = self.models_dir();
        let _one = LOCK.lock().unwrap();
        self.load_known().files.iter().any(|k| k.path == path && k.sha256 == sha256 && k.size_bytes == size && usable(k, &dir))
    }

    /// Put a hard link at `dest` (inside the models folder) to a checked file with this hash and size, when one is usable and its SHA-256,
    /// read again now, is still `sha256`. Candidates that are no longer usable leave the lookup. `None`: nothing was linked, the file must
    /// be downloaded. It reads whole files: call it off the request's thread; the lookup is not held while a file is read.
    pub(crate) fn link_checked(&self, sha256: &str, size: u64, dest: &Path) -> Option<PathBuf> {
        // The destination and every candidate through the models folder (models-folder.md section 3).
        let root = self.models_root().ok()?;
        let dir = root.path().to_path_buf();
        let parent = dest.parent()?;
        if !dest.starts_with(&dir) || std::fs::symlink_metadata(dest).is_ok() || !folder_inside(parent, &dir) {
            return None;
        }
        let good: Vec<Known> = {
            let _one = LOCK.lock().unwrap();
            let mut t = self.load_known();
            let (good, stale): (Vec<Known>, Vec<Known>) = t.files.iter().filter(|k| k.sha256 == sha256 && k.size_bytes == size).cloned().partition(|k| usable(k, &dir));
            if !stale.is_empty() {
                t.files.retain(|k| !stale.contains(k));
                self.save_known(t);
            }
            good
        };
        let mut changed = Vec::new();
        let mut linked = None;
        for k in good {
            // Size and time are not proof: the candidate is read whole, and must still be the same file after.
            let same = root.admit(&k.path, Want::File).is_ok() && super::download_run::sha256_file(&k.path).is_ok_and(|h| h == sha256) && usable(&k, &dir);
            if !same {
                tracing::info!("{} changed since its check: it is not linked", k.path.display());
                changed.push(k);
                continue;
            }
            if root.destination(dest).is_err() || !inside(parent, &dir) {
                break;
            }
            let made = match self.forced_link_error() {
                Some(e) => Err(e),
                None => std::fs::hard_link(&k.path, dest),
            };
            match made {
                Ok(()) => {
                    linked = Some(k.path.clone());
                    break;
                }
                Err(e) => tracing::info!("{} could not be linked from {} ({e}): it is downloaded", dest.display(), k.path.display()),
            }
        }
        if linked.is_some() || !changed.is_empty() {
            let _one = LOCK.lock().unwrap();
            let mut t = self.load_known();
            t.files.retain(|k| !changed.contains(k));
            if let (Some(_), Some((size_bytes, modified_ns))) = (&linked, now_of(dest)) {
                t.files.retain(|k| k.path != dest);
                t.files.push(Known { path: dest.to_path_buf(), sha256: sha256.to_string(), size_bytes, modified_ns, origin: Origin::Link });
            }
            self.save_known(t);
        }
        linked
    }
}
