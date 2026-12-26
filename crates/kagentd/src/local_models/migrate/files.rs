//! A blob of Ollama's store made a file of the library (local-models.md section 13D.3 step 3; security work). The blob is opened
//! read-only through no link and hashed; it is hard linked to `<target>.migrating`, which must then be the same inode as the open blob
//! and the same size (a link swapped in between the hash and the link is caught here), and only then put into place without replacing anything (`link`, then unlink of the temp). A copy is made
//! only when the caller allows it, hashed while it is written, synced and compared. Nothing in Ollama's folder is written, renamed or
//! removed: the only paths changed are the temp and the target, both inside the models folder. These functions block: they run off the
//! request thread.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::super::{gguf, shards};
use super::store::{self, Blob};

/// Cancel is looked at between chunks of this size.
pub const CHUNK: u64 = 64 * 1024 * 1024;
const BUF: usize = 1024 * 1024;
const EPERM: i32 = 1;
const EXDEV: i32 = 18;
const ENOSPC: i32 = 28;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    Link,
    Copy,
}

/// A file that is in place: where, its inode, size and hash, and how it came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Placed {
    pub target: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub sha256: String,
    pub how: How,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// The link is not possible here (another file system, `fs.protected_hardlinks`): a copy may be made.
    NoLink(String),
    /// The copy found no room.
    NoSpace(String),
    Cancelled,
    /// Anything else, in words: the model is not moved.
    Bad(String),
}

impl Fail {
    pub fn text(&self) -> String {
        match self {
            Fail::NoLink(s) | Fail::NoSpace(s) | Fail::Bad(s) => s.clone(),
            Fail::Cancelled => "cancelled".into(),
        }
    }
}

/// What the work is given: the stop, the bytes done so far, and the link (a seam the tests replace).
pub struct Io<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u64) + Sync),
    pub link: fn(&Path, &Path) -> std::io::Result<()>,
}

/// The link the daemon makes: `link(2)`, which never follows a link at the source.
pub fn hard_link(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::hard_link(src, dst)
}

/// The name a file has while it is checked: `<target>.migrating` (not `.gguf`, so the library scan never sees it).
pub fn temp_of(target: &Path) -> PathBuf {
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".migrating");
    target.with_file_name(name)
}

/// The room a copy needs: its size and 10 %.
pub fn room_for(size: u64) -> u64 {
    size + size / 10
}

fn hex(d: impl AsRef<[u8]>) -> String {
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Read `f` from the start to its end, hashing (and writing to `out`, when given); the stop is looked at between chunks.
fn stream(f: &mut File, mut out: Option<&mut File>, io: &Io<'_>) -> Result<String, Fail> {
    f.seek(SeekFrom::Start(0)).map_err(|e| Fail::Bad(format!("the blob cannot be read ({e})")))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let (mut done, mut since) = (0u64, 0u64);
    loop {
        let n = f.read(&mut buf).map_err(|e| Fail::Bad(format!("the blob cannot be read ({e})")))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if let Some(o) = out.as_deref_mut() {
            o.write_all(&buf[..n]).map_err(|e| if e.raw_os_error() == Some(ENOSPC) { Fail::NoSpace("the disk of the models folder is full".into()) } else { Fail::Bad(format!("the copy cannot be written ({e})")) })?;
        }
        done += n as u64;
        since += n as u64;
        if since >= CHUNK {
            since = 0;
            (io.progress)(done);
            if io.cancel.load(Ordering::SeqCst) {
                return Err(Fail::Cancelled);
            }
        }
    }
    (io.progress)(done);
    Ok(hex(h.finalize()))
}

/// The blob open and checked: under the canonical blobs folder through no link, its size, its SHA-256 equal to the digest, a GGUF
/// header that reads. Answers the open file and its `(dev, ino)`.
fn checked_blob(blobs: &Path, blob: &Blob, io: &Io<'_>) -> Result<(File, (u64, u64)), Fail> {
    let mut f = store::open_blob(blobs, blob).map_err(Fail::Bad)?;
    let m = f.metadata().map_err(|e| Fail::Bad(format!("the blob cannot be read ({e})")))?;
    let sha = stream(&mut f, None, io)?;
    if sha != blob.hex {
        return Err(Fail::Bad(format!("the blob sha256-{}... does not hash to its name: it changed or is damaged", &blob.hex[..12])));
    }
    f.seek(SeekFrom::Start(0)).map_err(|e| Fail::Bad(format!("the blob cannot be read ({e})")))?;
    gguf::read_from(&mut f).map_err(|e| Fail::Bad(format!("the blob is not a GGUF llama.cpp reads ({e})")))?;
    Ok((f, (m.dev(), m.ino())))
}

/// The target's folder made inside the models folder (checked before and after, as section 13B.3), and the target and its temp free.
fn ready_target(target: &Path, models_dir: &Path) -> Result<PathBuf, Fail> {
    let parent = target.parent().ok_or_else(|| Fail::Bad("the target has no folder".into()))?;
    // The models folder is never made here (models-folder.md section 3): on an unmounted disk that would make it on another one.
    if !std::fs::symlink_metadata(models_dir).is_ok_and(|m| m.is_dir()) {
        return Err(Fail::Bad(format!("the models folder {} is not there: nothing is moved into it", models_dir.display())));
    }
    if !shards::folder_inside(parent, models_dir) {
        return Err(Fail::Bad(format!("{} is not a folder inside the models folder", parent.display())));
    }
    std::fs::create_dir_all(parent).map_err(|e| Fail::Bad(format!("{} cannot be made ({e})", parent.display())))?;
    if !shards::inside(parent, models_dir) {
        return Err(Fail::Bad(format!("{} is not inside the models folder (a link?)", parent.display())));
    }
    if std::fs::symlink_metadata(target).is_ok() {
        return Err(Fail::Bad(format!("{} is already there", target.display())));
    }
    let temp = temp_of(target);
    if std::fs::symlink_metadata(&temp).is_ok() {
        return Err(Fail::Bad(format!("a leftover {} is in the way", temp.display())));
    }
    Ok(temp)
}

/// Whether the file at `p` (its own entry) is the regular file `(dev, ino)` of `size` bytes.
fn is_file_of(p: &Path, id: (u64, u64), size: u64) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file() && (m.dev(), m.ino()) == id && m.len() == size)
}

