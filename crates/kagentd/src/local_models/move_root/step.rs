//! One file's move (models-folder.md section 8.1; security work). Never lose the only copy: on one file system the source gets a second
//! name at the destination (`link(2)`, which fails when the destination exists: nothing is replaced) and only then loses its old one; across
//! file systems a temp `<dst>.moving` is written, synced, read back and compared, put in place by `link(2)` (no replace), and only then the
//! source goes. Each state is in the journal before the action after it. The source is removed only when it is still the file of the plan
//! (its device and inode). These functions block: they run off the request thread.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use kagent_core::models_folder::ModelsRoot;
use sha2::{Digest, Sha256};

use super::journal::{sync_dir, temp_of, Base, Entry, How, Journal, Kind, Step};
use super::plan::{checked_in_data, checked_in_root};
use super::super::migrate::store::O_NOFOLLOW;
use super::super::LocalModels;

const EPERM: i32 = 1;
const EXDEV: i32 = 18;
const EOPNOTSUPP: i32 = 95;
const ENOSPC: i32 = 28;
const BUF: usize = 1 << 20;
const MB: u64 = 1024 * 1024;

/// Why the run stops before its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Tests: the daemon "was killed" right after a state was written.
    Killed,
    /// The journal could not be written, or there is no room: what was done is consistent.
    Halt(String),
}

/// What one file's move works with.
pub struct Ctx<'a> {
    pub lm: &'a LocalModels,
    pub root: &'a ModelsRoot,
    pub previous: Option<&'a ModelsRoot>,
    pub journal: &'a mut Journal,
    pub i: usize,
    /// The free space of the folder's disk in MB, asked before each copy.
    pub free_mb: &'a dyn Fn() -> Option<u64>,
}

fn hex(d: impl AsRef<[u8]>) -> String {
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file opened without following a link at its last name.
pub fn sha_of(p: &Path) -> std::io::Result<String> {
    let mut f = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

/// Whether the entry at `p` (its own) is the regular file `(dev, ino)` of `size` bytes.
pub fn is_file_of(p: &Path, id: (u64, u64), size: u64) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file() && (m.dev(), m.ino()) == id && m.len() == size)
}

/// Whether the source is still the file of the plan: the same identity, size and modification time.
pub fn source_is_planned(e: &Entry) -> bool {
    is_file_of(&e.from, (e.dev, e.ino), e.size_bytes) && super::super::shards::now_of(&e.from).is_some_and(|(_, t)| t == e.modified_ns)
}

