//! Nothing outside the repository is opened (security-checks.md section 16.1): a name with `..` in a crafted index, a linked folder.

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::checks::Outcome;
use super::test_rig::rig;
use super::tests_code::token;
use super::tests_code_runs::{direct, planted};

/// Counts how often a file is opened, by inotify.
struct Opened(libc::c_int);

impl Opened {
    fn watch(path: &Path) -> Self {
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: plain calls with a valid, NUL-terminated path; the descriptor is closed in `drop`.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            assert!(fd >= 0 && libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_OPEN) >= 0);
            Self(fd)
        }
    }

    fn any(&self) -> bool {
        let mut buf = [0u8; 4096];
        // SAFETY: the buffer is as long as said.
        unsafe { libc::read(self.0, buf.as_mut_ptr().cast(), buf.len()) > 0 }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: the descriptor is this value's own.
        unsafe { libc::close(self.0) };
    }
}

#[tokio::test]
async fn crafted_index_name_outside() {
    let r = rig();
    let outside = r.home.join("outside.pem");
    std::fs::write(&outside, format!("key = \"{}\"\n", token())).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o644)).unwrap();
    let t = planted(&r, "work", &[("zz/outside.pem", "x\n")]);
    let index = PathBuf::from(&t.value).join(".git/index");
    let mut bytes = std::fs::read(&index).unwrap();
    let at = bytes.windows(14).position(|w| w == b"zz/outside.pem").unwrap();
    bytes[at..at + 2].copy_from_slice(b"..");
    // An index whose checksum is all zero is not compared (git-config, index.skipHash).
    let end = bytes.len() - 20;
    bytes[end..].fill(0);
    std::fs::write(&index, bytes).unwrap();
    let opened = Opened::watch(&outside);
    for (check, found) in [("files", 1), ("secrets", 0)] {
        let report = direct(&r, &t, check, |_| {}).await;
        assert_eq!(report.outcome, Outcome::Ran, "{check}");
        assert!(report.note.as_deref().unwrap().contains("1 not regular files"), "{check}: {:?}", report.note);
        assert_eq!(report.found.len(), found, "{check}: the name alone, not the mode of a file outside");
        assert!(!opened.any(), "{check}: a file outside the repository was opened");
    }
    assert!(std::fs::read(&outside).is_ok() && opened.any(), "the watch works");
}

#[tokio::test]
async fn a_linked_folder_gives_no_mode_and_opens_nothing() {
    let r = rig();
    let away = r.home.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("id_rsa"), "made up\n").unwrap();
    std::fs::set_permissions(away.join("id_rsa"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let t = planted(&r, "work", &[("in/id_rsa", "x\n")]);
    let folder = PathBuf::from(&t.value).join("in");
    std::fs::remove_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&away, &folder).unwrap();
    let opened = Opened::watch(&away.join("id_rsa"));
    let report = direct(&r, &t, "files", |_| {}).await;
    assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, 1));
    assert!(!opened.any(), "a file behind a link was opened");
}
