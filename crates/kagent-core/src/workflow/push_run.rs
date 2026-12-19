//! The engine's side of the push step (workflows.md section 30.8): when a run with a push step ends `done` its cards are made, saved,
//! announced and audited; the owner's answer (the one route, never a tool) pushes on a blocking thread, one push at a time.

use std::sync::Arc;

use super::engine::{Engine, EngineError};
use super::model::Run;
use super::push_step::{self, Answer, AuditLine, PushState};
use crate::protocol::AgentEvent;

impl Engine {
    fn write_audit(&self, run: &Run, lines: Vec<AuditLine>) {
        if let Some(audit) = self.agent.audit() {
            for (kind, data) in lines {
                if let Err(e) = audit.append(kind, &run.run_session, data) {
                    tracing::warn!("the push could not be written to the audit log: {e}");
                }
            }
        }
    }

    fn announce_push(&self, run: &Run, entry: &push_step::PushEntry) {
        if entry.state != PushState::Asking {
            return;
        }
        let Some(f) = &entry.facts else { return };
        let text = format!("Run \"{}\" wants to push {} to {}/{}: {} (open the run to answer)", run.title, entry.task, f.host, f.path.trim_start_matches('/'), f.branch);
        self.agent.emit(AgentEvent::keyed_notice("warn", text, format!("run:{}:push:{}", run.id, entry.task)));
    }

    /// The cards that wait for the owner's click, as the own-window guard's ids (`push:<run>:<task>`, `pull:<run>:<task>`): while one is
    /// there, an input of a model whose window cannot be placed is refused (section 30.8, `platform/own_window.rs`). Read from the runs'
    /// state at each check, so an answer, a restart or a deleted run needs no timer.
    /// A `failed` push card guards for `FAILED_GUARD_HOURS`, then its Push waits until the owner reopens it (the guard and the live button
    /// always go together). A pull request card guards while it waits (no forge is built, so a failed one does not occur outside tests).
    pub fn waiting_cards(&self) -> Vec<String> {
        let pull_waits = |s: super::forge::PullState| matches!(s, super::forge::PullState::Asking | super::forge::PullState::Failed);
        let now = chrono::Utc::now();
        let cells: Vec<_> = self.cells.lock().unwrap().values().cloned().collect();
        let mut out = Vec::new();
        for cell in cells {
            let run = cell.run.lock().unwrap();
            for e in &run.pushes {
                if push_step::waits(e, now) {
                    out.push(format!("push:{}:{}", run.id, e.task));
                }
                if e.pull_request.as_ref().is_some_and(|p| pull_waits(p.state)) {
                    out.push(format!("pull:{}:{}", run.id, e.task));
                }
            }
        }
        out
    }

    /// The owner reopens a failed push card that is older than a day: it guards KAgent's window again and its Push is live
    /// (`POST /api/runs/:id/pushes/:task/reopen`, the owner's route only).
    pub fn reopen_push(&self, id: &str, task: &str) -> Result<Run, EngineError> {
        self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let done = self.modify(id, |r| match r.pushes.iter_mut().find(|e| e.task == task) {
            Some(e) if e.state == PushState::Failed => {
                e.failed_at = Some(chrono::Utc::now());
                true
            }
            _ => false,
        })?;
        if !done {
            return Err(EngineError::Conflict(format!("task {task} has no failed push to reopen")));
        }
        self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))
    }

    /// The card's note about the address (section 30.6), from the book of the last pushed addresses.
    fn note_address(&self, run: &Run, e: &mut push_step::PushEntry) {
        e.address_note = match &e.facts {
            Some(f) => super::push_book::PushBook::beside(self.store.dir()).note(&run.project, &f.url_hash).to_string(),
            None => String::new(),
        };
    }

    /// The cards of a run that ended `done` with a push step (section 30.8). Nothing is pushed here.
    pub(super) async fn prepare_pushes(self: &Arc<Self>, id: &str) {
        let Some(run) = self.get(id) else { return };
        if run.definition.doing(super::definition::Do::Push).is_none() {
            return;
        }
        let policy = self.config().push;
        let snapshot = run.clone();
        let Ok((entries, lines)) = tokio::task::spawn_blocking(move || push_step::prepare(&snapshot, &policy, None)).await else { return };
        self.write_audit(&run, lines);
        let mut entries = entries;
        for e in entries.iter_mut() {
            self.note_address(&run, e);
        }
        let _ = self.modify(id, |r| r.pushes = entries.clone());
        for e in &entries {
            self.announce_push(&run, e);
        }
    }

    /// The owner's answer to the push card of `task` (`POST /api/runs/:id/pushes/:task`, the owner's route only): with `approve` and the
    /// fingerprint he saw, KAgent pushes when the facts are still those; else the card is renewed and the answer is a conflict.
    pub async fn answer_push(self: &Arc<Self>, id: &str, task: &str, fingerprint: &str, approve: bool) -> Result<Run, EngineError> {
        let _one = self.push_lock.lock().await;
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        // Another run of the project could write the repository's config between the check and the push (section 30.6).
        if approve && self.list(Some(&run.project)).iter().any(|r| r.id != run.id && r.state.is_active()) {
            return Err(EngineError::Conflict("another run is working in this project: answer when it ended".into()));
        }
        let policy = self.config().push;
        let (snapshot, task_id, fp) = (run.clone(), task.to_string(), fingerprint.to_string());
        let (answer, lines) = tokio::task::spawn_blocking(move || push_step::answer(&snapshot, &task_id, &fp, approve, &policy, None))
            .await
            .map_err(|e| EngineError::Failed(format!("the push stopped: {e}")))?
            .map_err(EngineError::Conflict)?;
        self.write_audit(&run, lines);
        let (mut entry, conflict) = match answer {
            Answer::Done(e) => (e, None),
            Answer::Again(e, why) => (e, Some(why)),
        };
        self.note_address(&run, &mut entry);
        if entry.state == PushState::Pushed {
            if let Some(f) = &entry.facts {
                let last = super::push_book::Last { url_hash: f.url_hash.clone(), host: f.host.clone(), path: f.path.clone() };
                super::push_book::PushBook::beside(self.store.dir()).pushed(&run.project, last);
            }
        }
        // After a push, the pull request step's card (section 30.9), unless one is open already for this branch.
        let open = entry.pull_request.as_ref().is_some_and(|p| p.state == super::forge::PullState::Opened);
        if entry.state == PushState::Pushed && !open && run.definition.doing(super::definition::Do::PullRequest).is_some() {
            entry.pull_request = super::forge::after_push(&run, &entry, &self.config().push.prefix, self.forge().is_some());
        }
        self.modify(id, |r| {
            if let Some(slot) = r.pushes.iter_mut().find(|e| e.task == entry.task) {
                *slot = entry.clone();
            }
        })?;
        self.announce_push(&run, &entry);
        if entry.state != PushState::Asking {
            let level = if entry.state == PushState::Pushed { "info" } else { "warn" };
            let words = match entry.state {
                PushState::Pushed => format!("pushed {}", entry.facts.as_ref().map_or("", |f| f.branch.as_str())),
                PushState::Denied => "not pushed: you said no".into(),
                _ => format!("not pushed: {}", entry.reason),
            };
            self.agent.emit(AgentEvent::keyed_notice(level, format!("Run \"{}\" task {}: {words}", run.title, entry.task), format!("run:{id}:push:{}", entry.task)));
        }
        match conflict {
            Some(why) => Err(EngineError::Conflict(why)),
            None => self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'"))),
        }
    }
}
