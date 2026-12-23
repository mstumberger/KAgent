//! Undo, continue, the backup's removal and an interrupted run (local-models.md section 13D.4; a migration): undo walks the journal of
//! every attempt in reverse and puts back only what is still as the run left it; continue repeats apply on a fresh preview in the same
//! run folder; at the daemon's start a run with no `end` line is `interrupted` and only the temps its journal names are removed.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use super::apply::{Host, Start};
use super::http::OwnerClick;
use super::journal::{self, Journal, Line, Lock};
use super::run::{self, Active, Run, State};
use super::super::pull::Refusal;
use super::super::LocalModels;

/// The body of `POST .../{id}/undo`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UndoReq {
    /// Also delete a target that is the last copy of its model (Ollama's own was removed since).
    #[serde(default)]
    pub delete_last_copy: bool,
}

/// The actions an undo looks at, newest first: those with a `done` line, and a `ref` or `rules` intent with no line at all (a stop
/// between the action and its line: the compare-and-set of the new value makes undoing it safe). A `file` intent with no line was
/// settled before (`settle.rs`). A `failed` action did not happen.
pub(super) fn undo_intents(lines: &[Line]) -> Vec<&Line> {
    let mut v: Vec<&Line> = lines
        .iter()
        .filter(|l| l.phase == "intent" && matches!(l.step.as_str(), "provider" | "rules" | "ref" | "file"))
        .filter(|l| match journal::outcome(lines, l.seq) {
            Some(o) => o.phase == "done",
            None => matches!(l.step.as_str(), "ref" | "rules"),
        })
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.seq));
    v
}

impl LocalModels {
    fn not_active(&self) -> Result<(), Refusal> {
        if self.migrations.active.lock().unwrap().is_some() {
            return Err(Refusal::Conflict("a migration is running".into()));
        }
        Ok(())
    }

    fn stored(&self, id: &str) -> Result<(PathBuf, Run), Refusal> {
        let dir = self.run_dir(id).ok_or_else(|| Refusal::Missing("no such migration".into()))?;
        let run = run::load(&dir).ok_or_else(|| Refusal::Missing("the record of that migration cannot be read".into()))?;
        Ok((dir, run))
    }

    /// `POST .../{id}/continue`: apply again in the same run folder, with its folder and tick, on a fresh preview.
    pub async fn migrate_continue(self: &Arc<Self>, _click: OwnerClick, host: Arc<dyn Host>, id: &str) -> Result<String, Refusal> {
        self.not_active()?;
        let (dir, mut run) = self.stored(id)?;
        if !matches!(run.state, State::Interrupted | State::Cancelled | State::FilesOnly | State::Waiting | State::Failed) {
            return Err(Refusal::Conflict(format!("a {} run has nothing to continue", serde_json::to_value(run.state).unwrap_or_default().as_str().unwrap_or(""))));
        }
        if run.attempt == "undo" {
            return Err(Refusal::Conflict("the last attempt was an undo: undo again (nothing is applied again)".into()));
        }
        let lock = Lock::take(&self.dirs.data, id).map_err(Refusal::Conflict)?;
        // A file in place whose line was not written (a stop in between) is settled first, so the preview sees it as held.
        self.settle_journal(&dir, &run.folder);
        let p = self.migrate_preview(Some(&run.folder.to_string_lossy())).await;
        if !p.folder_found {
            return Err(Refusal::Conflict(p.notes.first().cloned().unwrap_or_default()));
        }
        run.state = State::Running;
        run.error = None;
        run.ended_at = None;
        let copy = run.copy;
        self.start_work(Start { host, dir, run, p, copy, lock, kind: "continue" }).map_err(Refusal::Conflict)?;
        Ok(id.to_string())
    }

    /// `DELETE .../{id}/backup`: the backup folder of a run that is not active. It holds copies of the owner's settings and keys, so it takes
    /// the owner's click like apply and undo.
    pub fn migrate_delete_backup(&self, _click: OwnerClick, id: &str) -> Result<(), Refusal> {
        if self.migrations.active.lock().unwrap().as_ref().is_some_and(|a| a.id == id) {
            return Err(Refusal::Conflict("the migration is running".into()));
        }
        let (dir, _) = self.stored(id)?;
        let b = dir.join("backup");
        match std::fs::symlink_metadata(&b) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&b).map_err(|e| Refusal::Conflict(format!("the backup could not be deleted: {e}"))),
            Ok(_) => Err(Refusal::Conflict("the backup is not a folder: left as it is".into())),
            Err(_) => Ok(()),
        }
    }

    /// `POST .../{id}/undo`: only the newest run that is not undone, and none while a run is active.
    pub async fn migrate_undo(self: &Arc<Self>, _click: OwnerClick, host: Arc<dyn Host>, id: &str, req: UndoReq) -> Result<String, Refusal> {
        self.not_active()?;
        let (dir, mut run) = self.stored(id)?;
        if run.state == State::Undone {
            return Err(Refusal::Conflict("that run is undone already".into()));
        }
        for newer in self.run_ids().iter().take_while(|n| n.as_str() != id) {
            if self.run_dir(newer).and_then(|d| run::load(&d)).is_some_and(|r| r.state != State::Undone) {
                return Err(Refusal::Conflict("undo the newer run first".into()));
            }
        }
        let lock = Lock::take(&self.dirs.data, id).map_err(Refusal::Conflict)?;
        self.settle_journal(&dir, &run.folder);
        let mut j = Journal::open(&dir).map_err(|e| Refusal::Conflict(format!("the journal could not be opened: {e}")))?;
        j.intent("begin", json!({"attempt": "undo", "deleteLastCopy": req.delete_last_copy})).map_err(Refusal::Conflict)?;
        run.state = State::Undoing;
        run.attempt = "undo".into();
        run.step = "undo".into();
        run.error = None;
        let a = Active::new(id.to_string(), dir, run);
        *self.migrations.active.lock().unwrap() = Some(a.clone());
        self.save_run(&a, false);
        let me = self.clone();
        tokio::spawn(async move { me.undo_work(a, j, lock, host, req.delete_last_copy).await });
        Ok(id.to_string())
    }
}
