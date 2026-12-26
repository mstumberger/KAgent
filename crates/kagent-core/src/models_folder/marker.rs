//! The folder's own mark (models-folder.md section 2, fix round S1): a random id in `<root>/kagent/.folder-id`, recorded in the pin.
//! A device number is reused per slot and the root of a fresh file system often has the same inode, so `(dev, ino)` alone can take
//! another disk at the same path for the pinned folder; the mark cannot be guessed by a disk that was never this folder. With a mark
//! in the pin, the folder is the pinned one when the mark matches (a remount with a new device number stays ready), and never when it
//! does not. The file is read through the held root, no link followed at either name, and is data: only compared.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use super::admit::{open_nofollow, under, Refused};
use super::ModelsRoot;
use crate::platform::open_flags::O_NOFOLLOW;

/// The mark's name below `<root>/kagent/`.
pub const MARKER: &str = ".folder-id";
/// A mark is 32 lowercase hex characters (128 random bits).
const LEN: usize = 32;

fn plain(s: &str) -> bool {
    s.len() == LEN && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The mark of the folder held by `dir`, when it has one that reads as a mark.
pub(super) fn read(dir: &File) -> Option<String> {
    let k = open_nofollow(&under(dir, OsStr::new(super::scan::OWN))).ok()?;
    if !k.metadata().ok()?.is_dir() {
        return None;
    }
    let mut f = open_nofollow(&under(&k, OsStr::new(MARKER))).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    Read::by_ref(&mut f).take(LEN as u64 + 2).read_to_string(&mut text).ok()?;
    let text = text.trim_end().to_string();
    plain(&text).then_some(text)
}

/// 128 random bits from the kernel, as hex.
fn random() -> std::io::Result<String> {
    let mut b = [0u8; LEN / 2];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

impl ModelsRoot {
    /// The folder's mark: the one there, or a new one written (0600, never over an existing name, never through a link) under `kagent/`.
    /// Called only where the folder is known to be the pinned one or the owner just chose it; never to make another disk ready.
    pub fn mark(&self) -> Result<String, Refused> {
        if let Some(m) = read(&self.dir) {
            return Ok(m);
        }
        let shown = self.real.join(super::scan::OWN).join(MARKER);
        let kagent = self.own_folder()?;
        let id = random().map_err(|e| Refused(format!("{} could not be made ({e})", shown.display())))?;
        let made = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(O_NOFOLLOW).open(under(&kagent, OsStr::new(MARKER)));
        match made {
            Ok(mut f) => f.write_all(format!("{id}\n").as_bytes()).and_then(|()| f.sync_all()).map_err(|e| Refused(format!("{} could not be written ({e})", shown.display())))?,
            // Made at the same moment by another step of this daemon: that one counts.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return read(&self.dir).ok_or_else(|| Refused(format!("{} is there and is not a mark of KAgent's", shown.display()))),
            Err(e) => return Err(Refused(format!("{} could not be made ({e})", shown.display()))),
        }
        Ok(id)
    }

    /// The mark there now, read through the held root (none when there is none).
    pub fn mark_now(&self) -> Option<String> {
        read(&self.dir)
    }
}

/// Whether `path` is the mark's place below a models folder (never offered as a model file, never moved as one).
pub fn is_marker(rel: &Path) -> bool {
    rel == Path::new(super::scan::OWN).join(MARKER)
}
