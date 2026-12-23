//! The `open(2)` flags KAgent's confined opens need, from ONE definition. The numbers differ by architecture (x86_64: `O_DIRECTORY`
//! 0o200000, `O_NOFOLLOW` 0o400000; aarch64 and arm: 0o40000 and 0o100000, where 0o200000 is `O_DIRECT` and 0o400000 `O_LARGEFILE`),
//! so they come from the `libc` crate, which has them per target and can never be wrong for the machine it is built for. Nobody
//! writes an octal flag by hand: `tests/open_flags_guard.rs` fails on one.

/// Never open through a link as the last part of the path (`ELOOP` when it is one).
pub const O_NOFOLLOW: i32 = libc::O_NOFOLLOW;
/// The path must be a folder (`ENOTDIR` when it is not).
pub const O_DIRECTORY: i32 = libc::O_DIRECTORY;
/// Never wait on a FIFO or a device at open.
pub const O_NONBLOCK: i32 = libc::O_NONBLOCK;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ka-flags-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_follow_refuses_a_link() {
        let d = temp();
        std::fs::write(d.join("f"), b"x").unwrap();
        std::os::unix::fs::symlink(d.join("f"), d.join("l")).unwrap();
        let e = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(d.join("l")).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ELOOP), "a link is not followed");
        assert!(OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(d.join("f")).is_ok(), "a plain file still opens");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn directory_flag_refuses_a_file_and_takes_a_folder() {
        let d = temp();
        std::fs::write(d.join("f"), b"x").unwrap();
        let e = OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(d.join("f")).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ENOTDIR), "a file is not a folder");
        assert!(OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(&d).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
