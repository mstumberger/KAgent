//! The home rule of the owner's file tools (tools.md section 4, `write_file`; security work): the file that is really written is
//! judged, not the name as typed. The folder is resolved through every link, and so is a link as the last part of the path (a
//! chain too); the resolved file must be under the resolved `$HOME`. A dangling link as the last part is refused, wherever it
//! points: a file is never created through a link. The read and the write then open the resolved folder, check that the folder
//! opened is the one judged (its real path through `/proc/self/fd`), and open the file inside it with `O_NOFOLLOW` and `O_NONBLOCK`,
//! so a link or a folder put in place after the check is refused and a FIFO never blocks a thread. The flags come from `platform::open_flags`.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::sandbox::confine::{fd_path, real_of};

use crate::platform::open_flags::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};

mod opened;
pub(crate) use opened::{open_async, text_async, write_async as write_opened, Stop, STOPPED};

/// `ELOOP`: the last part is a link and `O_NOFOLLOW` was given.
const ELOOP: i32 = 40;

/// Why a path is not written.
#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    /// Not under `$HOME`, the home folder itself, or its folder does not exist (each caller words it).
    Outside,
    /// A link as the last part that leaves the home folder or leads nowhere: the sentence names the path as typed.
    Link(String),
}

/// `~/x` is the home folder's, `~` the home folder, anything else as typed.
pub(crate) fn expand(home: &Path, p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if p == "~" => home.to_path_buf(),
        None => PathBuf::from(p),
    }
}

fn inside(p: &Path, home: &Path) -> bool {
    p.starts_with(home) && p != home
}

/// The resolved file a write of `typed` changes under `home`, or why it is refused. Nothing is created or changed.
pub(crate) fn target(home: &Path, typed: &str) -> Result<PathBuf, Refused> {
    let path = expand(home, typed);
    let real_home = home.canonicalize().map_err(|_| Refused::Outside)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Refused::Outside);
    };
    let mut full = parent.canonicalize().map_err(|_| Refused::Outside)?.join(name);
    if std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
        full = std::fs::canonicalize(&full).map_err(|_| Refused::Link(format!("{typed} is a link whose target does not exist (or its links loop): a file is never created through a link, so nothing was written")))?;
        if !inside(&full, &real_home) {
            return Err(Refused::Link(format!("{typed} is a link to a place outside your home directory, so nothing was written")));
        }
    }
    inside(&full, &real_home).then_some(full).ok_or(Refused::Outside)
}

/// Whether the nearest existing folder of `dir` (itself or a folder above it) resolves inside `home` or is it: a folder created
/// below it then stays inside. A dangling link on the way counts as outside.
pub(crate) fn existing_inside(home: &Path, dir: &Path) -> bool {
    let Ok(real_home) = home.canonicalize() else { return false };
    let Some(first) = dir.ancestors().find(|a| std::fs::symlink_metadata(a).is_ok()) else { return false };
    std::fs::canonicalize(first).is_ok_and(|r| r.starts_with(&real_home))
}

/// The folder of the resolved file `real`, opened, and the file's name. The folder opened must be the one judged.
pub(crate) fn open_parent(real: &Path) -> Result<(File, OsString), String> {
    let (Some(dir), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(format!("{} names no file", real.display()));
    };
    let d = OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if real_of(&d)? != dir {
        return Err(format!("the folder of {} changed while it was checked, so nothing was done", real.display()));
    }
    Ok((d, name.to_os_string()))
}

/// The folder of the resolved file `real`, opened and checked as for a write, and the path of the file through it
/// (`/proc/self/fd/<n>/<name>`): a rename or a removal at that path stays in the folder judged. Keep the `File` while the path is used.
pub(crate) fn in_folder(real: &Path) -> Result<(File, PathBuf), String> {
    let (dir, name) = open_parent(real)?;
    let at = fd_path(&dir).join(name);
    Ok((dir, at))
}

pub(crate) fn link_refused(real: &Path) -> String {
    format!("{} became a link after it was checked: a file is never written through one", real.display())
}

/// The text of the resolved file `real`. The outer error refuses (a link or folder swapped in, not a regular file); the inner one
/// is the ordinary I/O error (none there, not readable, not text).
pub(crate) fn read(real: &Path) -> Result<std::io::Result<String>, String> {
    let (dir, name) = open_parent(real)?;
    let mut f = match OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(fd_path(&dir).join(name)) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(ELOOP) => return Err(link_refused(real)),
        Err(e) => return Ok(Err(e)),
    };
    if !f.metadata().map_err(|e| format!("{}: {e}", real.display()))?.is_file() {
        return Err(format!("{} is not a regular file", real.display()));
    }
    let mut text = String::new();
    Ok(f.read_to_string(&mut text).map(|_| text))
}

/// Write `content` to the resolved file `real` (`create_new`: it must not exist yet). Opened without truncating, checked to be a
/// regular file, then cut and written.
pub(crate) fn write(real: &Path, content: &str, create_new: bool) -> Result<(), String> {
    write_bytes(real, content.as_bytes(), create_new)
}

/// `write` of bytes (a backup put back by an undo).
pub(crate) fn write_bytes(real: &Path, content: &[u8], create_new: bool) -> Result<(), String> {
    let (dir, name) = open_parent(real)?;
    let mut opts = OpenOptions::new();
    opts.write(true).custom_flags(O_NOFOLLOW | O_NONBLOCK);
    if create_new {
        opts.create_new(true);
    } else {
        opts.create(true);
    }
    let mut f = opts.open(fd_path(&dir).join(name)).map_err(|e| match e.raw_os_error() {
        Some(ELOOP) => link_refused(real),
        Some(17) => format!("{} already exists (mode create)", real.display()),
        Some(6) => format!("{} is not a regular file", real.display()),
        _ => format!("{}: {e}", real.display()),
    })?;
    if !f.metadata().map_err(|e| format!("{}: {e}", real.display()))?.is_file() {
        return Err(format!("{} is not a regular file", real.display()));
    }
    f.set_len(0).and_then(|_| f.write_all(content)).map_err(|e| format!("{}: {e}", real.display()))
}

/// `read` on a blocking thread.
pub(crate) async fn read_async(real: PathBuf) -> Result<std::io::Result<String>, String> {
    tokio::task::spawn_blocking(move || read(&real)).await.map_err(|e| format!("the read did not finish: {e}"))?
}

/// `write` on a blocking thread.
pub(crate) async fn write_async(real: PathBuf, content: String, create_new: bool) -> Result<(), String> {
    tokio::task::spawn_blocking(move || write(&real, &content, create_new)).await.map_err(|e| format!("the write did not finish: {e}"))?
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod race_tests;
