//! Remove a downloaded dataset (datasets.md section 9, security work): only what the item's manifest names, only inside the item's folder,
//! never through a link. A link is removed as a link; a folder that became a link stops everything below it; a folder that is not empty
//! stays, and what is left is said. When the item's folder is not the one made at the start, nothing is deleted at all.

use std::path::{Path, PathBuf};

use super::cells::escaped;
use super::items::{plain_rel, read_manifest, ItemState};
use super::{Error, HubDatasets};

/// Whether every folder from `top` down to the parent of `rel` is a real folder (no link, no file), read without following a link.
pub(super) fn real_folders(top: &Path, rel: &Path) -> bool {
    let mut at = top.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    for c in &parts[..parts.len().saturating_sub(1)] {
        at.push(c);
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_dir()) {
            return false;
        }
    }
    true
}

fn shown(top: &Path, p: &Path) -> String {
    escaped(&p.strip_prefix(top).unwrap_or(p).display().to_string(), 400).0
}

impl HubDatasets {
    /// `DELETE /api/training/hub/datasets/{key}`: what was left in place, relative to the item's folder.
    pub fn remove(&self, key: &str) -> Result<Vec<String>, Error> {
        let item = self.item(key).ok_or_else(|| Error::Missing(format!("no downloaded dataset {key}")))?;
        if item.state == ItemState::Preparing {
            return Err(Error::Conflict("the rows are being prepared: remove it when that ends".into()));
        }
        self.cancel_rows(&item);
        if let Some(id) = &item.dataset_id {
            // A registry entry that is gone already is fine.
            let _ = self.training.remove_dataset(id);
        }
        let top = PathBuf::from(&item.folder);
        let moved = || Error::Conflict("the folder of this dataset moved or became a link: nothing was deleted".into());
        let mut left = Vec::new();
        match std::fs::symlink_metadata(&top) {
            // The folder is gone already: only the item goes.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(m) if m.file_type().is_dir() && std::fs::canonicalize(&top).is_ok_and(|c| c == top) => {
                let Some(manifest) = read_manifest(&top) else {
                    return Err(Error::Conflict("the list of what KAgent wrote in this dataset's folder does not read: nothing was deleted".into()));
                };
                for rel in manifest.paths.iter().filter(|r| r.as_str() != super::items::MANIFEST) {
                    if !plain_rel(rel) {
                        continue;
                    }
                    let rel = Path::new(rel);
                    let p = top.join(rel);
                    if !real_folders(&top, rel) {
                        if std::fs::symlink_metadata(&p).is_ok() {
                            left.push(shown(&top, &p));
                        }
                        continue;
                    }
                    match std::fs::symlink_metadata(&p) {
                        // A file or a link: removed as it is; a link is never followed.
                        Ok(m) if !m.file_type().is_dir() => {
                            if std::fs::remove_file(&p).is_err() {
                                left.push(shown(&top, &p));
                            }
                        }
                        Ok(_) => left.push(shown(&top, &p)),
                        Err(_) => {}
                    }
                }
                let _ = std::fs::remove_file(top.join(super::items::MANIFEST));
                let mut folders: Vec<&String> = manifest.folders.iter().filter(|f| plain_rel(f)).collect();
                folders.sort_by_key(|f| std::cmp::Reverse(Path::new(f).components().count()));
                for f in folders {
                    let p = top.join(f);
                    let real = std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_dir()) && real_folders(&top, Path::new(f));
                    if real && std::fs::remove_dir(&p).is_err() {
                        if let Ok(rd) = std::fs::read_dir(&p) {
                            left.extend(rd.flatten().take(100).map(|e| shown(&top, &e.path())));
                        }
                    }
                }
                if std::fs::remove_dir(&top).is_ok() {
                    // The dataset's name and author folders go when they are empty (never a folder that holds anything).
                    for up in top.ancestors().skip(1).take(2) {
                        if std::fs::remove_dir(up).is_err() {
                            break;
                        }
                    }
                }
            }
            _ => return Err(moved()),
        }
        left.sort();
        left.dedup();
        self.change(|items| items.retain(|i| i.key != key))?;
        Ok(left)
    }
}
