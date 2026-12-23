//! Apply (local-models.md section 13D.3; security work and a migration): the preview is computed again and must have the owner's
//! `planId`, the lock is taken, a run folder is made, and the steps run in the background, each journaled before and after: backup,
//! files, router, load test, references, project rules, provider. A step that cannot go on ends the run in a state the card offers
//! Continue (and Undo) for. Only `http.rs` can make the `OwnerClick` these take.

use std::path::PathBuf;
use std::sync::Arc;

use kagent_core::protocol::AgentEvent;
use serde::Deserialize;
use serde_json::{json, Value};

use super::files::How;
use super::http::OwnerClick;
use super::journal::{self, Journal, Lock};
use super::plan::Preview;
use super::run::{Active, ActiveGuard, Report, Run, State};
use super::super::pull::Refusal;
use super::super::LocalModels;

/// What writes the settings (the owner's settings path in the daemon) and where KAgent's own files are.
#[async_trait::async_trait]
pub trait Host: Send + Sync {
    /// A merge patch through the owner's settings path: the role checks, the lock, the save, the after-change steps.
    async fn write_settings(&self, patch: Value) -> Result<(), String>;
    fn settings_file(&self) -> PathBuf;
    fn providers_file(&self) -> PathBuf;
}

/// The body of `POST /api/local-models/migrate`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyReq {
    pub plan_id: String,
    #[serde(default)]
    pub copy: bool,
    #[serde(default)]
    pub folder: Option<String>,
}

/// What became of one model of the preview in this attempt.
#[derive(Debug, Clone, Default)]
pub struct ModelOut {
    /// Its files are in the library (placed now, or already there).
    pub ready: bool,
    pub how: Option<How>,
    pub preset_id: Option<String>,
    /// `Some(true)` after a load test it passed, `Some(false)` after one it failed.
    pub loaded: Option<bool>,
    /// Why it is kept or failed.
    pub reason: Option<String>,
    pub failed: bool,
}

/// How the steps ended.
pub enum End {
    State(State, Option<String>),
    /// Tests only: the daemon was "killed" after a step.
    Killed,
}

/// One attempt (an apply or a continue) at work.
pub struct Work {
    pub lm: Arc<LocalModels>,
    pub host: Arc<dyn Host>,
    pub a: Arc<Active>,
    pub j: Journal,
    pub p: Preview,
    pub copy: bool,
    pub outs: Vec<ModelOut>,
    pub report: Report,
    /// `(name in backup/, the original path)` of each file backed up.
    pub backed: Vec<(String, PathBuf)>,
    pub lock: Option<Lock>,
}

impl Work {
    pub fn cancelled(&self) -> bool {
        self.a.cancel.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The run's step as shown, kept and sent.
    pub fn step(&self, step: &str) {
        self.a.run.lock().unwrap().step = step.to_string();
        self.lm.save_run(&self.a, false);
    }

    /// After a step: a cancel ends the run; a test's kill stops it with no `end` line.
    pub fn after(&self, step: &str) -> Result<(), End> {
        let mut kill = self.lm.migrations.cfg.kill_after.lock().unwrap();
        if *kill == Some(step) {
            *kill = None;
            return Err(End::Killed);
        }
        drop(kill);
        if self.cancelled() {
            return Err(End::State(State::Cancelled, None));
        }
        Ok(())
    }
}

/// A journal line that could not be written ends the run.
pub fn jfail(e: String) -> End {
    End::State(State::Failed, Some(e))
}

/// The text of a refusal of the module.
pub fn said(r: Refusal) -> String {
    match r {
        Refusal::Invalid(m) | Refusal::Conflict(m) | Refusal::Missing(m) | Refusal::Upstream(m) => m,
    }
}

impl LocalModels {
    /// `POST /api/local-models/migrate`: a new run, when the preview still has the owner's `planId`.
    pub async fn migrate_apply(self: &Arc<Self>, _click: OwnerClick, host: Arc<dyn Host>, req: ApplyReq) -> Result<String, Refusal> {
        if self.migrations.active.lock().unwrap().is_some() {
            return Err(Refusal::Conflict("a migration is running".into()));
        }
        let p = self.migrate_preview(req.folder.as_deref()).await;
        if p.plan_id != req.plan_id {
            return Err(Refusal::Conflict("something changed since the preview: look again".into()));
        }
        if !p.folder_found {
            return Err(Refusal::Invalid(p.notes.first().cloned().unwrap_or_else(|| "no Ollama models folder".into())));
        }
        if !p.models.iter().any(|m| m.action.moves()) {
            return Err(Refusal::Invalid("nothing to move".into()));
        }
        let (id, dir) = journal::new_run(&self.dirs.data).map_err(|e| Refusal::Conflict(format!("the run folder could not be made: {e}")))?;
        let lock = match Lock::take(&self.dirs.data, &id) {
            Ok(l) => l,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(Refusal::Conflict(e));
            }
        };
        let folder = p.ollama_folder.clone().unwrap_or_default();
        let run = Run { id: id.clone(), state: State::Running, step: "start".into(), started_at: chrono::Utc::now().to_rfc3339(), ended_at: None, folder, copy: req.copy, attempt: "apply".into(), progress: None, error: None, report: None, backup: Value::Null, newest: true };
        let attempt = Start { host, dir, run, p, copy: req.copy, lock, kind: "apply" };
        self.start_work(attempt).map_err(Refusal::Conflict)?;
        Ok(id)
    }

