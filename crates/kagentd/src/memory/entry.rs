//! A memory as it is stored (memory.md section 1): its fields, and what its source and dates make of it (superseded, unreviewed, a
//! candidate, held, recalled).

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::{MemorySource, MemoryType, MACHINE, USER};

/// A memory as it is stored (memory.md section 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    /// The file name without `.md`: `^[a-z0-9][a-z0-9-]{0,63}$`.
    pub name: String,
    pub description: String,
    /// The body, without the frontmatter.
    pub body: String,
    pub r#type: MemoryType,
    pub created: NaiveDate,
    pub updated: NaiveDate,
    pub source: MemorySource,
    /// The owner has seen it (a memory of the agent's starts unreviewed).
    pub reviewed: bool,
    /// The last day it counts: `memory_forget` and `replaces` set it.
    pub valid_until: Option<NaiveDate>,
    /// The memory that replaced this one.
    pub superseded_by: Option<String>,
    /// The project folder (canonical) of the turn that wrote it (memory.md section 12.1): its rule decides where the memory may go.
    /// None: written outside a project, by the owner, or before memories kept their project.
    pub project: Option<String>,
    /// When the file was last written. Among memories updated the same day, the one
    /// written last is the newer (memory.md section 2).
    pub modified: Option<DateTime<Utc>>,
    pub bytes: u64,
    /// Where an imported instruction file came from (import.md section 10.3); None for every other memory.
    pub origin: Option<Origin>,
}

/// The file an imported memory was made from (memory.md section 1: `importedFrom`, `importedPath`, `importedHash`, `importedAt`).
/// The path and the agent are data from another tool's file: shown escaped, never opened again without the import's own checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Origin {
    /// The agent: `claude`, `codex`, `copilot`, `agents-md` (`[a-z0-9-]`, at most 32).
    pub from: String,
    /// The absolute path of the file as it was read.
    pub path: String,
    /// `sha256:<64 hex>` of the raw bytes of the file.
    pub hash: String,
    pub at: DateTime<Utc>,
}

/// Whether `name` is one of the two core files.
pub fn is_core(name: &str) -> bool {
    name == USER || name == MACHINE
}

/// Today, as the dates of a memory file are written: the local date.
pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

impl Memory {
    pub fn is_core(&self) -> bool {
        is_core(&self.name)
    }

    /// Superseded (memory.md section 2): replaced by another memory, forgotten, or past
    /// its last day. Not recalled and not found by a search; `memory_get` still answers.
    pub fn superseded(&self, today: NaiveDate) -> bool {
        self.superseded_by.as_deref().is_some_and(|s| !s.is_empty()) || self.valid_until.is_some_and(|d| d <= today)
    }

    /// Written by the agent, captured from a page or imported from another agent's file, and not seen by the owner.
    pub fn unreviewed(&self) -> bool {
        matches!(self.source, MemorySource::Agent | MemorySource::Capture | MemorySource::Import) && !self.reviewed
    }

    /// A page the owner captured, or an instruction file imported, that the owner has not accepted (extension.md section 7,
    /// memory.md section 11.1): a file, but not a memory yet. The same set as `held`, written out on its own: the second layer of the
    /// hold, out of recall, search, vectors, maps and the note's re-check even if the choke point were wrong.
    pub fn candidate(&self) -> bool {
        matches!(self.source, MemorySource::Capture | MemorySource::Import) && !self.reviewed
    }

    /// An imported instruction file or a browser capture the owner has not accepted (memory.md section 11.1, one rule for both
    /// sources): `MemoryHub::all` and `get` never return it, so no model path sees it; only the owner's routes read it
    /// (`MemoryHub::owner_all`, `owner_get`).
    pub fn held(&self) -> bool {
        matches!(self.source, MemorySource::Import | MemorySource::Capture) && !self.reviewed
    }

    /// `sha256:<hex>` of everything a model would read of it once accepted: name, description, type, project and body, each
    /// ended by a NUL. The page shows it as `contentHash` and the accept is checked against it (memory.md section 11.1): the one
    /// function for both, for an import and a capture alike, so a change of the frontmatter alone is caught as well as of the body.
    pub fn content_hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for part in [self.name.as_str(), self.description.as_str(), self.r#type.as_str(), self.project.as_deref().unwrap_or(""), self.body.as_str()] {
            h.update(part.as_bytes());
            h.update([0u8]);
        }
        format!("sha256:{}", h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>())
    }

    /// Whether recall, search, the index and the vocabulary may use it: current, and not a candidate.
    pub fn recalled(&self, today: NaiveDate) -> bool {
        !self.superseded(today) && !self.candidate()
    }
}

#[cfg(test)]
impl Memory {
    /// A memory of the owner's, as the tests of the scorer and the API use them.
    pub(super) fn sample(name: &str, r#type: MemoryType, updated: &str, description: &str, body: &str) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            body: body.into(),
            r#type,
            created: NaiveDate::parse_from_str("2026-01-01", "%Y-%m-%d").unwrap(),
            updated: NaiveDate::parse_from_str(updated, "%Y-%m-%d").unwrap(),
            source: MemorySource::User,
            reviewed: true,
            valid_until: None,
            superseded_by: None,
            project: None,
            modified: None,
            bytes: body.len() as u64,
            origin: None,
        }
    }
}
