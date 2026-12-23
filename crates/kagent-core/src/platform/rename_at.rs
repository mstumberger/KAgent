//! A rename between two folders that are open already (`renameat2(2)` with `RENAME_NOREPLACE`): each name is looked up inside its
//! open folder, so a folder on the way swapped for a link after it was opened and judged is never followed, and a name taken at the
//! target meanwhile is never replaced (`EEXIST`). `std` has no `renameat`; this is the one place that calls it.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;

/// One name inside a folder: not empty, not `.` or `..`, no `/` (the kernel would walk a path) and no NUL.
fn one_name(name: &OsStr) -> std::io::Result<CString> {
    let b = name.as_bytes();
    if b.is_empty() || b == b"." || b == b".." || b.contains(&b'/') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is not one name inside a folder", name.to_string_lossy())));
    }
    Ok(CString::new(b)?)
}

/// Move `from` in the open folder `from_dir` to `to` in the open folder `to_dir`; `to` must not exist.
pub fn rename_at(from_dir: &File, from: &OsStr, to_dir: &File, to: &OsStr) -> std::io::Result<()> {
    let (from, to) = (one_name(from)?, one_name(to)?);
    // SAFETY: both descriptors are open folders borrowed for the whole call; both names are NUL-terminated C strings that live until
    // the call returns and that `renameat2` only reads; the call takes no other pointer and keeps none.
    let r = unsafe { libc::renameat2(from_dir.as_raw_fd(), from.as_ptr(), to_dir.as_raw_fd(), to.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::open_flags::O_DIRECTORY;
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    fn dir(p: &std::path::Path) -> File {
        OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(p).unwrap()
    }

    #[test]
    fn a_name_moves_between_open_folders_and_never_replaces_one() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("f"), "one").unwrap();
        std::fs::write(b.join("taken"), "two").unwrap();
        let (da, db) = (dir(&a), dir(&b));
        let e = rename_at(&da, OsStr::new("f"), &db, OsStr::new("taken")).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::EEXIST), "a taken name is not replaced");
        assert_eq!(std::fs::read_to_string(b.join("taken")).unwrap(), "two");
        rename_at(&da, OsStr::new("f"), &db, OsStr::new("g")).unwrap();
        assert_eq!(std::fs::read_to_string(b.join("g")).unwrap(), "one");
        assert!(!a.join("f").exists());
        for bad in ["", ".", "..", "x/y"] {
            assert!(rename_at(&db, OsStr::new(bad), &da, OsStr::new("z")).is_err(), "{bad:?}");
            assert!(rename_at(&db, OsStr::new("g"), &da, OsStr::new(bad)).is_err(), "{bad:?}");
        }
    }
}
