//! The owner's sandbox policy per project and the terms an approval covers (workflows.md sections 23.4 and 23.5, security work).
//! Kept in the protected `<config>/check-approvals.json` beside the approvals; written only by the owner's route. A project with no
//! record is `sandboxed`, unless it has approvals from before H9 (no terms): those stay valid as `unsandboxed` until he switches.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::approvals::{Approval, ApprovalStore};
use super::CheckCommand;
use crate::sandbox::grants::{check_grant, recheck, Forbidden, MAX_GRANTS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    Sandboxed,
    Unsandboxed,
}

/// What an approval was given under: the mode, and for a sandbox the sorted grants and this command's network tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terms {
    pub mode: SandboxMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
}

impl Terms {
    pub fn unsandboxed() -> Self {
        Self { mode: SandboxMode::Unsandboxed, grants: Vec::new(), network: false }
    }

    pub fn sandboxed(&self) -> bool {
        self.mode == SandboxMode::Sandboxed
    }
}

/// A project's policy as the owner set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPolicy {
    pub project: String,
    pub mode: SandboxMode,
    /// Canonical folders, read-only inside.
    #[serde(default)]
    pub grants: Vec<String>,
    /// The hashes of the commands that may reach the network.
    #[serde(default)]
    pub network: Vec<String>,
    /// The commands of this project's workers may reach the network (workflows.md section 29.3).
    #[serde(default)]
    pub worker_network: bool,
    /// This project's coding agents run in the files-only box (section 29.7).
    #[serde(default)]
    pub coder_sandbox: bool,
    #[serde(default)]
    pub set_at: Option<DateTime<Utc>>,
}

/// The policy that applies to a project now, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effective {
    #[serde(flatten)]
    pub policy: ProjectPolicy,
    /// The owner set it.
    pub set: bool,
    /// Not set, and the project has approvals from before the sandbox: `unsandboxed` because that is what he approved.
    pub legacy: bool,
}

/// The effective policy of `project` among `approvals` and `policies`.
pub(super) fn effective_of(project: &str, approvals: &[Approval], policies: &[ProjectPolicy]) -> Effective {
    if let Some(p) = policies.iter().find(|p| p.project == project) {
        return Effective { policy: p.clone(), set: true, legacy: false };
    }
    let legacy = approvals.iter().any(|a| a.project == project && a.sandbox.is_none());
    let mode = if legacy { SandboxMode::Unsandboxed } else { SandboxMode::Sandboxed };
    Effective { policy: ProjectPolicy { project: project.to_string(), mode, grants: Vec::new(), network: Vec::new(), worker_network: false, coder_sandbox: false, set_at: None }, set: false, legacy }
}

/// The terms of `check` under `policy`.
pub fn terms_of(policy: &ProjectPolicy, check: &CheckCommand) -> Terms {
    match policy.mode {
        SandboxMode::Unsandboxed => Terms::unsandboxed(),
        SandboxMode::Sandboxed => {
            let mut grants = policy.grants.clone();
            grants.sort();
            grants.dedup();
            Terms { mode: SandboxMode::Sandboxed, grants, network: policy.network.contains(&check.hash()) }
        }
    }
}

/// The key of a card: the command's hash and its terms, so a card shown under other terms cannot approve.
/// The files the approval would cover are part of the key when there are any (workflows.md section 29.10): a card shown before one of
/// them changed cannot approve the changed file.
pub fn key_of(hash: &str, terms: &Terms, files: &[super::NamedFile]) -> String {
    let form = if files.is_empty() {
        serde_json::json!({"v": 1, "hash": hash, "terms": terms})
    } else {
        serde_json::json!({"v": 1, "hash": hash, "terms": terms, "files": files})
    };
    super::hex(&Sha256::digest(form.to_string().as_bytes()))
}

/// The terms an approval was given under (`None`, from before the sandbox: unsandboxed).
pub fn approved_terms(a: &Approval) -> Terms {
    a.sandbox.clone().unwrap_or_else(Terms::unsandboxed)
}

impl ApprovalStore {
    /// The deny list grants are checked against.
    pub fn forbidden(&self) -> &Forbidden {
        &self.forbidden
    }

