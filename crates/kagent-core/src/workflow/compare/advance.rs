//! The life of a comparison after it started (workflows.md sections 22.6 and 22.7): the candidates that wait for a free slot start when a run
//! lets go of one, Stop, Continue, the approval of the checks, Keep and cleanup. Nothing here merges, pushes or deletes a branch.

use std::sync::Arc;

use chrono::Utc;

use super::{CandidateInit, CandidateState, CompareState, CompareTag, Comparison};
use crate::audit::remote;
use crate::workflow::engine::{Engine, EngineError, StartRequest};
use crate::workflow::model::RunState;

impl Engine {
    pub fn comparison(&self, id: &str) -> Option<Comparison> {
        self.comparisons.lock().unwrap().get(id).cloned()
    }

    /// Newest first; with `project`, only that folder's.
    pub fn list_comparisons(&self, project: Option<&str>) -> Vec<Comparison> {
        let mut out: Vec<Comparison> = self.comparisons.lock().unwrap().values().filter(|c| project.is_none_or(|p| c.project == p)).cloned().collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        out
    }

    pub(super) fn comparisons_of(&self, project: &str) -> Vec<Comparison> {
        self.list_comparisons(Some(project))
    }

    /// Derived from the candidates' runs, never stored (section 22.7).
    pub fn comparison_state(&self, c: &Comparison) -> CompareState {
        if c.stopped {
            return CompareState::Stopped;
        }
        if c.awaiting_checks {
            return CompareState::AwaitingChecks;
        }
        let open = c.candidates.iter().any(|k| match k.state {
            CandidateState::Queued => true,
            CandidateState::Started => k.run.as_deref().and_then(|r| self.get(r)).is_none_or(|r| !r.state.is_final()),
            CandidateState::Stopped | CandidateState::Failed => false,
        });
        if open { CompareState::Running } else { CompareState::Done }
    }

    pub(in crate::workflow) fn save_comparison(&self, c: &Comparison) -> std::io::Result<()> {
        self.compare_store.save(c)?;
        self.comparisons.lock().unwrap().insert(c.id.clone(), c.clone());
        Ok(())
    }

    fn modify_comparison<R>(&self, id: &str, f: impl FnOnce(&mut Comparison) -> R) -> Result<R, EngineError> {
        let mut c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        let out = f(&mut c);
        c.updated_at = Utc::now();
        self.save_comparison(&c).map_err(|e| EngineError::Failed(format!("the comparison cannot be saved: {e}")))?;
        Ok(out)
    }

