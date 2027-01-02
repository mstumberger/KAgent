//! The files of a skill's folder as one hash (flows.md section 3.3, security work): what a skill does can stand in a script next to its text.

use std::io::Read;
use std::path::Path;

use crate::workflow::pins::hash_of;

/// A folder with more files and folders, or more bytes in all, is not vouched for.
pub const MAX_ENTRIES: usize = 500;
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The hash of the names and contents of all files below `dir`, sorted by name. `None` when it cannot be said what they are: over the caps,
/// one that cannot be read, a link to a folder, or something that is no file (a pipe is never opened).
pub fn folder_hash(dir: &Path) -> Option<String> {
    let (mut files, mut left, mut seen) = (Vec::new(), MAX_BYTES, 0);
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).ok()? {
            let path = entry.ok()?.path();
            seen += 1;
            if seen > MAX_ENTRIES {
                return None;
            }
            if std::fs::symlink_metadata(&path).ok()?.is_dir() {
                folders.push(path);
                continue;
            }
            // A link to a file counts with what it leads to.
            if !std::fs::metadata(&path).ok()?.is_file() {
                return None;
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&path).ok()?.take(left + 1).read_to_end(&mut bytes).ok()?;
            left = left.checked_sub(bytes.len() as u64)?;
            files.push((path.strip_prefix(dir).ok()?.as_os_str().as_encoded_bytes().to_vec(), hash_of(&bytes)));
        }
    }
    files.sort();
    Some(hash_of(&files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_or_a_content_changes_the_hash_and_the_order_on_the_disk_does_not() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let put = |dir: &tempfile::TempDir, name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        for name in ["SKILL.md", "scripts/run.sh"] {
            put(&a, name, name);
        }
        for name in ["scripts/run.sh", "SKILL.md"] {
            put(&b, name, name);
        }
        let first = folder_hash(a.path()).unwrap();
        assert_eq!(Some(&first), folder_hash(b.path()).as_ref());
        put(&b, "scripts/run.sh", "other");
        assert_ne!(Some(&first), folder_hash(b.path()).as_ref(), "a content");
        std::fs::rename(a.path().join("scripts/run.sh"), a.path().join("scripts/ran.sh")).unwrap();
        assert_ne!(Some(&first), folder_hash(a.path()).as_ref(), "a name");
    }

    #[test]
    fn a_folder_nobody_can_vouch_for_has_no_hash() {
        let dir = tempfile::tempdir().unwrap();
        let big = std::fs::File::create(dir.path().join("big")).unwrap();
        big.set_len(MAX_BYTES).unwrap();
        assert!(folder_hash(dir.path()).is_some(), "at the cap");
        big.set_len(MAX_BYTES + 1).unwrap();
        assert!(folder_hash(dir.path()).is_none(), "over it");
        std::fs::remove_file(dir.path().join("big")).unwrap();
        std::os::unix::fs::symlink("/usr", dir.path().join("link")).unwrap();
        assert!(folder_hash(dir.path()).is_none(), "a link to a folder");
        std::fs::remove_file(dir.path().join("link")).unwrap();
        for n in 0..=MAX_ENTRIES {
            std::fs::write(dir.path().join(n.to_string()), "").unwrap();
        }
        assert!(folder_hash(dir.path()).is_none(), "too many");
        std::fs::remove_file(dir.path().join("0")).unwrap();
        assert!(folder_hash(dir.path()).is_some());
        assert!(folder_hash(&dir.path().join("gone")).is_none());
    }
}
