//! Evaluation sets (workflows.md section 32.1): a named list of past runs, in revisions. `<data>/evalsets/<name>/rev-<n>.json` is made once,
//! 0600, and never rewritten; only the owner removes a set, with all its revisions. Who may join is `join.rs`.

pub mod facts;
mod join;

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::definition::valid_name;

/// The most runs of a revision.
pub const MAX_RUNS: usize = 50;
/// The most characters of a revision's note.
pub const MAX_NOTE: usize = 500;

/// One run of a set, with what a replay needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetRun {
    pub run: String,
    pub workflow: String,
    /// The commit the run's first worktree was made from.
    pub base: String,
    pub definition_hash: String,
    pub goal_hash: String,
    /// Over the plan as a replay reads it. Empty in a row written before rows held it: such a row is not replayed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan_hash: String,
    /// Over the run's protected paths; empty as for `plan_hash`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub protected_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Revision {
    pub name: String,
    pub revision: u32,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub note: String,
    pub runs: Vec<SetRun>,
}

pub struct EvalSets {
    dir: PathBuf,
}

impl EvalSets {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The names of the sets, sorted. A folder that cannot be listed is an error: "no sets" is never guessed.
    pub fn names(&self) -> Result<Vec<String>, String> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("the evaluation sets cannot be read: {e}")),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("the evaluation sets cannot be read: {e}"))?;
            if let Some(name) = entry.file_name().to_str().filter(|n| valid_name(n)) {
                names.push(name.to_string());
            }
        }
        names.sort();
        Ok(names)
    }

    /// Every revision of `name`, oldest first; empty for a set that does not exist.
    pub fn revisions(&self, name: &str) -> Result<Vec<Revision>, String> {
        if !valid_name(name) {
            return Ok(Vec::new());
        }
        let bad = |e: String| format!("the evaluation set {name} cannot be read: {e}");
        let entries = match std::fs::read_dir(self.dir.join(name)) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(bad(e.to_string())),
        };
        let mut out = Vec::new();
        for entry in entries {
            let file = entry.map_err(|e| bad(e.to_string()))?.file_name().to_string_lossy().to_string();
            // A temporary file of a write that was cut short is not a revision.
            let Some(n) = file.strip_prefix("rev-").and_then(|f| f.strip_suffix(".json")).and_then(|n| n.parse::<u32>().ok()) else { continue };
            let raw = std::fs::read(self.dir.join(name).join(&file)).map_err(|e| bad(e.to_string()))?;
            let rev: Revision = serde_json::from_slice(&raw).map_err(|e| bad(format!("{file}: {e}")))?;
            if rev.revision != n || rev.name != name {
                return Err(bad(format!("{file} holds revision {} of {}", rev.revision, rev.name)));
            }
            out.push(rev);
        }
        out.sort_by_key(|r| r.revision);
        Ok(out)
    }

    pub fn latest(&self, name: &str) -> Result<Option<Revision>, String> {
        Ok(self.revisions(name)?.pop())
    }

    pub fn get(&self, name: &str, revision: u32) -> Result<Option<Revision>, String> {
        Ok(self.revisions(name)?.into_iter().find(|r| r.revision == revision))
    }

    /// Is the run in any revision of any set?
    pub fn holds(&self, run: &str) -> Result<Option<String>, String> {
        for name in self.names()? {
            if self.revisions(&name)?.iter().any(|r| r.runs.iter().any(|k| k.run == run)) {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }

    /// Is there a folder for the set, readable or not?
    pub fn exists(&self, name: &str) -> bool {
        valid_name(name) && self.dir.join(name).is_dir()
    }

    /// Remove a set with all its revisions. The folder is first renamed to a name no set can have, so no reader sees half a set.
    pub fn delete(&self, name: &str) -> std::io::Result<()> {
        if !valid_name(name) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a set name"));
        }
        let gone = self.dir.join(format!(".gone-{}", uuid::Uuid::new_v4().simple()));
        std::fs::rename(self.dir.join(name), &gone)?;
        // The set is gone from here on; what cannot be removed now is a folder nothing reads.
        if let Err(e) = std::fs::remove_dir_all(&gone) {
            tracing::warn!("the folder of a deleted evaluation set could not be removed: {e}");
        }
        Ok(())
    }

    /// Make the file of a revision. It is never rewritten: a revision that exists is `AlreadyExists`.
    pub fn write(&self, rev: &Revision) -> std::io::Result<()> {
        if !valid_name(&rev.name) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a set name"));
        }
        let dir = self.dir.join(&rev.name);
        std::fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec_pretty(rev).map_err(std::io::Error::other)?;
        // Written beside it and then linked: the link fails when the revision exists, and no half file ever has its name.
        let tmp = dir.join(format!(".new-{}", uuid::Uuid::new_v4().simple()));
        let made = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
            .and_then(|()| std::fs::hard_link(&tmp, dir.join(format!("rev-{}.json", rev.revision))));
        let _ = std::fs::remove_file(&tmp);
        made
    }
}
