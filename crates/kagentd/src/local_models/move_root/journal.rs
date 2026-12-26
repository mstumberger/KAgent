//! The Move's journal (models-folder.md section 8.1): `<data>/models/move/journal.json`, the folder 0700, the file 0600, written WHOLE to a
//! temporary name, synced and renamed (and the folder synced) at every step, so a stop at any moment leaves either the state before or the
//! state after. It holds paths, sizes, identities and hashes, never a key. Read back it is data: every path in it is checked again before
//! anything is done with it (`recover`).

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where a file is in its move. Each is written (and synced) before the action that follows it, except the end states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Planned,
    /// Before `link(src, dst)` on one file system.
    Linking,
    /// Before the temp `<dst>.moving` is made.
    Copying,
    /// The temp is whole and synced; its identity and the source's hash are recorded.
    Copied,
    /// The temp was read back: its size and hash are the source's.
    Verified,
    /// `dst` is the file (linked from the source or from the verified temp); the source is still there.
    Placed,
    /// `dst` was already there with the source's content (read now, both): the source is the second copy.
    Duplicate,
    /// The source is gone; the records still name it.
    SourceGone,
    /// Moved: the records name `dst`.
    Recorded,
    Skipped,
    Failed,
}

impl Step {
    /// Nothing more happens to the file.
    pub fn is_final(self) -> bool {
        matches!(self, Step::Recorded | Step::Skipped | Step::Failed)
    }
}

/// A rename on one file system (no byte copied), or a copy to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    Rename,
    Copy,
}

/// What the file is, for the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Hf,
    FromOllama,
    Trained,
    Kagent,
    Speech,
    Ocr,
}

/// Where the file comes from: the folder in use (its old layout), the previous folder, or KAgent's data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Base {
    Folder,
    Previous,
    Data,
}

/// One file of the Move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub from: PathBuf,
    pub to: PathBuf,
    pub size_bytes: u64,
    /// The source's modification time and identity when the plan was made: a source that is not this file any more is not moved.
    pub modified_ns: u64,
    pub dev: u64,
    pub ino: u64,
    pub how: How,
    pub kind: Kind,
    pub base: Base,
    /// The SHA-256 a record of KAgent's holds for the file (`shards.json`, speech `installed.json`, the OCR pins), when one does.
    pub record_sha256: Option<String>,
    /// The record holds the size and modification time (`shards.json`): a rename trusts them; else a rename reads the hash first.
    pub record_time: bool,
    pub state: Step,
    /// The source's SHA-256 as read during this Move.
    #[serde(default)]
    pub sha256: Option<String>,
    /// The identity of the temp (a copy) once it is whole.
    #[serde(default)]
    pub temp_dev: Option<u64>,
    #[serde(default)]
    pub temp_ino: Option<u64>,
    #[serde(default)]
    pub why: Option<String>,
}

/// The temp of a copy: `<dst>.moving` (not `.gguf`, so no scan sees it).
pub fn temp_of(to: &Path) -> PathBuf {
    let mut name = to.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".moving");
    to.with_file_name(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Running,
    Done,
    Cancelled,
    /// Stopped by itself before the end (no room, a journal that could not be written): what was done is consistent.
    Stopped,
    Failed,
    /// The daemon stopped during the run; the next start recovered every file.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Journal {
    pub schema_version: u32,
    pub id: String,
    pub plan_id: String,
    /// The folder in use when it started, as configured.
    pub root: PathBuf,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub state: RunState,
    pub error: Option<String>,
    pub files: Vec<Entry>,
}

/// `<data>/models/move`.
pub fn dir(data: &Path) -> PathBuf {
    data.join("models").join("move")
}

fn file(data: &Path) -> PathBuf {
    dir(data).join("journal.json")
}

/// The journal, when there is one that reads. One that is there and does not read is an error (never taken as "none" and written over).
pub fn load(data: &Path) -> Result<Option<Journal>, String> {
    let f = file(data);
    match std::fs::read(&f) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} cannot be read ({e})", f.display())),
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("{} is not valid ({e}): move it away to start a new Move", f.display())),
    }
}

impl Journal {
    /// Written whole and synced, then its folder synced: after this returns, the state survives a power cut.
    pub fn save(&self, data: &Path) -> Result<(), String> {
        let d = dir(data);
        let fail = |e: std::io::Error| format!("the Move's journal could not be written ({e}): the Move stops before the next step");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).map_err(fail)?; // not a program
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| fail(std::io::Error::other(e)))?;
        kagent_core::atomic::write_with(&file(data), &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(fail)?;
        sync_dir(&d).map_err(fail)
    }

    /// The bytes still to move or moved, for the page.
    pub fn moved_bytes(&self) -> u64 {
        self.files.iter().filter(|f| f.state == Step::Recorded).map(|f| f.size_bytes).sum()
    }
}

/// `fsync` of a folder: what was renamed or removed in it is on the disk.
pub fn sync_dir(d: &Path) -> std::io::Result<()> {
    std::fs::File::open(d)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_is_private_whole_and_a_damaged_one_is_an_error_not_none() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(d.path()).unwrap(), None);
        let j = Journal { schema_version: 1, id: "m".into(), plan_id: "p".into(), root: "/r".into(), started_at: "t".into(), ended_at: None, state: RunState::Running, error: None, files: vec![] };
        j.save(d.path()).unwrap();
        assert_eq!(load(d.path()).unwrap(), Some(j));
        assert_eq!(std::fs::metadata(dir(d.path())).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(file(d.path())).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(file(d.path()), b"{\"schemaVersion\": 1, \"id\"").unwrap();
        assert!(load(d.path()).unwrap_err().contains("is not valid"));
        assert_eq!(temp_of(Path::new("/m/kagent/hf/a/b/x.gguf")), Path::new("/m/kagent/hf/a/b/x.gguf.moving"));
    }
}
