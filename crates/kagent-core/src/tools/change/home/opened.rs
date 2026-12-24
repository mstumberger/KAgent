//! The file of an owner's write, opened ONCE (tools.md section 4; security work): the checked folder, then the file in it to read and
//! to write with the no-follow flag. The old content is read from that open file and the same open file is cut and written, so the
//! file read (the backup, `append`, `edit_file`) and the file written are one. A judgment of the call (`judged.rs`) is checked on the
//! open: the path, and the device and inode of the file there, or that there is none (then the file is created new). Right before the
//! cut the name is looked up again in the open folder: a file moved onto it after the open stops the write.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::super::judged::{self, FileId, Judged};
use super::{link_refused, open_parent};
use crate::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};
use crate::sandbox::confine::fd_path;

/// Why a write stops before anything is written.
#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
    /// Not the judged file, or the name changed after the open: `not_done`, nothing written.
    Changed,
    /// Written to the judged file, but its name stopped holding it during the write: the outcome for the name is unknown.
    Moved,
    /// Refused or failed: the sentence.
    Failed(String),
}

/// The checked folder of a resolved path and the file in it (`None`: no file there at the open).
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) path: PathBuf,
    dir: File,
    name: OsString,
    file: Option<File>,
}

fn not_regular(real: &Path) -> Stop {
    Stop::Failed(format!("{} is not a regular file", real.display()))
}

impl Opened {
    /// Open the resolved file `real` for a write judged as `judged` (`None`: the open is the judgment).
    pub(crate) fn open(real: &Path, judged: Option<&Judged>) -> Result<Opened, Stop> {
        let (dir, name) = open_parent(real).map_err(Stop::Failed)?;
        let file = match OpenOptions::new().read(true).write(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(fd_path(&dir).join(&name)) {
            Ok(f) => Some(f),
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => None,
            // A link where a file or nothing was judged: the target changed. Without a judgment: refused as a link.
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(if judged.is_some() { Stop::Changed } else { Stop::Failed(link_refused(real)) }),
            Err(e) if matches!(e.raw_os_error(), Some(libc::EISDIR) | Some(libc::ENXIO)) => return Err(not_regular(real)),
            Err(e) => return Err(Stop::Failed(format!("{}: {e}", real.display()))),
        };
        let found = match &file {
            Some(f) => {
                if !f.metadata().map_err(|e| Stop::Failed(format!("{}: {e}", real.display())))?.is_file() {
                    return Err(not_regular(real));
                }
                Some(judged::id_of(f).map_err(|e| Stop::Failed(format!("{}: {e}", real.display())))?)
            }
            None => None,
        };
        if !judged::matches(judged, real, found) {
            return Err(Stop::Changed);
        }
        Ok(Opened { path: real.to_path_buf(), dir, name, file })
    }

    /// Whether a file was there at the open.
    pub(crate) fn exists(&self) -> bool {
        self.file.is_some()
    }

    /// The text of the open file (`None`: there is none; an error: not readable or not UTF-8).
    pub(crate) fn text(&mut self) -> Option<std::io::Result<String>> {
        let f = self.file.as_mut()?;
        let mut text = String::new();
        Some(f.seek(SeekFrom::Start(0)).and_then(|_| f.read_to_string(&mut text)).map(|_| text))
    }

    /// Cut and write the open file while its name still names it; with none at the open, create the file new. Then the name is
    /// looked at once more: the file written (device and inode of the descriptor) comes back only when the name still holds it.
    pub(crate) fn write(&mut self, content: &[u8]) -> Result<FileId, Stop> {
        #[cfg(test)]
        judged::hook::run(&self.path);
        let shown = |e: std::io::Error| Stop::Failed(format!("{}: {e}", self.path.display()));
        let made;
        let f = match &mut self.file {
            Some(f) => {
                if !judged::still_named(&self.dir, &self.name, f) {
                    return Err(Stop::Changed);
                }
                f.set_len(0).and_then(|_| f.seek(SeekFrom::Start(0))).and_then(|_| f.write_all(content)).map_err(shown)?;
                &*f
            }
            None => {
                let mut f = OpenOptions::new().write(true).create_new(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(fd_path(&self.dir).join(&self.name)).map_err(|e| match e.raw_os_error() {
                    // Something was put at the name after the open: a file, a link, a folder.
                    Some(libc::EEXIST) => Stop::Changed,
                    _ => Stop::Failed(format!("{}: {e}", self.path.display())),
                })?;
                f.write_all(content).map_err(shown)?;
                made = f;
                &made
            }
        };
        #[cfg(test)]
        judged::hook::run_after(&self.path);
        if !judged::still_named(&self.dir, &self.name, f) {
            return Err(Stop::Moved);
        }
        judged::id_of(f).map_err(|e| Stop::Failed(format!("{}: {e}", self.path.display())))
    }
}

/// Why a write of a call that ended before it started is not done.
pub(crate) const STOPPED: &str = "the call was cancelled or timed out before the write began, so nothing was written";

/// `Opened::open` on a blocking thread.
pub(crate) async fn open_async(real: PathBuf, judged: Option<Judged>) -> Result<Opened, Stop> {
    tokio::task::spawn_blocking(move || Opened::open(&real, judged.as_ref())).await.map_err(|e| Stop::Failed(format!("the open did not finish: {e}")))?
}

/// The text of `o` on a blocking thread; `o` comes back with it.
pub(crate) async fn text_async(mut o: Opened) -> Result<(Opened, Option<std::io::Result<String>>), Stop> {
    tokio::task::spawn_blocking(move || {
        let t = o.text();
        (o, t)
    })
    .await
    .map_err(|e| Stop::Failed(format!("the read did not finish: {e}")))
}

/// `Opened::write` on a blocking thread: the file written. A call that was cancelled or timed out meanwhile (`cancel`) writes
/// nothing: the blocking write outlives the call's future, so it looks at the call's token before it starts.
pub(crate) async fn write_async(mut o: Opened, content: String, cancel: tokio_util::sync::CancellationToken) -> Result<FileId, Stop> {
    tokio::task::spawn_blocking(move || if cancel.is_cancelled() { Err(Stop::Failed(STOPPED.into())) } else { o.write(content.as_bytes()) }).await.map_err(|e| Stop::Failed(format!("the write did not finish: {e}")))?
}