    /// The run is made active, its plan kept, and its steps start in the background.
    pub(crate) fn start_work(self: &Arc<Self>, mut s: Start) -> Result<(), String> {
        s.run.attempt = s.kind.into();
        journal::write_private(&s.dir.join("plan.json"), &serde_json::to_vec_pretty(&s.p).unwrap_or_default()).map_err(|e| format!("the plan could not be kept: {e}"))?;
        let mut j = Journal::open(&s.dir).map_err(|e| format!("the journal could not be opened: {e}"))?;
        j.intent("begin", json!({"attempt": s.kind, "copy": s.copy})).map_err(|e| e.to_string())?;
        let a = Active::new(s.run.id.clone(), s.dir.clone(), s.run);
        *self.migrations.active.lock().unwrap() = Some(a.clone());
        self.save_run(&a, false);
        let outs = vec![ModelOut::default(); s.p.models.len()];
        let w = Work { lm: self.clone(), host: s.host, a, j, p: s.p, copy: s.copy, outs, report: Report::default(), backed: Vec::new(), lock: Some(s.lock) };
        tokio::spawn(w.go());
        Ok(())
    }
}

/// What an attempt starts with.
pub struct Start {
    pub host: Arc<dyn Host>,
    pub dir: PathBuf,
    pub run: Run,
    pub p: Preview,
    pub copy: bool,
    pub lock: Lock,
    pub kind: &'static str,
}

impl Work {
    async fn steps(&mut self) -> Result<State, End> {
        self.step("backup");
        self.backup().map_err(|e| End::State(State::Failed, Some(e)))?;
        self.after("backup")?;
        self.step("files");
        self.files().await?;
        self.after("files")?;
        self.step("router");
        self.router().await?;
        self.after("router")?;
        self.step("load");
        self.load_tests().await?;
        self.after("load")?;
        self.step("refs");
        self.refs().await?;
        self.after("refs")?;
        self.step("rules");
        self.rules().await?;
        self.after("rules")?;
        self.step("provider");
        self.provider()?;
        self.after("provider")?;
        Ok(State::Done)
    }

    /// The steps, then the end: the `end` line, the record, the report, the lock let go, a notice.
    pub async fn go(mut self) {
        let _guard = ActiveGuard::new(self.lm.clone(), self.a.clone());
        let end = self.steps().await;
        let (state, error) = match end {
            Ok(s) => (s, None),
            Err(End::State(s, e)) => (s, e),
            Err(End::Killed) => {
                // As if the daemon died here: no end line, the record says running, the lock stays behind.
                if let Some(l) = self.lock.take() {
                    l.leak();
                }
                *self.lm.migrations.active.lock().unwrap() = None;
                return;
            }
        };
        let seq = self.j.seq();
        if let Err(e) = self.j.done(seq, "end", json!({"state": state})) {
            tracing::warn!("migration {}: {e}", self.a.id);
        }
        let report = self.build_report();
        let moved = report.models.iter().filter(|m| m["result"] == "moved").count();
        let kept = report.refs.iter().filter(|r| r["result"] != "rewritten").count();
        {
            let mut r = self.a.run.lock().unwrap();
            r.state = state;
            r.error = error;
            r.progress = None;
            r.ended_at = Some(chrono::Utc::now().to_rfc3339());
            r.report = Some(report);
            r.step = "end".into();
        }
        self.lm.save_run(&self.a, false);
        self.lock = None;
        *self.lm.migrations.active.lock().unwrap() = None;
        if state == State::Done {
            let text = format!("{moved} models moved to llama.cpp; {kept} references kept on Ollama");
            let _ = self.lm.events.send(AgentEvent::keyed_notice("info", text, "local-models:migrate"));
        }
    }

    fn build_report(&mut self) -> Report {
        let mut r = std::mem::take(&mut self.report);
        r.models = self
            .p
            .models
            .iter()
            .zip(&self.outs)
            .map(|(m, o)| {
                let result = if o.failed {
                    "failed"
                } else if !m.action.moves() {
                    "skipped"
                } else if o.ready && o.loaded != Some(false) {
                    "moved"
                } else {
                    "kept"
                };
                json!({"name": m.name, "target": m.target, "how": o.how, "presetId": o.preset_id.clone().or_else(|| m.preset_id.clone()), "loaded": o.loaded, "result": result, "reason": o.reason.clone().or_else(|| m.reason.clone())})
            })
            .collect();
        let dir = self.a.dir.join("backup");
        r.restore = self.backed.iter().map(|(name, orig)| format!("cp -p {} {}", sh_quote(&dir.join(name).display().to_string()), sh_quote(&orig.display().to_string()))).collect();
        r
    }
}

/// A word for `sh`: in single quotes, a `'` inside written `'\''` (a file name of the owner may hold one).
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
