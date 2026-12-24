//! A workflow worker's file tools (workflows.md section 29.6, security work). Writes stay inside the task's folder: the path is taken
//! apart lexically (no `..`, not `.git` or `.kagent`), then every folder is opened from the task's folder one name at a time with
//! `O_NOFOLLOW` through `/proc/self/fd/<folder>/<name>`, and the file the same way, so a symlink anywhere is refused and a folder
//! swapped between the check and the write leads nowhere: each name is looked up inside a folder that is already open. A file with
//! more than one hard link is refused. Reads are opened first and the path of what was opened (`/proc/self/fd/N`) is checked against
//! the deny list. Everything is opened with `O_NONBLOCK` and must be a regular file (or a folder, to list): a FIFO or a device made in
//! the box never blocks a thread of the daemon. The callers do the I/O on a blocking thread. The flags come from `platform::open_flags` (one definition, right on every architecture).

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Component, Path, PathBuf};

use super::grants::{Forbidden, MASKED_IN_HOME};
use crate::tools::change::judged::{id_of, FileId, Judged, CHANGED, MOVED};

use crate::platform::open_flags::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
/// The largest file a worker's file tool reads whole; a larger one is refused, never cut.
pub const MAX_READ: u64 = 16 * 1024 * 1024;
/// Where a worker's read never goes: the kernel's own files and the devices.
const SPECIAL: [&str; 3] = ["/proc", "/sys", "/dev"];

/// Where an open file or folder is reached without its name: the magic link of this process.
pub fn fd_path(f: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd()))
}

/// The real path of what `f` is (the target of its magic link).
pub fn real_of(f: &File) -> Result<PathBuf, String> {
    std::fs::read_link(fd_path(f)).map_err(|e| format!("the open file has no path: {e}"))
}

/// `~/x` is the home folder's, a relative path is the task folder's, an absolute one as typed.
pub fn resolve(root: &Path, typed: &str, home: &Path) -> PathBuf {
    match typed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if typed == "~" => home.to_path_buf(),
        None if Path::new(typed).is_absolute() => PathBuf::from(typed),
        None => root.join(typed),
    }
}

/// The path of a worker's write inside `root`, relative to it, or the sentence that refuses it (nothing is touched yet).
pub fn relative(root: &Path, typed: &str, home: &Path) -> Result<PathBuf, String> {
    if typed.trim().is_empty() || typed.chars().any(char::is_control) {
        return Err("a file path is needed (no control characters)".into());
    }
    let path = resolve(root, typed, home);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("{typed}: a path with `..` is refused for a worker: name the file inside the task's folder"));
    }
    let rel = path.strip_prefix(root).map_err(|_| format!("{typed} is outside the task's folder {}: a worker writes only there", root.display()))?.to_path_buf();
    let mut parts = rel.components().filter(|c| !matches!(c, Component::CurDir));
    match parts.next() {
        None => return Err(format!("{typed} is the task's folder itself, not a file")),
        Some(Component::Normal(first)) if first == ".git" || first == ".kagent" => return Err(format!("{typed} is under {}, which a worker never changes", first.to_string_lossy())),
        _ => {}
    }
    Ok(rel.components().filter(|c| !matches!(c, Component::CurDir)).collect())
}

fn open_dir_in(dir: &File, name: &OsString) -> Result<File, String> {
    OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(fd_path(dir).join(name)).map_err(|e| match e.raw_os_error() {
        Some(40) | Some(20) => format!("{} is a symlink or not a folder: a worker's path never goes through a symlink", name.to_string_lossy()),
        Some(2) => format!("the folder {} does not exist", name.to_string_lossy()),
        _ => format!("{}: {e}", name.to_string_lossy()),
    })
}

