//! The freedesktop trash (`~/.local/share/Trash/{files,info}`): a folder is moved there, never
//! unlinked, and can be moved back. A move to another filesystem is refused, not copied. Every move goes through two opened folders
//! (`platform::rename_at`, health.md section 7.3): a folder on the way swapped after the checks is refused, a taken name is never replaced.

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::platform::open_flags::{O_DIRECTORY, O_NOFOLLOW};
use crate::platform::rename_at::rename_at;
use crate::sandbox::confine::{fd_path, real_of};
use crate::tools::change::home::open_parent;

fn encode(path: &str) -> String {
    path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A folder of the trash (`files`, `info`), opened from the opened trash folder without following a link.
fn trash_folder(root: &File, name: &str) -> Result<File, String> {
    OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(fd_path(root).join(name)).map_err(|e| format!("the trash folder {name} cannot be opened (a link is never followed): {e}"))
}

/// Whether `name` is taken in the open folder `dir` (by a dangling link too).
fn taken(dir: &File, name: &OsStr) -> bool {
    std::fs::symlink_metadata(fd_path(dir).join(name)).is_ok()
}

/// The folder of `path`, opened, and its name; the folder must be `judged_parent`, the resolved folder the checks named.
fn source(path: &Path, judged_parent: &Path) -> Result<(File, OsString), String> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err("no name".into()) };
    let dir = OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    if real_of(&dir)? != judged_parent {
        return Err(format!("the folder of {} changed after it was checked (a folder on the way became a link), so nothing was moved", path.display()));
    }
    if !taken(&dir, name) {
        return Err(format!("{} is gone", path.display()));
    }
    Ok((dir, name.to_os_string()))
}

/// Move `path` into `trash_root`; the new path in the trash. `judged_parent` is the resolved folder of `path` that the caller judged.
pub fn trash(path: &Path, judged_parent: &Path, trash_root: &Path) -> Result<PathBuf, String> {
    let (src_dir, name) = source(path, judged_parent)?;
    let shown = name.to_string_lossy().to_string();
    std::fs::create_dir_all(trash_root.join("files")).and_then(|_| std::fs::create_dir_all(trash_root.join("info"))).map_err(|e| format!("the trash cannot be made: {e}"))?;
    let root = OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(trash_root).map_err(|e| format!("the trash cannot be opened: {e}"))?;
    let (files, info) = (trash_folder(&root, "files")?, trash_folder(&root, "info")?);
    let mut unique = shown.clone();
    let mut n = 1;
    while taken(&files, OsStr::new(&unique)) || taken(&info, OsStr::new(&format!("{unique}.trashinfo"))) {
        unique = format!("{shown}.{n}");
        n += 1;
    }
    let info_name = format!("{unique}.trashinfo");
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", encode(&path.to_string_lossy()), chrono::Local::now().format("%Y-%m-%dT%H:%M:%S"));
    // Created new: never written through a link put at its name.
    OpenOptions::new().write(true).create_new(true).open(fd_path(&info).join(&info_name)).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("the trash cannot be written: {e}"))?;
    match rename_at(&src_dir, &name, &files, OsStr::new(&unique)) {
        Ok(()) => Ok(trash_root.join("files").join(&unique)),
        Err(e) => {
            let _ = std::fs::remove_file(fd_path(&info).join(&info_name));
            // EXDEV: the trash is on another filesystem than the folder; copying would be a delete in disguise.
            if e.raw_os_error() == Some(libc::EXDEV) {
                Err(format!("the trash is on another filesystem than {}: not moved", path.display()))
            } else {
                Err(format!("{}: {e}", path.display()))
            }
        }
    }
}

/// Put a trashed folder back where it was; refused when something is there now. Both paths have resolved folders (the undo
/// judged them, tools.md section 8): the move goes through the two opened folders, so a folder swapped meanwhile is refused, and a
/// name taken at the old place meanwhile is never replaced.
pub fn restore_moved(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} exists now: not overwritten", to.display()));
    }
    if std::fs::symlink_metadata(from).is_err() {
        return Err(format!("{} is no longer in the trash (emptied?)", from.display()));
    }
    let (from_dir, from_name) = open_parent(from)?;
    let (to_dir, to_name) = open_parent(to)?;
    rename_at(&from_dir, &from_name, &to_dir, &to_name).map_err(|e| if e.raw_os_error() == Some(libc::EEXIST) { format!("{} exists now: not overwritten", to.display()) } else { format!("{e}") })?;
    if let (Some(files), Some(name)) = (from.parent(), from.file_name()) {
        if let Some(root) = files.parent() {
            let _ = std::fs::remove_file(root.join("info").join(format!("{}.trashinfo", name.to_string_lossy())));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real(p: &Path) -> PathBuf {
        p.canonicalize().unwrap()
    }

    #[test]
    fn a_folder_moves_to_the_trash_with_its_info_and_back() {
        let d = tempfile::tempdir().unwrap();
        let base = real(d.path());
        let src = base.join("my cache");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("f"), "x").unwrap();
        let root = base.join("Trash");
        let in_trash = trash(&src, &base, &root).unwrap();
        assert!(!src.exists() && in_trash.join("f").exists());
        let info = std::fs::read_to_string(root.join("info/my cache.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\nPath=") && info.contains("my%20cache") && info.contains("DeletionDate="), "{info}");
        // a second with the same name gets another name
        std::fs::create_dir(&src).unwrap();
        assert!(trash(&src, &base, &root).unwrap().ends_with("my cache.1"));
        std::fs::create_dir(&src).unwrap();
        assert!(restore_moved(&in_trash, &src).unwrap_err().contains("not overwritten"));
        std::fs::remove_dir(&src).unwrap();
        restore_moved(&in_trash, &src).unwrap();
        assert!(src.join("f").exists() && !root.join("info/my cache.trashinfo").exists());
        assert!(restore_moved(&in_trash, &src).is_err());
    }

    /// The race: the item's folder is judged, then a folder on the way is swapped for a link to another folder holding the same
    /// name. The move is refused and both folders keep what they hold.
    #[test]
    fn a_middle_folder_swapped_after_the_check_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let base = real(d.path());
        std::fs::create_dir_all(base.join("cache/mid/item")).unwrap();
        std::fs::create_dir_all(base.join("other/mid/item")).unwrap();
        std::fs::write(base.join("other/mid/item/keep"), "the owner's").unwrap();
        let item = base.join("cache/mid/item");
        let judged = real(&base.join("cache/mid"));
        std::fs::rename(base.join("cache/mid"), base.join("cache/mid.old")).unwrap();
        std::os::unix::fs::symlink(base.join("other/mid"), base.join("cache/mid")).unwrap();
        let err = trash(&item, &judged, &base.join("Trash")).unwrap_err();
        assert!(err.contains("changed after it was checked"), "{err}");
        assert!(base.join("other/mid/item/keep").exists() && base.join("cache/mid.old/item").exists(), "nothing moved");
        assert!(!base.join("Trash/files/item").exists());
    }

    /// The trash's own folders are opened without following a link: a `files` that is a link is refused.
    #[test]
    fn a_trash_folder_that_is_a_link_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let base = real(d.path());
        std::fs::create_dir_all(base.join("Trash/info")).unwrap();
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(base.join("elsewhere"), base.join("Trash/files")).unwrap();
        std::fs::create_dir(base.join("item")).unwrap();
        let err = trash(&base.join("item"), &base, &base.join("Trash")).unwrap_err();
        assert!(err.contains("a link is never followed"), "{err}");
        assert!(base.join("item").exists() && std::fs::read_dir(base.join("elsewhere")).unwrap().next().is_none());
    }
}
