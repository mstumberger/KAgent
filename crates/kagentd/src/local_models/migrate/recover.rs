//! A run the daemon stopped in (local-models.md section 13D.4).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::files;
use super::journal::{self, Journal};
use super::run::{self, Run, State};
use super::super::LocalModels;

impl LocalModels {
    /// After the daemon has bound its port: a run with no `end` line is `interrupted`; the temps its journal names go; a stale lock goes.
    pub fn recover_migrations(&self) {
        // Another daemon on this data folder that is running a migration owns its run and its lock: nothing of it is touched.
        if journal::held_elsewhere(&self.dirs.data) {
            tracing::warn!("a migration lock is held by another running process: no migration is recovered");
            return;
        }
        for id in self.run_ids() {
            let Some(dir) = self.run_dir(&id) else { continue };
            let lines = journal::read(&dir);
            if lines.is_empty() || lines.last().is_some_and(|l| l.step == "end") {
                continue;
            }
            let models = self.models_dir();
            for l in lines.iter().filter(|l| l.step == "file" && l.phase == "intent") {
                let Some(t) = l.data["target"].as_str().map(PathBuf::from) else { continue };
                remove_temp(&files::temp_of(&t), &models);
            }
            let last = lines.iter().rev().find(|l| l.phase == "intent").map(|l| l.step.clone()).unwrap_or_default();
            let mut run = run::load(&dir).unwrap_or(Run { id: id.clone(), state: State::Interrupted, step: last, started_at: String::new(), ended_at: None, folder: PathBuf::new(), copy: false, attempt: String::new(), progress: None, error: None, report: None, backup: Value::Null, newest: false });
            let step = run.step.clone();
            run.state = State::Interrupted;
            run.progress = None;
            run.error = Some(format!("the daemon stopped during the {step} step: Continue or Undo"));
            run.ended_at = Some(chrono::Utc::now().to_rfc3339());
            if let Ok(mut j) = Journal::open(&dir) {
                let seq = j.seq();
                let _ = j.done(seq, "end", json!({"state": "interrupted"}));
            }
            let _ = journal::write_private(&dir.join("report.json"), &serde_json::to_vec_pretty(&run).unwrap_or_default());
            tracing::info!("migration {id} was interrupted during {step}");
        }
        let lock = journal::root(&self.dirs.data).join(journal::LOCK);
        if std::fs::symlink_metadata(&lock).is_ok() {
            tracing::info!("a stale migration lock was removed");
            let _ = std::fs::remove_file(&lock);
        }
    }
}

/// A temp the journal names, removed only when it is a regular file inside the models folder.
fn remove_temp(temp: &Path, models: &Path) {
    let ok = std::fs::symlink_metadata(temp).is_ok_and(|m| m.file_type().is_file()) && super::super::shards::inside(temp, models);
    if ok {
        let _ = std::fs::remove_file(temp);
    }
}