impl Ctx<'_> {
    fn e(&self) -> Entry {
        self.journal.files[self.i].clone()
    }

    /// Write the file's state; a test's kill stops right after it.
    fn set(&mut self, st: Step, edit: impl FnOnce(&mut Entry)) -> Result<(), Stop> {
        let f = &mut self.journal.files[self.i];
        f.state = st;
        edit(f);
        self.journal.save(&self.lm.dirs.data).map_err(Stop::Halt)?;
        if *self.lm.moves.cfg.kill_after.lock().unwrap() == Some(st) {
            *self.lm.moves.cfg.kill_after.lock().unwrap() = None;
            return Err(Stop::Killed);
        }
        Ok(())
    }

    /// An end state with its reason.
    fn end(&mut self, st: Step, why: impl Into<String>) -> Result<(), Stop> {
        let why = why.into();
        tracing::info!("move: {} not moved: {why}", self.journal.files[self.i].from.display());
        self.set(st, |f| f.why = Some(why))
    }

    /// The source checked again now, as the plan checked it.
    fn source_now(&self, e: &Entry) -> Result<(), String> {
        let checked = match e.base {
            Base::Folder => checked_in_root(self.root, &e.from),
            Base::Previous => self.previous.ok_or_else(|| "the previous folder is not available now".to_string()).and_then(|p| checked_in_root(p, &e.from)),
            Base::Data => checked_in_data(&self.lm.dirs.data.join(if e.kind == Kind::Speech { "speech" } else { "ocr" }), &e.from),
        };
        checked?;
        if !source_is_planned(e) {
            return Err("it changed since the plan: look again".into());
        }
        Ok(())
    }

    /// Move the file: every way ends in an end state, a `Stop`, or (a kill) in the middle.
    pub fn run(&mut self) -> Result<(), Stop> {
        let e = self.e();
        if let Err(why) = self.source_now(&e) {
            return self.end(Step::Skipped, why);
        }
        if let Err(r) = self.root.destination(&e.to) {
            return self.end(Step::Failed, r.to_string());
        }
        if std::fs::symlink_metadata(&e.to).is_ok() {
            return self.duplicate(&e);
        }
        if std::fs::symlink_metadata(temp_of(&e.to)).is_ok() {
            return self.end(Step::Failed, format!("a leftover {} is in the way", temp_of(&e.to).display()));
        }
        // A record with a hash and no time (speech, OCR): the content is read before a rename (a copy reads it anyway).
        if e.how == How::Rename && !e.record_time {
            if let Some(want) = &e.record_sha256 {
                match sha_of(&e.from) {
                    Ok(h) if &h == want => {}
                    Ok(_) => return self.end(Step::Skipped, "its content is not the one KAgent recorded: not moved"),
                    Err(err) => return self.end(Step::Skipped, format!("it cannot be read ({err})")),
                }
            }
        }
        if e.how == How::Rename {
            match self.link_same(&e)? {
                true => {}
                false => return self.copy(&e),
            }
            return self.finish(&e);
        }
        self.copy(&e)
    }

    /// One file system: `link(src, dst)`. `false`: another file system after all (a copy follows).
    fn link_same(&mut self, e: &Entry) -> Result<bool, Stop> {
        self.set(Step::Linking, |_| {})?;
        let exdev = self.lm.moves.cfg.exdev.load(std::sync::atomic::Ordering::SeqCst);
        let made = if exdev { Err(std::io::Error::from_raw_os_error(EXDEV)) } else { std::fs::hard_link(&e.from, &e.to) };
        match made {
            Ok(()) => {}
            // Another file system, or one that has no hard links (`EPERM`, `EOPNOTSUPP`): the file is copied instead.
            Err(err) if matches!(err.raw_os_error(), Some(EXDEV | EPERM | EOPNOTSUPP)) => {
                self.set(Step::Planned, |f| f.how = How::Copy)?;
                return Ok(false);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                self.end(Step::Failed, format!("{} appeared meanwhile: nothing was replaced", e.to.display()))?;
                return Ok(true);
            }
            Err(err) => {
                self.end(Step::Failed, format!("{} could not be made ({err})", e.to.display()))?;
                return Ok(true);
            }
        }
        if !is_file_of(&e.to, (e.dev, e.ino), e.size_bytes) {
            self.end(Step::Failed, format!("{} is not the source after the link: both are kept", e.to.display()))?;
            return Ok(true);
        }
        sync(&e.to);
        self.set(Step::Placed, |_| {})?;
        Ok(true)
    }

    /// Across file systems: temp, sync, read back, compare, put in place without replacing.
    fn copy(&mut self, e: &Entry) -> Result<(), Stop> {
        let room = super::super::migrate::files::room_for(e.size_bytes);
        if let Some(free) = (self.free_mb)() {
            if free.saturating_mul(MB) < room {
                return Err(Stop::Halt(format!("not enough room for {}: {free} MB free, {} MB needed", e.from.display(), room.div_ceil(MB))));
            }
        }
        let temp = temp_of(&e.to);
        self.set(Step::Copying, |_| {})?;
        let written = write_temp(&e.from, &temp);
        let (sha, tid) = match written {
            Ok(v) => v,
            Err((err, made)) => {
                // Only the temp THIS step made is removed: a name that was there already (create_new failed) is not this step's (S9).
                if let Some(id) = made {
                    remove_if_is(&temp, id);
                }
                if err.raw_os_error() == Some(ENOSPC) {
                    self.set(Step::Planned, |f| f.why = Some("not enough room on the folder's disk".into()))?;
                    return Err(Stop::Halt(format!("the disk of the models folder is full while {} was copied: nothing of it was kept", e.from.display())));
                }
                return self.end(Step::Failed, format!("the copy could not be written ({err}): the source stays"));
            }
        };
        if !source_is_planned(e) {
            let _ = std::fs::remove_file(&temp);
            return self.end(Step::Failed, "the source changed while it was copied: it stays, nothing was kept");
        }
        self.set(Step::Copied, |f| {
            f.sha256 = Some(sha.clone());
            f.temp_dev = Some(tid.0);
            f.temp_ino = Some(tid.1);
        })?;
        let back = sha_of(&temp).ok();
        let good = back.as_deref() == Some(sha.as_str()) && is_file_of(&temp, tid, e.size_bytes) && e.record_sha256.as_ref().is_none_or(|r| *r == sha);
        if !good {
            let _ = std::fs::remove_file(&temp);
            return self.end(Step::Failed, "the copy does not read back as the source (size or SHA-256), or the source is not the file KAgent recorded: the source stays");
        }
        self.set(Step::Verified, |_| {})?;
        let placed = std::fs::hard_link(&temp, &e.to);
        let _ = std::fs::remove_file(&temp);
        if let Err(err) = placed {
            return self.end(Step::Failed, format!("{} could not be put in place ({err}): nothing was replaced, the source stays", e.to.display()));
        }
        sync(&e.to);
        if !is_file_of(&e.to, tid, e.size_bytes) {
            return self.end(Step::Failed, format!("{} is not the verified copy: both are kept", e.to.display()));
        }
        self.set(Step::Placed, |_| {})?;
        self.finish(e)
    }

    /// The destination is there: the same file (one inode), or the same content read now from both; else both stay.
    fn duplicate(&mut self, e: &Entry) -> Result<(), Stop> {
        let Ok(dm) = std::fs::symlink_metadata(&e.to) else { return self.end(Step::Failed, "the destination went away meanwhile") };
        if !dm.file_type().is_file() {
            return self.end(Step::Skipped, format!("something that is not a file is at {}: both are kept", e.to.display()));
        }
        if (dm.dev(), dm.ino()) != (e.dev, e.ino) {
            let other = || format!("another file is at {}: both are kept", e.to.display());
            if dm.len() != e.size_bytes {
                return self.end(Step::Skipped, other());
            }
            let (hs, hd) = (sha_of(&e.from), sha_of(&e.to));
            match (hs, hd) {
                (Ok(a), Ok(b)) if a == b && e.record_sha256.as_ref().is_none_or(|r| *r == a) => self.set(Step::Duplicate, |f| f.sha256 = Some(a))?,
                (Ok(_), Ok(_)) => return self.end(Step::Skipped, format!("{} (another SHA-256)", other())),
                (Err(err), _) | (_, Err(err)) => return self.end(Step::Skipped, format!("{} (it cannot be read: {err})", other())),
            }
        } else {
            self.set(Step::Duplicate, |_| {})?;
        }
        self.finish(e)
    }

    /// The source goes (only while it is still the planned file), then the records.
    fn finish(&mut self, e: &Entry) -> Result<(), Stop> {
        if self.journal.files[self.i].state.is_final() {
            return Ok(());
        }
        if !source_is_planned(e) {
            return self.end(Step::Failed, "the source changed before its removal: it stays, and so does the destination");
        }
        if let Err(err) = std::fs::remove_file(&e.from) {
            return self.end(Step::Failed, format!("the source could not be removed ({err}): it stays, and so does the destination"));
        }
        sync(&e.from);
        self.set(Step::SourceGone, |_| {})?;
        self.lm.move_records(&e.from, &e.to);
        self.set(Step::Recorded, |f| f.why = None)
    }
}

