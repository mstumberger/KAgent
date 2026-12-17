//! The owner's approvals of check commands, once per project (workflows.md section 16.3): `<config>/check-approvals.json`, keyed by
//! the canonical project folder and the hash of the exact command. Never read from a project. A file that cannot be read is no approval.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{file_hash, CheckCommand};

/// A file the command names, as it was when the owner approved it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedFile {
    pub path: String,
    /// SHA-256; empty when the file was too large to hash.
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub project: String,
    pub hash: String,
    /// Shown, not part of the key.
    pub name: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    pub timeout: u32,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub files: Vec<NamedFile>,
    pub approved_at: DateTime<Utc>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    approvals: Vec<Approval>,
}

pub struct ApprovalStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl ApprovalStore {
    /// The store of `<config>/check-approvals.json`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), lock: Mutex::new(()) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every approval. A missing file is none; a file that cannot be read or parsed is none too, and says so in the log.
    pub fn list(&self) -> Vec<Approval> {
        let _guard = self.lock.lock().unwrap();
        self.read()
    }

    fn read(&self) -> Vec<Approval> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(f) => f.approvals,
                Err(e) => {
                    tracing::warn!("{} cannot be read ({e}): no check command counts as approved", self.path.display());
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        }
    }

    fn write(&self, approvals: &[Approval]) -> Result<(), String> {
        let dir = self.path.parent().ok_or("the approvals file has no folder")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&File { approvals: approvals.to_vec() }).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!(".check-approvals.{}.tmp", uuid::Uuid::new_v4().simple()));
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
            f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
    }

    /// The approval of `check` for `project` (canonical), when there is one with the same hash.
    pub fn find(&self, project: &str, check: &CheckCommand) -> Option<Approval> {
        let hash = check.hash();
        self.list().into_iter().find(|a| a.project == project && a.hash == hash)
    }

    /// The checks of `checks` that have no approval for `project`.
    pub fn pending<'a>(&self, project: &str, checks: &'a [CheckCommand]) -> Vec<&'a CheckCommand> {
        let all = self.list();
        checks.iter().filter(|c| {
            let hash = c.hash();
            !all.iter().any(|a| a.project == project && a.hash == hash)
        }).collect()
    }

    /// The owner approves `checks` for `project`: the files they name are hashed now. An approval that exists is kept as it is.
    pub fn approve(&self, project: &str, checks: &[CheckCommand], now: DateTime<Utc>) -> Result<Vec<Approval>, String> {
        let _guard = self.lock.lock().unwrap();
        let mut all = self.read();
        let mut made = Vec::new();
        for c in checks {
            let hash = c.hash();
            if all.iter().any(|a| a.project == project && a.hash == hash) {
                continue;
            }
            let files = c.named_files(Path::new(project)).into_iter().map(|rel| NamedFile { sha256: file_hash(&Path::new(project).join(&rel)).unwrap_or_default(), path: rel }).collect();
            let id = format!("ca_{}", &super::hex(&<sha2::Sha256 as sha2::Digest>::digest(format!("{project}\n{hash}").as_bytes()))[..12]);
            let a = Approval { id, project: project.to_string(), hash, name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), timeout: c.timeout, env: c.env.clone(), files, approved_at: now };
            all.push(a.clone());
            made.push(a);
        }
        self.write(&all)?;
        Ok(made)
    }

    /// Revoke one approval; false when there is none with this id.
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let _guard = self.lock.lock().unwrap();
        let mut all = self.read();
        let before = all.len();
        all.retain(|a| a.id != id);
        if all.len() == before {
            return Ok(false);
        }
        self.write(&all)?;
        Ok(true)
    }
}
