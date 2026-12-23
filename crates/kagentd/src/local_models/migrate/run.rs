//! A run as the page sees it (`GET /api/local-models/migrate/:id`, api.md section 9.1): its state, step, progress and report, kept in
//! the run folder's `report.json` (0600) at every change and sent as `ollamaMigrationChanged` (progress at most twice a second).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::AgentEvent;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::journal;
use super::super::LocalModels;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    FilesOnly,
    Waiting,
    Done,
    Failed,
    Cancelled,
    Interrupted,
    Undoing,
    Undone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub model: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub models: Vec<Value>,
    pub refs: Vec<Value>,
    pub project_rules: Vec<Value>,
    pub providers: Vec<Value>,
    pub restore: Vec<String>,
    #[serde(default)]
    pub undo: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub state: State,
    pub step: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub folder: PathBuf,
    pub copy: bool,
    /// The kind of the last attempt: `apply`, `continue` or `undo` (an older record has none: an apply).
    #[serde(default)]
    pub attempt: String,
    pub progress: Option<Progress>,
    pub error: Option<String>,
    pub report: Option<Report>,
    /// `{path, present}` of the run's `backup/`; filled when answered.
    #[serde(default)]
    pub backup: Value,
    /// Whether this is the newest run (only the newest can be undone); filled when answered.
    #[serde(default)]
    pub newest: bool,
}

/// The run that is active in this daemon: its record, its stop, and when progress was last sent.
pub struct Active {
    pub id: String,
    pub dir: PathBuf,
    pub run: Mutex<Run>,
    pub cancel: AtomicBool,
    pub last_sent: Mutex<Option<Instant>>,
}

impl Active {
    pub fn new(id: String, dir: PathBuf, run: Run) -> Arc<Self> {
        Arc::new(Self { id, dir, run: Mutex::new(run), cancel: AtomicBool::new(false), last_sent: Mutex::new(None) })
    }
}

/// Clears `active` when the work ends, however it ends: a panic in the work leaves the run `failed` (its record says so) and the
/// daemon able to start another attempt, instead of every later apply, continue and undo answering 409 until a restart.
pub struct ActiveGuard {
    lm: Arc<LocalModels>,
    a: Arc<Active>,
}

impl ActiveGuard {
    pub fn new(lm: Arc<LocalModels>, a: Arc<Active>) -> Self {
        Self { lm, a }
    }
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let run = {
                let mut r = self.a.run.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                r.state = State::Failed;
                r.error = Some("the work stopped unexpectedly: look at the log, then Continue or Undo".into());
                r.progress = None;
                r.ended_at = Some(chrono::Utc::now().to_rfc3339());
                r.clone()
            };
            let _ = journal::write_private(&self.a.dir.join("report.json"), &serde_json::to_vec_pretty(&run).unwrap_or_default());
            let _ = self.lm.events.send(AgentEvent::OllamaMigrationChanged { run: serde_json::to_value(&run).unwrap_or(Value::Null) });
        }
        let mut active = self.lm.migrations.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.as_ref().is_some_and(|x| Arc::ptr_eq(x, &self.a)) {
            *active = None;
        }
    }
}

/// The record of a run folder, when it reads.
pub fn load(dir: &Path) -> Option<Run> {
    std::fs::read(dir.join("report.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

impl LocalModels {
    pub(crate) fn runs_root(&self) -> PathBuf {
        journal::root(&self.dirs.data)
    }

    /// The run folder of an id: only a valid id makes a path.
    pub(crate) fn run_dir(&self, id: &str) -> Option<PathBuf> {
        journal::valid_id(id).then(|| self.runs_root().join(id)).filter(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir()))
    }

    /// The ids of every run, newest first.
    pub(crate) fn run_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(self.runs_root()).map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| journal::valid_id(n)).collect()).unwrap_or_default();
        ids.sort_by_key(|a| std::cmp::Reverse(stamp_key(a)));
        ids
    }

    /// A run as answered: the active one from memory, else from its folder; with its backup and whether it is the newest.
    pub(crate) fn run_view(&self, id: &str) -> Option<Run> {
        let dir = self.run_dir(id)?;
        let active = self.migrations.active.lock().unwrap().clone().filter(|a| a.id == id);
        let mut run = match active {
            Some(a) => a.run.lock().unwrap().clone(),
            None => load(&dir)?,
        };
        let backup = dir.join("backup");
        run.backup = serde_json::json!({"path": backup, "present": std::fs::symlink_metadata(&backup).is_ok()});
        run.newest = self.run_ids().first().map(String::as_str) == Some(id);
        Some(run)
    }

    /// `POST .../{id}/cancel`: the run stops between steps or chunks.
    pub fn migrate_cancel(&self, id: &str) -> Result<(), super::super::pull::Refusal> {
        match self.migrations.active.lock().unwrap().as_ref().filter(|a| a.id == id) {
            Some(a) if a.run.lock().unwrap().state == State::Undoing => Err(super::super::pull::Refusal::Conflict("an undo is not cancelled: it ends in a moment".into())),
            Some(a) => {
                a.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
            None => Err(super::super::pull::Refusal::Conflict("that migration is not running".into())),
        }
    }

    /// Keep the active run's record and tell the page; `progress` changes are sent at most twice a second.
    pub(crate) fn save_run(&self, a: &Active, progress_only: bool) {
        if progress_only {
            let mut last = a.last_sent.lock().unwrap();
            if last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
                return;
            }
            *last = Some(Instant::now());
        }
        let run = a.run.lock().unwrap().clone();
        if !progress_only {
            if let Err(e) = journal::write_private(&a.dir.join("report.json"), &serde_json::to_vec_pretty(&run).unwrap_or_default()) {
                tracing::warn!("the record of migration {} could not be written: {e}", a.id);
            }
        }
        let view = self.run_view(&a.id).unwrap_or(run);
        let _ = self.events.send(AgentEvent::OllamaMigrationChanged { run: serde_json::to_value(view).unwrap_or(Value::Null) });
    }
}

/// `ollama-<stamp>[-n]` sorts by its stamp, then by its number.
fn stamp_key(id: &str) -> (String, u32) {
    let rest = id.trim_start_matches("ollama-");
    (rest.get(..15).unwrap_or("").to_string(), rest.get(16..).and_then(|n| n.parse().ok()).unwrap_or(1))
}
