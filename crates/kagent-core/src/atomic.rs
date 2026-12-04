//! A file written whole: a temporary file of its own in the same folder, then a rename over the old one. THE helper for every
//! store: two saves of one file at once (one fixed temporary name for both) made one fail with "No such file", or renamed the
//! other's half-written file into place. Each write here has a name no other write has (process id and a counter, and the file
//! is created with `create_new`, so a leftover of a crash is never reused: its rights would not be ours).
//!
//! A file that must be private is created with its rights (`Options::private`): the temporary file is 0600 from its first
//! byte, never a `chmod` after the write. Folders are the caller's: this does not create them.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// How a file is written. `Options::default()`: the rights a new file gets (umask), no sync.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// The rights of the file, set when it is created (and so before any byte is in it). `None`: the default of a new file.
    pub mode: Option<u32>,
    /// Flush the file to disk before the rename, for a store that must survive a power cut whole.
    pub sync: bool,
}

impl Options {
    /// 0600 from the first byte.
    pub const PRIVATE: Options = Options { mode: Some(0o600), sync: false };
    /// 0600 from the first byte, and synced before the rename.
    pub const PRIVATE_SYNCED: Options = Options { mode: Some(0o600), sync: true };
    pub const SYNCED: Options = Options { mode: None, sync: true };
}

fn temp_of(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Write `data` to `path` whole, or leave the old file as it was.
pub fn write_with(path: &Path, data: &[u8], opts: Options) -> std::io::Result<()> {
    let tmp = temp_of(path);
    let written = (|| {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        if let Some(m) = opts.mode {
            o.mode(m);
        }
        let mut f = o.open(&tmp)?;
        if let Some(m) = opts.mode {
            // The umask may have taken bits from the creation mode; this only widens to what was asked, never before the data.
            f.set_permissions(std::fs::Permissions::from_mode(m))?;
        }
        f.write_all(data)?;
        if opts.sync {
            f.sync_all()?;
        }
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `write_with` with the default rights and no sync.
pub fn write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_with(path, data, Options::default())
}

/// `write_with` for async code: on a blocking thread.
pub async fn write_with_async(path: &Path, data: Vec<u8>, opts: Options) -> std::io::Result<()> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || write_with(&path, &data, opts)).await.map_err(std::io::Error::other)?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N writers of distinct, full contents and readers at once on one file: every write succeeds, a reader only ever finds one
    /// of the contents complete, and no temporary file is left.
    #[test]
    fn writers_and_readers_of_one_file_at_once_never_fail_and_never_see_half_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let content = |i: u8| vec![b'a' + i; 200_000];
        write(&path, &content(0)).unwrap();
        std::thread::scope(|s| {
            for i in 0..8u8 {
                let (p, c) = (&path, content(i));
                s.spawn(move || {
                    for _ in 0..40 {
                        write_with(p, &c, Options { mode: Some(0o600), sync: i % 2 == 0 }).unwrap();
                    }
                });
                s.spawn(move || {
                    for _ in 0..60 {
                        let got = std::fs::read(p).unwrap();
                        assert_eq!(got.len(), 200_000, "a whole file");
                        assert!(got.iter().all(|b| *b == got[0] && (b'a'..b'a' + 8).contains(b)), "one writer's content, not a mix");
                    }
                });
            }
        });
        let left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, ["s.json"], "no temporary file is left");
    }

    #[test]
    fn a_private_file_is_0600_even_over_a_wider_one_and_a_failed_write_leaves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_with(&path, b"new", Options::PRIVATE_SYNCED).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let missing = dir.path().join("no-such-folder").join("f");
        assert!(write(&missing, b"x").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing left behind");
    }

    #[tokio::test]
    async fn the_async_form_writes_the_same_way() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        write_with_async(&path, b"x".to_vec(), Options::PRIVATE).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
    }
}
