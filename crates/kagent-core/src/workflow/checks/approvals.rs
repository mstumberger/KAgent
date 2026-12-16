//! The owner's approvals of check commands, once per project (workflows.md section 16.3): `<config>/check-approvals.json`, keyed by
//! the canonical project folder and the hash of the exact command. Never read from a project. A file that cannot be read is no approval.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::policy::{approved_terms, effective_of, terms_of, ProjectPolicy, Terms};
use super::CheckCommand;
use crate::sandbox::grants::Forbidden;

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
    /// The sandbox terms it was given under (workflows.md section 23.5); none: from before the sandbox, valid as unsandboxed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Terms>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct File {
    #[serde(default)]
    pub(super) approvals: Vec<Approval>,
    /// The owner's sandbox policy per project (section 23.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) sandbox: Vec<ProjectPolicy>,
}

pub struct ApprovalStore {
    path: PathBuf,
    pub(super) lock: Mutex<()>,
    pub(super) forbidden: Forbidden,
}

impl ApprovalStore {
    /// The store of `<config>/check-approvals.json`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), lock: Mutex::new(()), forbidden: Forbidden::of_this_user(&[]) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every approval. A missing file is none; a file that cannot be read or parsed is none too, and says so in the log.
    pub fn list(&self) -> Vec<Approval> {
        self.load().approvals
    }

    /// The whole file, under the lock.
    pub(super) fn load(&self) -> File {
        let _guard = self.lock.lock().unwrap();
        self.load_unlocked()
    }

    /// The whole file; the caller holds the lock. Unreadable: nothing approved, no policy (every project then counts as sandboxed).
    pub(super) fn load_unlocked(&self) -> File {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(f) => f,
                Err(e) => {
                    tracing::warn!("{} cannot be read ({e}): no check command counts as approved", self.path.display());
                    File::default()
                }
            },
            Err(_) => File::default(),
        }
    }

    pub(super) fn save(&self, file: &File) -> Result<(), String> {
        let dir = self.path.parent().ok_or("the approvals file has no folder")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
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

    /// The approval of `check` for `project` (canonical) that holds now: the same hash, given under the terms that apply now, and the
    /// files it covers as they were in the project (workflows.md section 29.10).
    pub fn find(&self, project: &str, check: &CheckCommand) -> Option<Approval> {
        let f = self.load();
        let terms = terms_of(&effective_of(project, &f.approvals, &f.sandbox).policy, check);
        let hash = check.hash();
        f.approvals.into_iter().find(|a| a.project == project && a.hash == hash && approved_terms(a) == terms && files_hold(a, project))
    }

    /// Why `check` has no approval that holds for `project`: its files changed, its terms changed, or it was never approved or revoked.
    pub fn why_not(&self, project: &str, check: &CheckCommand) -> String {
        let f = self.load();
        let terms = terms_of(&effective_of(project, &f.approvals, &f.sandbox).policy, check);
        let hash = check.hash();
        let same: Vec<&Approval> = f.approvals.iter().filter(|a| a.project == project && a.hash == hash).collect();
        if let Some(a) = same.iter().find(|a| approved_terms(a) == terms) {
            return super::files::reason(&super::files::changed(&a.files, Path::new(project))).replace("in this task", "in the project");
        }
        if same.is_empty() { "not approved for this project (revoked or changed)".into() } else { "the sandbox terms changed since the approval".into() }
    }

    /// An approval of the same command under any terms (to say "the terms changed" rather than "revoked").
    pub fn find_command(&self, project: &str, check: &CheckCommand) -> Option<Approval> {
        let hash = check.hash();
        self.list().into_iter().find(|a| a.project == project && a.hash == hash)
    }

    /// The checks of `checks` that have no approval for `project` under the terms that apply now.
    pub fn pending<'a>(&self, project: &str, checks: &'a [CheckCommand]) -> Vec<&'a CheckCommand> {
        let f = self.load();
        let policy = effective_of(project, &f.approvals, &f.sandbox).policy;
        checks.iter().filter(|c| {
            let (hash, terms) = (c.hash(), terms_of(&policy, c));
            !f.approvals.iter().any(|a| a.project == project && a.hash == hash && approved_terms(a) == terms && files_hold(a, project))
        }).collect()
    }

    /// The owner approves `checks` for `project` under the terms that apply now: the files they name are hashed now. An approval
    /// that exists under the same terms is kept as it is; one under other terms is replaced.
    pub fn approve(&self, project: &str, checks: &[CheckCommand], now: DateTime<Utc>) -> Result<Vec<Approval>, String> {
        let _guard = self.lock.lock().unwrap();
        let mut f = self.load_unlocked();
        let policy = effective_of(project, &f.approvals, &f.sandbox);
        let mut made = Vec::new();
        for c in checks {
            let (hash, terms) = (c.hash(), terms_of(&policy.policy, c));
            if f.approvals.iter().any(|a| a.project == project && a.hash == hash && approved_terms(a) == terms && files_hold(a, project)) {
                continue;
            }
            // A project that ran on approvals from before the sandbox keeps its mode once it approves anything new.
            if policy.legacy && !f.sandbox.iter().any(|p| p.project == project) {
                f.sandbox.push(policy.policy.clone());
            }
            f.approvals.retain(|a| !(a.project == project && a.hash == hash));
            // The named files and the scripts they reach, hashed now (section 29.10).
            let files = c.covered_hashed(Path::new(project));
            let id = format!("ca_{}", &super::hex(&<sha2::Sha256 as sha2::Digest>::digest(format!("{project}\n{hash}").as_bytes()))[..12]);
            let a = Approval { id, project: project.to_string(), hash, name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), timeout: c.timeout, env: c.env.clone(), files, approved_at: now, sandbox: Some(terms) };
            f.approvals.push(a.clone());
            made.push(a);
        }
        self.save(&f)?;
        Ok(made)
    }

    /// Revoke one approval; false when there is none with this id.
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let _guard = self.lock.lock().unwrap();
        let mut f = self.load_unlocked();
        let before = f.approvals.len();
        f.approvals.retain(|a| a.id != id);
        if f.approvals.len() == before {
            return Ok(false);
        }
        self.save(&f)?;
        Ok(true)
    }
}

/// Whether the files an approval covers are as they were, in the project folder.
fn files_hold(a: &Approval, project: &str) -> bool {
    super::files::changed(&a.files, Path::new(project)).is_empty()
}