    /// The same store with KAgent's own config and data folders on the deny list.
    pub fn with_forbidden(mut self, forbidden: Forbidden) -> Self {
        self.forbidden = forbidden;
        self
    }

    /// The policy that applies to `project` now.
    pub fn effective(&self, project: &str) -> Effective {
        let f = self.load();
        effective_of(project, &f.approvals, &f.sandbox)
    }

    /// The terms `check` would run under in `project` now.
    pub fn terms(&self, project: &str, check: &CheckCommand) -> Terms {
        terms_of(&self.effective(project).policy, check)
    }

    /// The card's key of `check` in `project` now.
    pub fn key(&self, project: &str, check: &CheckCommand) -> String {
        key_of(&check.hash(), &self.terms(project, check), &check.covered_hashed(Path::new(project)))
    }

    /// Every project with approvals or a policy, sorted, with its effective policy.
    pub fn projects(&self) -> Vec<Effective> {
        let f = self.load();
        let mut names: Vec<String> = f.approvals.iter().map(|a| a.project.clone()).chain(f.sandbox.iter().map(|p| p.project.clone())).collect();
        names.sort();
        names.dedup();
        names.iter().map(|n| effective_of(n, &f.approvals, &f.sandbox)).collect()
    }

    /// The owner sets a project's policy: every grant validated (canonical, not on the deny list, not the project), at most
    /// `MAX_GRANTS`; network ticks are command hashes. The policy as stored.
    pub fn set_policy(&self, project: &str, mode: SandboxMode, grants: &[String], network: &[String], now: DateTime<Utc>) -> Result<ProjectPolicy, String> {
        if grants.len() > MAX_GRANTS {
            return Err(format!("grants: at most {MAX_GRANTS} folders"));
        }
        let mut real: Vec<String> = Vec::new();
        for g in grants.iter().filter(|g| !g.trim().is_empty()) {
            let p = check_grant(g, Some(Path::new(project)), &self.forbidden)?;
            let p = p.to_string_lossy().to_string();
            if !real.contains(&p) {
                real.push(p);
            }
        }
        real.sort();
        let mut ticks: Vec<String> = network.iter().filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).cloned().collect();
        if ticks.len() != network.len() {
            return Err("network: each entry is the hash of an approved command".into());
        }
        ticks.sort();
        ticks.dedup();
        let _guard = self.lock.lock().unwrap();
        let mut f = self.load_unlocked();
        // The workers' fields are set by `set_workers` and kept here.
        let (worker_network, coder_sandbox) = f.sandbox.iter().find(|p| p.project == project).map_or((false, false), |p| (p.worker_network, p.coder_sandbox));
        let policy = ProjectPolicy { project: project.to_string(), mode, grants: real, network: ticks, worker_network, coder_sandbox, set_at: Some(now) };
        f.sandbox.retain(|p| p.project != project);
        f.sandbox.push(policy.clone());
        self.save(&f)?;
        Ok(policy)
    }

    /// The owner sets what a project's workers may do (section 29.3): their commands' network and the coders' files-only box. Neither
    /// is part of a check's terms, so no approval becomes pending. A project with no record gets one with its effective policy.
    pub fn set_workers(&self, project: &str, worker_network: bool, coder_sandbox: bool, now: DateTime<Utc>) -> Result<ProjectPolicy, String> {
        let _guard = self.lock.lock().unwrap();
        let mut f = self.load_unlocked();
        let mut policy = effective_of(project, &f.approvals, &f.sandbox).policy;
        policy.worker_network = worker_network;
        policy.coder_sandbox = coder_sandbox;
        policy.set_at = Some(now);
        f.sandbox.retain(|p| p.project != project);
        f.sandbox.push(policy.clone());
        self.save(&f)?;
        Ok(policy)
    }

    /// Before a sandboxed check: the stored grants, each canonical and allowed still; the first one that moved or is refused now.
    pub fn grants_now(&self, project: &str, terms: &Terms) -> Result<Vec<PathBuf>, String> {
        terms.grants.iter().map(|g| recheck(Path::new(g), Some(Path::new(project)), &self.forbidden)).collect()
    }
}

#[cfg(test)]
mod tests;
