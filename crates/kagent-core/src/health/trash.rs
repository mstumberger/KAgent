//! The freedesktop trash (`~/.local/share/Trash/{files,info}`): a folder is moved there, never
//! unlinked, and can be moved back. A move to another filesystem is refused, not copied.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::tools::change::home::in_folder;

fn encode(path: &str) -> String {
    path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Move `path` into `trash_root`; the new path in the trash.
pub fn trash(path: &Path, trash_root: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let (files, info) = (trash_root.join("files"), trash_root.join("info"));
    std::fs::create_dir_all(&files).and_then(|_| std::fs::create_dir_all(&info)).map_err(|e| format!("the trash cannot be made: {e}"))?;
    let mut unique = name.clone();
    let mut n = 1;
    // A name that is taken, by a dangling link too, is not used: `exists` would follow the link.
    let taken = |p: PathBuf| std::fs::symlink_metadata(p).is_ok();
    while taken(files.join(&unique)) || taken(info.join(format!("{unique}.trashinfo"))) {
        unique = format!("{name}.{n}");
        n += 1;
    }
    let target = files.join(&unique);
    let info_file = info.join(format!("{unique}.trashinfo"));
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", encode(&path.to_string_lossy()), chrono::Local::now().format("%Y-%m-%dT%H:%M:%S"));
    // Created new: never written through a link put at its name.
    std::fs::OpenOptions::new().write(true).create_new(true).open(&info_file).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("the trash cannot be written: {e}"))?;
    match std::fs::rename(path, &target) {
        Ok(()) => Ok(target),
        Err(e) => {
            let _ = std::fs::remove_file(&info_file);
            // EXDEV: the trash is on another filesystem than the folder; copying would be a delete in disguise.
            if e.raw_os_error() == Some(18) {
                Err(format!("the trash is on another filesystem than {}: not moved", path.display()))
            } else {
                Err(format!("{}: {e}", path.display()))
            }
        }
    }
}

/// Put a trashed folder back where it was; refused when something is there now. Both paths have resolved folders (the undo
/// judged them, tools.md section 8): the move goes through the two opened folders, so a folder swapped meanwhile is refused.
pub fn restore_moved(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} exists now: not overwritten", to.display()));
    }
    if std::fs::symlink_metadata(from).is_err() {
        return Err(format!("{} is no longer in the trash (emptied?)", from.display()));
    }
    let (_from_dir, from_at) = in_folder(from)?;
    let (_to_dir, to_at) = in_folder(to)?;
    std::fs::rename(&from_at, &to_at).map_err(|e| format!("{e}"))?;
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

    #[test]
    fn a_folder_moves_to_the_trash_with_its_info_and_back() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("my cache");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("f"), "x").unwrap();
        let root = d.path().join("Trash");
        let in_trash = trash(&src, &root).unwrap();
        assert!(!src.exists() && in_trash.join("f").exists());
        let info = std::fs::read_to_string(root.join("info/my cache.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\nPath=") && info.contains("my%20cache") && info.contains("DeletionDate="), "{info}");
        // a second with the same name gets another name
        std::fs::create_dir(&src).unwrap();
        assert!(trash(&src, &root).unwrap().ends_with("my cache.1"));
        std::fs::create_dir(&src).unwrap();
        assert!(restore_moved(&in_trash, &src).unwrap_err().contains("not overwritten"));
        std::fs::remove_dir(&src).unwrap();
        restore_moved(&in_trash, &src).unwrap();
        assert!(src.join("f").exists() && !root.join("info/my cache.trashinfo").exists());
        assert!(restore_moved(&in_trash, &src).is_err());
    }
}
