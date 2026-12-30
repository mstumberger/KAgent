//! The jobs on disk: `<data>/deep-research/<session>/<id>.json` (0600, whole or not at all). A folder is made when a job starts and never by a
//! later save, so a job whose conversation was deleted cannot come back.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use kagent_core::research::report::{Gathered, Report};
use kagent_core::research::{Depth, State, Step};
use serde::{Deserialize, Serialize};

/// Who started a research.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    Owner,
    /// The agent asked and the owner allowed it.
    Agent,
    /// Nobody was asked: inside `research.unattendedCost`.
    Unattended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub session: String,
    pub by: By,
    pub question: String,
    pub depth: Depth,
    #[serde(default)]
    pub sites: Vec<String>,
    #[serde(default)]
    pub without: Vec<String>,
    /// Micro-units of `currency`.
    pub max_cost: i64,
    pub currency: String,
    pub model: String,
    pub reader: String,
    /// The guard knows the price of both models; else the cost is unknown and only the other limits hold.
    pub priced: bool,
    pub state: State,
    pub step: Step,
    pub searches: usize,
    pub pages: usize,
    pub claims: usize,
    pub micro: i64,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    /// Why there is no report.
    #[serde(default)]
    pub error: Option<String>,
    /// What was found so far; empty once the report is there.
    #[serde(default)]
    pub found: Gathered,
    #[serde(default)]
    pub report: Option<Report>,
    /// The report stands in the conversation.
    #[serde(default)]
    pub delivered: bool,
}

pub struct Store {
    root: PathBuf,
}

/// A name that is one folder or file of the store, never a path.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn read(path: &Path) -> Option<Record> {
    let text = std::fs::read(path).ok()?;
    serde_json::from_slice(&text).inspect_err(|e| tracing::warn!("research: {} cannot be read: {e}", path.display())).ok()
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn folder(&self, session: &str) -> Option<PathBuf> {
        plain(session).then(|| self.root.join(session))
    }

    /// The first save of a job.
    pub fn create(&self, record: &Record) -> std::io::Result<()> {
        let folder = self.folder(&record.session).ok_or(std::io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(folder)?;
        self.save(record)
    }

    pub fn save(&self, record: &Record) -> std::io::Result<()> {
        let folder = self.folder(&record.session).filter(|_| plain(&record.id)).ok_or(std::io::ErrorKind::InvalidInput)?;
        let text = serde_json::to_vec(record)?;
        kagent_core::atomic::write_with(&folder.join(format!("{}.json", record.id)), &text, kagent_core::atomic::Options::PRIVATE)
    }

    pub fn load(&self, session: &str, id: &str) -> Option<Record> {
        read(&self.folder(session).filter(|_| plain(id))?.join(format!("{id}.json")))
    }

    /// The jobs of a conversation, newest first.
    pub fn list(&self, session: &str) -> Vec<Record> {
        let Some(files) = self.folder(session).and_then(|f| std::fs::read_dir(f).ok()) else { return Vec::new() };
        let mut all: Vec<Record> = files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| read(&p)).collect();
        all.sort_by_key(|r| std::cmp::Reverse(r.started_at));
        all
    }

    /// Every conversation that has a job.
    pub fn sessions(&self) -> Vec<String> {
        std::fs::read_dir(&self.root).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| plain(n)).collect()
    }

    pub fn remove(&self, session: &str) {
        let Some(folder) = self.folder(session).filter(|f| f.is_dir()) else { return };
        if let Err(e) = std::fs::remove_dir_all(&folder) {
            tracing::warn!("research: {} was not deleted: {e}", folder.display());
        }
    }
}