/// The open folder that holds `rel` inside `root` and the file's name, walked without following any symlink.
fn parent_of(root: &Path, rel: &Path) -> Result<(File, OsString), String> {
    let names: Vec<OsString> = rel.components().map(|c| c.as_os_str().to_os_string()).collect();
    let (last, folders) = names.split_last().ok_or("no file name")?;
    let mut dir = OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(root).map_err(|e| format!("the task's folder cannot be opened: {e}"))?;
    for name in folders {
        dir = open_dir_in(&dir, name)?;
    }
    Ok((dir, last.clone()))
}

fn check_file(f: &File, shown: &Path) -> Result<(), String> {
    let meta = f.metadata().map_err(|e| format!("{}: {e}", shown.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", shown.display()));
    }
    if meta.nlink() > 1 {
        return Err(format!("{} has {} hard links: writing it would change another name, perhaps outside the task's folder", shown.display(), meta.nlink()));
    }
    Ok(())
}

/// The text of the file `rel` inside `root` (`None`: there is none), read without following a symlink.
pub fn read_in(root: &Path, rel: &Path) -> Result<Option<String>, String> {
    read_in_judged(root, rel, None)
}

/// Whether the folder `dir` and the name in it are the judged path (agents.md section 2b). No judgment: yes.
fn judged_path(dir: &File, name: &OsString, judged: Option<&Judged>) -> Result<(), String> {
    match judged {
        Some(j) if real_of(dir)?.join(name) != j.path => Err(CHANGED.into()),
        _ => Ok(()),
    }
}

/// `read_in` of a judged call: the folder and the file opened must be the judged ones, else the error is `judged::CHANGED`.
pub fn read_in_judged(root: &Path, rel: &Path, judged: Option<&Judged>) -> Result<Option<String>, String> {
    let (dir, name) = parent_of(root, rel)?;
    judged_path(&dir, &name, judged)?;
    let shown = root.join(rel);
    let mut f = match OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(fd_path(&dir).join(&name)) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(2) && judged.is_some_and(|j| j.id.is_some()) => return Err(CHANGED.into()),
        Err(e) if e.raw_os_error() == Some(2) => return Ok(None),
        Err(e) if e.raw_os_error() == Some(6) => return Err(format!("{} is not a regular file", shown.display())),
        Err(e) if e.raw_os_error() == Some(40) => return Err(format!("{} is a symlink: a worker never writes through one", shown.display())),
        Err(e) => return Err(format!("{}: {e}", shown.display())),
    };
    check_file(&f, &shown)?;
    if judged.is_some_and(|j| j.id != id_of(&f).ok()) {
        return Err(CHANGED.into());
    }
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if size > MAX_READ {
        return Err(format!("{} is larger than {} MiB ({size} bytes): a worker's file tools do not cut it, so it is not changed", shown.display(), MAX_READ / 1024 / 1024));
    }
    let mut text = String::new();
    Read::by_ref(&mut f).take(MAX_READ).read_to_string(&mut text).map_err(|e| format!("{}: {e}", shown.display()))?;
    Ok(Some(text))
}

/// Write `content` to `rel` inside `root`: created when absent (`create_new`: it must be absent), never through a symlink, never a
/// file with another hard link. Opened without truncating, checked, then cut and written.
pub fn write_in(root: &Path, rel: &Path, content: &str, create_new: bool) -> Result<(), String> {
    write_in_judged(root, rel, content, create_new, None).map(|_| ())
}

/// `write_in` of a judged call (agents.md section 2b): the folder and the file opened must be the judged ones, and a file judged
/// absent is created new; else nothing is written and the error is `judged::CHANGED`.
/// The file written (device and inode of the descriptor) comes back only when its name still holds it after the write; else the
/// error is `judged::MOVED`.
pub fn write_in_judged(root: &Path, rel: &Path, content: &str, create_new: bool, judged: Option<&Judged>) -> Result<FileId, String> {
    let (dir, name) = parent_of(root, rel)?;
    write_at(&dir, &name, &root.join(rel), content, create_new, judged)
}

