//! A file undo at a recorded path, judged like a fresh write when it runs (tools.md section 8, `undo_change`; security work): a
//! link put at the recorded path after the change was journaled is not written through, a file KAgent created is removed only
//! as a file, and each record stays inside its own folder (`root` of the record, else the resolved `$HOME`; for a trashed folder
//! without `root` also `/var/crash`). A refusal changes nothing; the caller keeps the change `Applied`.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::change::home::{self, Refused};

const O_NOFOLLOW: i32 = 0o400000;
const O_NONBLOCK: i32 = 0o4000;

/// What an undo at a recorded path did.
#[derive(Debug, PartialEq)]
pub(crate) enum Undone {
    /// Nothing was touched: the sentence says why.
    Refused(String),
    Done(String),
    /// The write or the removal itself failed.
    Failed(String),
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// `p` with its folder resolved, when that folder resolves under `root`. `pinned`: `root` was recorded resolved and must still
/// resolve to itself (no link put on the way to it since).
fn inside_root(root: &Path, p: &Path, pinned: bool) -> Result<PathBuf, String> {
    let real_root = root.canonicalize().map_err(|_| format!("the folder {} the change was made in does not exist now, so nothing was changed", root.display()))?;
    if pinned && real_root != root {
        return Err(format!("the folder {} the change was made in now leads elsewhere (a link was put on the way), so nothing was changed", root.display()));
    }
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else {
        return Err(format!("{} names no file, so nothing was changed", p.display()));
    };
    let real_parent = parent.canonicalize().map_err(|_| format!("the folder of {} does not exist now, so nothing was changed", p.display()))?;
    if !real_parent.starts_with(&real_root) {
        return Err(format!("{} now leads outside {} (a folder on the way became a link), so nothing was changed", p.display(), root.display()));
    }
    Ok(real_parent.join(name))
}

/// The file a `restore_file` record changes now, or why it is refused. `remove`: the change created the file.
fn judge_file(home_dir: &Path, root: Option<&Path>, typed: &str, remove: bool) -> Result<PathBuf, String> {
    let p = home::expand(home_dir, typed);
    // A link as the last part is followed only for an old record of the owner's write (it may have been there then, inside $HOME).
    if is_link(&p) && (remove || root.is_some()) {
        let did = if remove { "removed" } else { "written" };
        return Err(format!("{typed} is a link now; the change was made to a file, not a link, so nothing was {did} through it"));
    }
    match root {
        Some(r) => inside_root(r, &p, true),
        None => home::target(home_dir, typed).map_err(|e| match e {
            Refused::Link(why) => why,
            Refused::Outside => format!("{typed} is no longer inside your home directory (a folder on the way became a link, or it is gone), so nothing was changed"),
        }),
    }
}

/// The bytes of a backup, opened without following a link.
fn read_backup(b: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(b)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::Error::other(format!("{} is not a regular file", b.display())));
    }
    let mut out = Vec::new();
    f.read_to_end(&mut out)?;
    Ok(out)
}

/// `restore_file`: the backup written back to the recorded file, or the created file removed.
pub(crate) fn restore_file(home_dir: &Path, undo: &Value) -> Undone {
    let Some(typed) = undo.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Undone::Failed("the undo names no file".into());
    };
    let root = undo.get("root").and_then(Value::as_str).map(Path::new);
    let backup = undo.get("backup").and_then(Value::as_str);
    let real = match judge_file(home_dir, root, typed, backup.is_none()) {
        Ok(p) => p,
        Err(why) => return Undone::Refused(why),
    };
    match backup {
        Some(b) => {
            let bytes = match read_backup(Path::new(b)) {
                Ok(b) => b,
                Err(e) => return Undone::Failed(format!("restore failed: {e}")),
            };
            match home::write_bytes(&real, &bytes, false) {
                Ok(()) => Undone::Done(format!("restored {}", real.display())),
                Err(e) => Undone::Failed(format!("restore failed: {e}")),
            }
        }
        None => {
            let (_dir, at) = match home::in_folder(&real) {
                Ok(x) => x,
                Err(why) => return Undone::Refused(why),
            };
            match std::fs::remove_file(&at) {
                Ok(()) => Undone::Done(format!("removed {} (it did not exist before)", real.display())),
                Err(e) => Undone::Failed(format!("remove failed: {e}")),
            }
        }
    }
}

/// `restore_moved`: a trashed folder back to where it was, when nothing is there and the place stays in the record's folder.
pub(crate) fn restore_moved(home_dir: &Path, crash_dir: &Path, undo: &Value) -> Undone {
    let (from, to) = (PathBuf::from(undo["from"].as_str().unwrap_or_default()), PathBuf::from(undo["to"].as_str().unwrap_or_default()));
    if std::fs::symlink_metadata(&to).is_ok() {
        return Undone::Refused(format!("{} exists now (a file, a folder or a link): not overwritten", to.display()));
    }
    let to_real = match undo.get("root").and_then(Value::as_str) {
        Some(r) => inside_root(Path::new(r), &to, true),
        None => inside_root(home_dir, &to, false).or_else(|e| inside_root(crash_dir, &to, false).map_err(|_| e)),
    };
    let to_real = match to_real {
        Ok(p) => p,
        Err(why) => return Undone::Refused(why),
    };
    if is_link(&from) {
        return Undone::Refused(format!("{} in the trash is a link now, so nothing was moved", from.display()));
    }
    let from_real = match inside_root(home_dir, &from, false) {
        Ok(p) => p,
        Err(_) => return Undone::Refused(format!("{} is not in a trash folder under your home directory now, so nothing was moved", from.display())),
    };
    match crate::health::trash::restore_moved(&from_real, &to_real) {
        Ok(()) => Undone::Done(format!("moved back to {}", to_real.display())),
        Err(e) => Undone::Failed(e),
    }
}

#[cfg(test)]
#[path = "undo_path_tests.rs"]
mod tests;