/// The temp goes into place by `link(temp, target)` and the unlink of the temp: `link` fails with `EEXIST` when a file appeared at the
/// target meanwhile, so nothing is ever replaced (a `rename` would replace it).
pub(crate) fn into_place(temp: &Path, target: &Path) -> Result<(), Fail> {
    let linked = std::fs::hard_link(temp, target);
    let _ = std::fs::remove_file(temp);
    linked.map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => Fail::Bad(format!("{} appeared meanwhile: nothing was replaced", target.display())),
        _ => Fail::Bad(format!("{} could not be put in place ({e})", target.display())),
    })
}

/// Hard link the blob to `target` (inside `models_dir`). `NoLink` when the file system refuses a link (a copy may follow).
pub fn link_one(blobs: &Path, blob: &Blob, target: &Path, models_dir: &Path, io: &Io<'_>) -> Result<Placed, Fail> {
    let temp = ready_target(target, models_dir)?;
    let (_open, id) = checked_blob(blobs, blob, io)?;
    if let Err(e) = (io.link)(&blob.path(blobs), &temp) {
        if std::fs::symlink_metadata(&temp).is_ok() {
            let _ = std::fs::remove_file(&temp);
        }
        return Err(match e.raw_os_error() {
            Some(EXDEV) => Fail::NoLink("Ollama's folder is on another file system".into()),
            Some(EPERM) => Fail::NoLink("the system refuses a link to a file of another user (fs.protected_hardlinks)".into()),
            _ => Fail::Bad(format!("the link could not be made ({e})")),
        });
    }
    // The link must be the blob that was hashed: a regular file, the same inode, the same size.
    if !is_file_of(&temp, id, blob.size) {
        let _ = std::fs::remove_file(&temp);
        return Err(Fail::Bad("the linked file is not the blob that was checked: nothing was put in place".into()));
    }
    into_place(&temp, target)?;
    Ok(Placed { target: target.to_path_buf(), dev: id.0, ino: id.1, size: blob.size, sha256: blob.hex.clone(), how: How::Link })
}

/// Copy the blob to `target`: hashed while written, synced, compared, then put into place. The caller checked the free space.
pub fn copy_one(blobs: &Path, blob: &Blob, target: &Path, models_dir: &Path, io: &Io<'_>) -> Result<Placed, Fail> {
    let temp = ready_target(target, models_dir)?;
    let mut src = store::open_blob(blobs, blob).map_err(Fail::Bad)?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).custom_flags(store::O_NOFOLLOW).open(&temp).map_err(|e| Fail::Bad(format!("{} cannot be made ({e})", temp.display())))?;
    let done = stream(&mut src, Some(&mut out), io).and_then(|sha| {
        out.sync_all().map_err(|e| Fail::Bad(format!("the copy cannot be synced ({e})")))?;
        if sha != blob.hex {
            return Err(Fail::Bad(format!("the copy of sha256-{}... does not hash to its name: the blob changed or is damaged", &blob.hex[..12])));
        }
        let mut back = File::open(&temp).map_err(|e| Fail::Bad(format!("the copy cannot be read ({e})")))?;
        gguf::read_from(&mut back).map_err(|e| Fail::Bad(format!("the copy is not a GGUF llama.cpp reads ({e})")))?;
        Ok(sha)
    });
    let sha = match done {
        Ok(s) => s,
        Err(e) => {
            drop(out);
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
    };
    let m = out.metadata().map_err(|e| Fail::Bad(format!("the copy cannot be read ({e})")))?;
    drop(out);
    if !is_file_of(&temp, (m.dev(), m.ino()), blob.size) {
        let _ = std::fs::remove_file(&temp);
        return Err(Fail::Bad("the copy is not the file that was written: nothing was put in place".into()));
    }
    into_place(&temp, target)?;
    Ok(Placed { target: target.to_path_buf(), dev: m.dev(), ino: m.ino(), size: blob.size, sha256: sha, how: How::Copy })
}
