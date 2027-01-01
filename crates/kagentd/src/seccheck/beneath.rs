//! Files of a repository opened beneath its folder only (security-checks.md section 16.1, security work): `openat2` with
//! `RESOLVE_BENEATH` and `RESOLVE_NO_SYMLINKS`, so the kernel itself refuses a link on any part of the way, a `..` that leads out and an
//! absolute name before anything is opened. Without that call (Linux before 5.6) nothing is opened and the check fails.

use std::ffi::CString;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use super::code::Looked;

/// The folder of a repository, held open.
pub struct Beneath(File);

impl Beneath {
    pub fn open(dir: &Path) -> Result<Self, &'static str> {
        let folder = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC).open(dir);
        folder.map(Self).map_err(|_| "the folder could not be opened")
    }

    /// The tracked file `name` (bytes as git gives them), a regular file, with what its own descriptor says of it; else what it is.
    pub fn file(&self, name: &[u8]) -> Result<(File, Metadata), Looked> {
        let name = CString::new(name).map_err(|_| Looked::NotAFile)?;
        // SAFETY: `open_how` is plain numbers, for which zero is the documented "nothing asked".
        let mut how: libc::open_how = unsafe { std::mem::zeroed() };
        // Never a wait on a pipe.
        how.flags = (libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY) as u64;
        how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS;
        // SAFETY: the descriptor is open, the name ends with a NUL, and the size is that of the structure handed over.
        let fd = unsafe { libc::syscall(libc::SYS_openat2, self.0.as_raw_fd(), name.as_ptr(), &how, std::mem::size_of::<libc::open_how>()) };
        if fd < 0 {
            return Err(match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::ENOENT | libc::ENOTDIR) => Looked::Gone,
                // A link on the way, a way that leads out, a socket.
                Some(libc::ELOOP | libc::EXDEV | libc::ENXIO) => Looked::NotAFile,
                _ => Looked::Unreadable,
            });
        }
        // SAFETY: the call gave a new descriptor that nothing else holds.
        let file = unsafe { File::from_raw_fd(fd as i32) };
        match file.metadata() {
            Ok(meta) if meta.is_file() => Ok((file, meta)),
            Ok(_) => Err(Looked::NotAFile),
            Err(_) => Err(Looked::Unreadable),
        }
    }
}

/// The text of an opened file of at most `max` bytes.
pub fn text((file, meta): (File, Metadata), max: u64) -> Looked {
    if meta.len() > max {
        return Looked::Large;
    }
    let mut bytes = Vec::new();
    if file.take(max + 1).read_to_end(&mut bytes).is_err() {
        return Looked::Unreadable;
    }
    match () {
        _ if bytes.len() as u64 > max => Looked::Large,
        _ if bytes.contains(&0) => Looked::Binary,
        _ => Looked::Text(String::from_utf8_lossy(&bytes).into_owned()),
    }
}