/// The write of `write_in` into the folder `dir` that is open already (`shown` names the file in a refusal).
fn write_at(dir: &File, name: &OsString, shown: &Path, content: &str, create_new: bool, judged: Option<&Judged>) -> Result<FileId, String> {
    judged_path(dir, name, judged)?;
    // Judged absent: a file put at the name meanwhile (a regular file moved there too) is `EEXIST`.
    let absent = judged.is_some_and(|j| j.id.is_none());
    // Judged present: the file is opened, never created, so a judged file removed meanwhile leaves no empty file behind.
    let present = judged.is_some_and(|j| j.id.is_some());
    let create_new = create_new || absent;
    let mut opts = OpenOptions::new();
    opts.write(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).mode(0o644);
    if create_new {
        opts.create_new(true);
    } else if !present {
        opts.create(true);
    }
    let mut f = opts.open(fd_path(dir).join(name)).map_err(|e| match e.raw_os_error() {
        Some(2) if present => CHANGED.into(),
        Some(40) => format!("{} is a symlink: a worker never writes through one", shown.display()),
        Some(17) if absent => CHANGED.into(),
        Some(17) => format!("{} already exists (mode create)", shown.display()),
        Some(6) => format!("{} is not a regular file", shown.display()),
        _ => format!("{}: {e}", shown.display()),
    })?;
    check_file(&f, shown)?;
    if judged.is_some_and(|j| !absent && j.id != id_of(&f).ok()) {
        return Err(CHANGED.into());
    }
    #[cfg(test)]
    crate::tools::change::judged::hook::run(shown);
    if judged.is_some() && !absent && !crate::tools::change::judged::still_named(dir, name, &f) {
        return Err(CHANGED.into());
    }
    f.set_len(0).and_then(|_| f.write_all(content.as_bytes())).map_err(|e| format!("{}: {e}", shown.display()))?;
    #[cfg(test)]
    crate::tools::change::judged::hook::run_after(shown);
    if !crate::tools::change::judged::still_named(dir, name, &f) {
        return Err(MOVED.into());
    }
    id_of(&f).map_err(|e| format!("{}: {e}", shown.display()))
}

/// Why a worker never reads `real` (a canonical path): it is, or lies in, a path of the deny list or a credential file of the home
/// folder. With `holding`, also a folder that holds one (a search would read inside it).
pub fn denied(real: &Path, f: &Forbidden, holding: bool) -> Option<String> {
    let creds = MASKED_IN_HOME.iter().map(|m| f.home().join(m));
    for d in f.deny().iter().cloned().chain(creds) {
        if real.starts_with(&d) || (holding && d.starts_with(real)) {
            return Some(format!("{}: refused, a worker never reads {} (the deny list of workflows.md section 23.4)", real.display(), d.display()));
        }
    }
    None
}

/// Open `path` for reading as a worker: what was opened is checked by its real path, so a symlink or a swap cannot lead it to a
/// denied file unseen. A folder is opened as a folder.
pub fn open_read(path: &Path, f: &Forbidden, holding: bool) -> Result<(File, PathBuf), String> {
    let special = |p: &Path| SPECIAL.iter().any(|s| p.starts_with(s));
    if special(path) {
        return Err(format!("{}: refused, a worker never reads the kernel's files or the devices (/proc, /sys, /dev)", path.display()));
    }
    let file = OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{}: not found", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;
    let real = real_of(&file)?;
    if special(&real) {
        return Err(format!("{}: refused, a worker never reads the kernel's files or the devices (/proc, /sys, /dev)", real.display()));
    }
    if let Some(why) = denied(&real, f, holding) {
        return Err(why);
    }
    let meta = file.metadata().map_err(|e| format!("{}: {e}", real.display()))?;
    if !meta.is_file() && !meta.is_dir() {
        return Err(format!("{} is not a regular file", real.display()));
    }
    Ok((file, real))
}

#[cfg(test)]
mod tests;