/// `fsync` of the folder of `p`.
fn sync(p: &Path) {
    if let Some(d) = p.parent() {
        if let Err(e) = sync_dir(d) {
            tracing::warn!("{} could not be synced: {e}", d.display());
        }
    }
}

/// A file's identity: its device and inode.
type FileId = (u64, u64);

/// Remove `path` when it is still the file with identity `id` (no link followed).
fn remove_if_is(path: &Path, id: FileId) {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file() && (m.dev(), m.ino()) == id) {
        let _ = std::fs::remove_file(path);
    }
}

/// The temp: made new (never an existing file, never through a link), the source copied into it while hashed, the source's time and
/// rights (no write for others) kept, synced with its folder. The source's hash and the temp's identity; an error carries the identity
/// of the temp when this call made it, so only that file is removed after a failure.
fn write_temp(from: &Path, temp: &Path) -> Result<(String, FileId), (std::io::Error, Option<FileId>)> {
    let mut src = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(from).map_err(|e| (e, None))?;
    let sm = src.metadata().map_err(|e| (e, None))?;
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(O_NOFOLLOW).open(temp).map_err(|e| (e, None))?;
    let made = out.metadata().map(|m| (m.dev(), m.ino())).map_err(|e| (e, None))?;
    write_into(&mut src, &sm, &mut out, temp).map_err(|e| (e, Some(made)))
}

fn write_into(src: &mut std::fs::File, sm: &std::fs::Metadata, out: &mut std::fs::File, temp: &Path) -> std::io::Result<(String, FileId)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    out.set_permissions(std::fs::Permissions::from_mode(sm.mode() & 0o755))?;
    out.set_modified(sm.modified()?)?;
    out.sync_all()?;
    let m = out.metadata()?;
    sync(temp);
    Ok((hex(h.finalize()), (m.dev(), m.ino())))
}

#[cfg(test)]
mod tests_temp {
    use super::*;

    #[test]
    fn only_the_temp_this_step_made_is_removed() {
        let d = tempfile::tempdir().unwrap();
        let (from, temp) = (d.path().join("a.gguf"), d.path().join("b.gguf.moving"));
        std::fs::write(&from, b"GGUF").unwrap();
        // A name that is there already: the copy refuses it and names no file of its own.
        std::fs::write(&temp, b"theirs").unwrap();
        let (_, made) = write_temp(&from, &temp).unwrap_err();
        assert!(made.is_none());
        // The identity of another file does not remove it; its own does.
        let other = std::fs::metadata(&from).unwrap();
        remove_if_is(&temp, (other.dev(), other.ino()));
        assert_eq!(std::fs::read(&temp).unwrap(), b"theirs");
        let own = std::fs::metadata(&temp).unwrap();
        remove_if_is(&temp, (own.dev(), own.ino()));
        assert!(!temp.exists());
        // A link with the identity of its target is not followed.
        std::os::unix::fs::symlink(&from, &temp).unwrap();
        remove_if_is(&temp, (other.dev(), other.ino()));
        assert!(std::fs::symlink_metadata(&temp).is_ok() && from.exists());
    }
}
