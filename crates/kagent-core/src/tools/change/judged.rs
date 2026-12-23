//! The file a write was judged on (agents.md section 2b, tools.md section 4; security work). A subagent's file call is looked at
//! right before it runs (`children/overwrite.rs`, the second probe); what that look found travels to the write in the task-local
//! `JUDGED`, which `Agent::execute_call_from` scopes around the tool's run, beside the worker's box. A task-local and not a
//! parameter: the one dispatcher sets it for every tool, so no caller can forget to pass it, and a tool that writes reads it
//! itself (`current`, on the task of the call, before any blocking thread). The write then refuses another file than the judged
//! one: another path, another file at the path, or a file where none was.

use std::fs::File;
use std::path::{Path, PathBuf};

/// A file as the file system knows it: device and inode.
pub type FileId = (u64, u64);

/// The judged target: the resolved path, and the file that was there (`None`: no file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub path: PathBuf,
    pub id: Option<FileId>,
}

tokio::task_local! {
    /// The judgment of the call that runs now (none: nothing was judged, as for the main agent's own calls).
    pub static JUDGED: Option<Judged>;
}

/// The judgment of the call that runs now.
pub fn current() -> Option<Judged> {
    JUDGED.try_with(|j| j.clone()).ok().flatten()
}

/// What the call answers when the file is not the judged one (agents.md section 2b).
pub const CHANGED: &str = "not done: the file this call writes changed while the call waited (it was created, replaced or became a link), so nothing was written. Next: call it again.";

/// Device and inode of an open file.
pub fn id_of(f: &File) -> std::io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    f.metadata().map(|m| (m.dev(), m.ino()))
}

/// Whether the write may go on: `real` is the path the write resolved, `found` the file it opened there (`None`: none there).
pub fn matches(judged: Option<&Judged>, real: &Path, found: Option<FileId>) -> bool {
    judged.is_none_or(|j| j.path == real && j.id == found)
}

/// Whether `name` in the open folder `dir` is still the open file `file` (looked at without following a link).
pub fn still_named(dir: &File, name: &std::ffi::OsStr, file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    let at = crate::sandbox::confine::fd_path(dir).join(name);
    match (std::fs::symlink_metadata(at), id_of(file)) {
        (Ok(m), Ok(id)) => (m.dev(), m.ino()) == id,
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod hook {
    //! A test-only seam between the open and the cut of a file: the race tests swap the name there, deterministically.
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    type Hook = Box<dyn FnOnce() + Send>;
    static BEFORE_CUT: Mutex<Option<HashMap<PathBuf, Hook>>> = Mutex::new(None);

    /// Run `f` once, right before the file judged at `path` is cut.
    pub(crate) fn before_cut(path: &Path, f: impl FnOnce() + Send + 'static) {
        BEFORE_CUT.lock().unwrap().get_or_insert_with(HashMap::new).insert(path.to_path_buf(), Box::new(f));
    }

    pub(crate) fn run(path: &Path) {
        let f = BEFORE_CUT.lock().unwrap().as_mut().and_then(|m| m.remove(path));
        if let Some(f) = f {
            f();
        }
    }
}