    /// A run let go of its slot: the comparisons with candidates that wait try to start them (no timer, an event).
    pub(in crate::workflow) fn kick_comparisons(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let ids: Vec<String> = self.comparisons.lock().unwrap().values().filter(|c| !c.stopped && !c.awaiting_checks && !c.halted && c.candidates.iter().any(|k| k.state == CandidateState::Queued)).map(|c| c.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        handle.spawn(async move {
            for id in ids {
                me.advance_comparison(&id).await;
            }
        });
    }

    /// Start the queued candidates, in label order, while `workflows.maxRuns` allows.
    pub(in crate::workflow) async fn advance_comparison(self: &Arc<Self>, id: &str) {
        let _one = self.compare_lock.lock().await;
        loop {
            let Some(c) = self.comparison(id) else { return };
            if c.stopped || c.awaiting_checks || c.halted {
                return;
            }
            let Some(cand) = c.candidates.iter().find(|k| k.state == CandidateState::Queued).cloned() else { return };
            let definition = super::start::candidate_definition(&c.definition, &cand.worker, &c.budget);
            let req = StartRequest { workflow: c.workflow.clone(), project: c.project.clone(), goal: c.goal.clone(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None };
            let init = CandidateInit { definition, base: c.base.clone(), tag: CompareTag { comparison: c.id.clone(), label: cand.label.clone() } };
            match remote::scope(c.started_by.clone(), self.start_inner(req, Some(init))).await {
                Ok(run) => {
                    let (label, run_id) = (cand.label.clone(), run.id.clone());
                    let stopped = self.modify_comparison(id, |c| {
                        if let Some(k) = c.candidates.iter_mut().find(|k| k.label == label) {
                            k.state = CandidateState::Started;
                            k.run = Some(run_id);
                        }
                        c.stopped
                    });
                    // Stop came while the run was being made: it does not go on.
                    if stopped.unwrap_or(false) {
                        let _ = self.stop_run(&run.id).await;
                    }
                }
                // No free slot (`workflows.maxRuns`): it stays queued and starts when a run lets go of one.
                Err(EngineError::Conflict(_)) => return,
                Err(e) => {
                    let (label, why) = (cand.label.clone(), e.to_string());
                    let _ = self.modify_comparison(id, |c| {
                        if let Some(k) = c.candidates.iter_mut().find(|k| k.label == label) {
                            k.state = CandidateState::Failed;
                            k.reason = why;
                        }
                    });
                }
            }
        }
    }

    /// At daemon start: the comparisons are read back; queued candidates wait for Continue (nothing starts by itself after a restart).
    pub(in crate::workflow) fn recover_comparisons(&self) {
        for mut c in self.compare_store.load_all() {
            if !c.stopped && !c.awaiting_checks && c.candidates.iter().any(|k| k.state == CandidateState::Queued) && !c.halted {
                c.halted = true;
                c.reason = "the daemon restarted: continue it to start the candidates that were waiting".into();
                if let Err(e) = self.compare_store.save(&c) {
                    tracing::warn!(comparison = %c.id, "the comparison could not be saved: {e}");
                }
            }
            self.comparisons.lock().unwrap().insert(c.id.clone(), c);
        }
    }

    /// Stop every candidate (section 22.7): a queued one becomes `stopped` without ever having a run.
    pub async fn stop_comparison(self: &Arc<Self>, id: &str) -> Result<Comparison, EngineError> {
        self.stop_comparison_for(id, "stopped by the owner").await
    }

    pub(in crate::workflow) async fn stop_comparison_for(self: &Arc<Self>, id: &str, why: &str) -> Result<Comparison, EngineError> {
        let c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        if !self.comparison_state(&c).is_open() {
            return Err(EngineError::Conflict("the comparison has ended already".into()));
        }
        self.modify_comparison(id, |c| {
            c.stopped = true;
            c.awaiting_checks = false;
            c.pending_checks.clear();
            c.reason = why.into();
            for k in c.candidates.iter_mut().filter(|k| k.state == CandidateState::Queued) {
                k.state = CandidateState::Stopped;
            }
        })?;
        for run in c.candidates.iter().filter_map(|k| k.run.clone()) {
            let _ = self.stop_run_for(&run, why).await;
        }
        self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))
    }

    /// After a restart: the paused candidates go on and the queue starts again.
    pub async fn continue_comparison(self: &Arc<Self>, id: &str) -> Result<Comparison, EngineError> {
        let c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        if !self.comparison_state(&c).is_open() {
            return Err(EngineError::Conflict("the comparison has ended already".into()));
        }
        self.modify_comparison(id, |c| {
            c.halted = false;
            c.reason.clear();
        })?;
        for run in c.candidates.iter().filter_map(|k| k.run.clone()) {
            if self.get(&run).is_some_and(|r| r.state == RunState::Paused) {
                let _ = self.continue_run(&run).await;
            }
        }
        self.advance_comparison(id).await;
        self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))
    }

    /// The owner approves the commands the card listed (exactly that set); the candidates then start.
    pub async fn approve_compare_checks(self: &Arc<Self>, id: &str, hashes: &[String]) -> Result<Comparison, EngineError> {
        let c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        if !c.awaiting_checks || c.stopped {
            return Err(EngineError::Conflict("the comparison does not wait for check commands to be approved".into()));
        }
        let store = self.approvals().ok_or_else(|| EngineError::Failed("check approvals are not available".into()))?;
        let checks = match crate::workflow::checks::step::match_card(&store, &c.project, &c.definition.checks, &c.pending_checks, hashes) {
            Ok(k) => k,
            Err((card, why)) => {
                let _ = self.modify_comparison(id, |c| c.pending_checks = card.clone());
                return Err(EngineError::Conflict(why));
            }
        };
        store.approve(&c.project, &checks, self.now()).map_err(|e| EngineError::Failed(format!("the approvals could not be saved: {e}")))?;
        self.modify_comparison(id, |c| {
            c.awaiting_checks = false;
            c.pending_checks.clear();
        })?;
        self.advance_comparison(id).await;
        self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))
    }
}
