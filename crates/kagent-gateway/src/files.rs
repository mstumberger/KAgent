//! `<config>/gateway/` (remote.md section 5.3): 0700, each file 0600, written whole and never through a link. A file is judged on the open
//! descriptor, so what was checked is what is read.

use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kagent_core::atomic::{write_with, Options};
use kagent_core::remote::{Refusal, Unsafe};

/// More than any key or certificate chain needs.
const MOST: u64 = 1 << 20;

pub struct Folder {
    pub path: PathBuf,
    /// The user who must own the folder and everything in it.
    pub uid: u32,
}

/// Why a file could not be opened for reading.
#[derive(Debug, PartialEq, Eq)]
pub enum Unopened {
    Missing,
    Link,
    Unreadable,
}

/// Open `path` itself: not what a link of that name points to, and without waiting on a pipe.
pub fn open_plain(path: &Path) -> Result<std::fs::File, Unopened> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Unopened::Missing,
        _ if e.raw_os_error() == Some(libc::ELOOP) => Unopened::Link,
        _ => Unopened::Unreadable,
    })
}

pub fn read_all(file: std::fs::File) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    file.take(MOST).read_to_end(&mut out)?;
    Ok(out)
}

impl Folder {
    pub fn of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn judge(&self, path: &Path, m: &std::fs::Metadata) -> Result<(), Refusal> {
        let why = if m.file_type().is_symlink() {
            Unsafe::Link
        } else if m.uid() != self.uid {
            Unsafe::NotOwned
        } else if m.mode() & 0o077 != 0 {
            Unsafe::Readable
        } else {
            return Ok(());
        };
        Err(Refusal::UnsafeFile(path.display().to_string(), why))
    }

    /// The folder and everything in it (status 21). A folder that is not there holds nothing unsafe.
    pub fn check(&self) -> Result<(), Refusal> {
        let unreadable = |p: &Path| Refusal::Certificate(format!("{} cannot be read", p.display()));
        match std::fs::symlink_metadata(&self.path) {
            Ok(m) => self.judge(&self.path, &m)?,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(unreadable(&self.path)),
        }
        for entry in std::fs::read_dir(&self.path).map_err(|_| unreadable(&self.path))? {
            let path = entry.map_err(|_| unreadable(&self.path))?.path();
            match std::fs::symlink_metadata(&path) {
                Ok(m) => self.judge(&path, &m)?,
                // The daemon replaced a file meanwhile: what is read is judged again when it is read.
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(unreadable(&path)),
            }
        }
        Ok(())
    }

    /// The content of one file, `None` when it is not there. The same checks on the open file.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Refusal> {
        let path = self.of(name);
        let shown = path.display().to_string();
        let unreadable = || Refusal::Certificate(format!("{shown} cannot be read"));
        let file = match open_plain(&path) {
            Ok(f) => f,
            Err(Unopened::Missing) => return Ok(None),
            Err(Unopened::Link) => return Err(Refusal::UnsafeFile(shown, Unsafe::Link)),
            Err(Unopened::Unreadable) => return Err(unreadable()),
        };
        let m = file.metadata().map_err(|_| unreadable())?;
        self.judge(&path, &m)?;
        if !m.is_file() {
            return Err(Refusal::UnsafeFile(shown, Unsafe::NotAFile));
        }
        read_all(file).map(Some).map_err(|_| unreadable())
    }

    /// 0600 from the first byte, by a rename over the old name.
    pub fn write(&self, name: &str, data: &[u8]) -> Result<(), Refusal> {
        let path = self.of(name);
        write_with(&path, data, Options::PRIVATE_SYNCED).map_err(|_| Refusal::Certificate(format!("{} cannot be written", path.display())))
    }
}
