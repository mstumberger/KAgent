//! The file a write was judged on (agents.md section 2b, tools.md section 4; security work). A subagent's file call is looked at
//! right before it runs (`children/overwrite.rs`, the second probe); what that look found travels to the write in the task-local
//! `JUDGED`, which `Agent::execute_call_from` scopes around the tool's run, beside the worker's box. A task-local and not a
//! parameter: the one dispatcher sets it for every tool, so no caller can forget to pass it, and a tool that writes reads it
//! itself (`current`, on the task of the call, before any blocking thread). The write then refuses another file than the judged
//! one: another path, another file at the path, or a file where none was.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::tool::ToolOutput;

/// A file as the file system knows it: device, inode, and its birth time where the file system gives one (`statx`, through
/// `Metadata::created`), so a freed inode number reused by a new file is another file. Where the file system gives no birth
/// time, device and inode alone (both sides `None`).
pub type FileId = (u64, u64, Option<std::time::SystemTime>);

/// The identity of the file `m` describes.
pub fn id_of_meta(m: &std::fs::Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino(), m.created().ok())
}

/// The judged target: the resolved path, the file that was there (`None`: no file), and what was decided about its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub path: PathBuf,
    pub id: Option<FileId>,
    /// What the rule decided about the old content when the call replaces a file: `Some(true)` it is UTF-8 text, so a copy is kept
    /// and no card was asked; `Some(false)` it is not (the call was asked as destructive); `None` nothing was decided. The write
    /// refuses as changed a file judged text that is not text when it reads it (rewritten in place meanwhile).
    pub text: Option<bool>,
}

/// What travels with one call: its judgment (none: nothing was judged, as for the main agent's own calls), and the slot the write
/// fills with the file it wrote, taken from the descriptor it wrote through. The record of the overwrite rule takes that file, never
/// a new look by path (agents.md section 2b).
#[derive(Debug, Clone, Default)]
pub struct Scope {
    judged: Option<Judged>,
    written: Arc<Mutex<Option<FileId>>>,
}

impl Scope {
    pub fn new(judged: Option<Judged>) -> Self {
        Self { judged, written: Arc::default() }
    }

    /// The file the call wrote, when its name still held it right after the write.
    pub fn written(&self) -> Option<FileId> {
        *self.written.lock().unwrap()
    }
}

tokio::task_local! {
    /// The scope of the call that runs now.
    pub static JUDGED: Scope;
}

/// The judgment of the call that runs now.
pub fn current() -> Option<Judged> {
    JUDGED.try_with(|s| s.judged.clone()).ok().flatten()
}

/// The write of the call that runs now wrote `id` (read from its descriptor); on the call's own task, after the blocking write.
pub fn wrote(id: FileId) {
    let _ = JUDGED.try_with(|s| *s.written.lock().unwrap() = Some(id));
}

/// The refusal of a write whose name stopped holding the written file during the write (`confine` returns it as its error).
pub const MOVED: &str = "the name moved during the write";

/// What the call answers then: the outcome for the name is unknown, never plain success (tools.md section 4).
pub fn moved(path: &Path) -> ToolOutput {
    ToolOutput::unknown(&format!(
        "the new content was written to the file that was judged, but another file was put at {} during the write, so that name may not hold it; nothing else was changed and this change is not in the change journal. Read {} before you write it again",
        path.display(),
        path.display()
    ))
}

/// What the call answers when the file is not the judged one (agents.md section 2b).
pub const CHANGED: &str = "not done: the file this call writes changed while the call waited (it was created, replaced or became a link), so nothing was written. Next: call it again.";

/// Device and inode of an open file.
pub fn id_of(f: &File) -> std::io::Result<FileId> {
    f.metadata().map(|m| id_of_meta(&m))
}

/// Whether the write may go on: `real` is the path the write resolved, `found` the file it opened there (`None`: none there).
pub fn matches(judged: Option<&Judged>, real: &Path, found: Option<FileId>) -> bool {
    judged.is_none_or(|j| j.path == real && j.id == found)
}

/// Whether `name` in the open folder `dir` is still the open file `file` (looked at without following a link).
pub fn still_named(dir: &File, name: &std::ffi::OsStr, file: &File) -> bool {
    let at = crate::sandbox::confine::fd_path(dir).join(name);
    match (std::fs::symlink_metadata(at), id_of(file)) {
        (Ok(m), Ok(id)) => id_of_meta(&m) == id,
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod hook {
    //! Test-only seams between the open and the cut of a file and right after the write: the race tests swap the name there,
    //! deterministically.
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

    static AFTER_WRITE: Mutex<Option<HashMap<PathBuf, Hook>>> = Mutex::new(None);

    /// Run `f` once, right after the content is written to the file at `path`, before the name is looked at again.
    pub(crate) fn after_write(path: &Path, f: impl FnOnce() + Send + 'static) {
        AFTER_WRITE.lock().unwrap().get_or_insert_with(HashMap::new).insert(path.to_path_buf(), Box::new(f));
    }

    pub(crate) fn run_after(path: &Path) {
        let f = AFTER_WRITE.lock().unwrap().as_mut().and_then(|m| m.remove(path));
        if let Some(f) = f {
            f();
        }
    }
}
