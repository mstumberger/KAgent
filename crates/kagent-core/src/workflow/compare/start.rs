//! Starting a comparison (workflows.md section 22.2, 22.3): everything is checked before anything is made, so a refusal leaves no
//! worktree, no run and no file.

use std::sync::Arc;

use chrono::Utc;

use super::{Candidate, CandidateState, Comparison, WorkerSpec, LABELS, MAX_CANDIDATES, MIN_CANDIDATES};
use crate::agent::children::cut;
use crate::workflow::budget::Limits;
use crate::workflow::definition::{Definition, Kind, Role, WorkerRef};
use crate::workflow::engine::{Engine, EngineError, MAX_GOAL_CHARS};
use crate::workflow::model::{title_of, RunBase};

pub struct CompareRequest {
    pub workflow: String,
    pub project: String,
    pub goal: String,
    /// What each candidate may use (merged over the definition's task limits): required in at least one unit.
    pub budget: Limits,
    pub workers: Vec<WorkerSpec>,
    /// The owner can be shown the card of check commands now.
    pub attended: bool,
}

/// The definition a candidate runs: the comparison's with the implementer step's worker replaced, one worker (no `hard`), a worktree,
/// and the budget merged over the task default.
pub fn candidate_definition(def: &Definition, worker: &WorkerSpec, budget: &Limits) -> Definition {
    let mut d = def.clone();
    if let Some(step) = d.steps.iter_mut().find(|s| s.role == Role::Implementer) {
        step.worker = Some(WorkerRef { kind: worker.kind, profile: worker.profile.clone() });
        step.model = worker.model.clone().map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
        step.hard = None;
        step.isolation = Some("worktree".into());
    }
    d.budget.task = budget.or(d.budget.task);
    d
}

/// A limit in at least one unit for each candidate: the request's, the definition's task or run limits, or the implementer step's.
fn has_limit(def: &Definition) -> bool {
    !(def.budget.task.is_none() && def.budget.run.is_none() && def.step(Role::Implementer).is_none_or(|s| s.budget.is_none()))
}

/// The candidates' labels in a random order: a shuffle made from a random id, not from the order the owner typed.
fn shuffled(n: usize) -> Vec<usize> {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        order.swap(i, bytes[i] as usize % (i + 1));
    }
    order
}

impl Engine {
    /// Start a comparison: validate it all, then record it and start the candidates that a free slot allows.
    pub async fn start_comparison(self: &Arc<Self>, req: CompareRequest) -> Result<Comparison, EngineError> {
        let def = (self.definitions)(&req.workflow).map_err(|e| EngineError::Invalid(format!("workflow '{}': {e}", req.workflow)))?;
        if def.step(Role::Planner).is_some() {
            return Err(EngineError::Invalid("a comparison tries one task: pick a workflow without a planner step (implement-review)".into()));
        }
        if def.step(Role::Implementer).is_none() || def.step(Role::Reviewer).is_none() {
            return Err(EngineError::Invalid("a comparison needs a workflow with an implementer and a reviewer step".into()));
        }
        let n = req.workers.len();
        if !(MIN_CANDIDATES..=MAX_CANDIDATES).contains(&n) {
            return Err(EngineError::Invalid(format!("workers: {MIN_CANDIDATES} to {MAX_CANDIDATES}, not {n}")));
        }
        for (i, w) in req.workers.iter().enumerate() {
            if req.workers[..i].iter().any(|o| o.kind == w.kind && o.profile == w.profile && o.model.as_deref().map(str::trim) == w.model.as_deref().map(str::trim)) {
                return Err(EngineError::Invalid(format!("workers[{i}]: the same worker twice ({}) is not a comparison", w.word())));
            }
        }
        req.budget.check("budget").map_err(EngineError::Invalid)?;
        let goal = req.goal.trim().to_string();
        if goal.is_empty() || goal.chars().count() > MAX_GOAL_CHARS {
            return Err(EngineError::Invalid(format!("goal: 1 to {MAX_GOAL_CHARS} characters")));
        }
        let project = std::fs::canonicalize(req.project.trim()).ok().filter(|p| p.is_dir()).ok_or_else(|| EngineError::Invalid(format!("project: '{}' is not a folder", req.project)))?.to_string_lossy().to_string();
        if let Some(open) = self.comparisons_of(&project).into_iter().find(|c| self.comparison_state(c).is_open()) {
            return Err(EngineError::Conflict(format!("a comparison of this project is running ({}): stop it or wait for it", open.id)));
        }
        // Each candidate's definition is made and checked as a run's is: profiles, coders, the provider rule, a limit.
        let (profiles, agent) = (self.profiles.clone(), self.agent.clone());
        for (i, w) in req.workers.iter().enumerate() {
            let cd = candidate_definition(&def, w, &req.budget);
            let at = |e: String| EngineError::Invalid(format!("workers[{i}] ({}): {e}", w.word()));
            cd.check(&|kind, p| match kind {
                Kind::Subagent => profiles(p).is_some(),
                Kind::Coder => agent.coder_profile(p).is_some(),
            })
            .map_err(at)?;
            self.check_coders(&cd).map_err(|e| at(e.to_string()))?;
            self.check_rule_at_start(&cd, &project, None).map_err(|e| at(e.to_string()))?;
            if !has_limit(&cd) {
                return Err(EngineError::Invalid("a comparison needs a limit for each candidate in at least one unit (requests, tokens or minutes): a comparison cannot run away".into()));
            }
        }
        let p = project.clone();
        let info = tokio::task::spawn_blocking(move || crate::workflow::worktree::inspect(&p)).await.map_err(|e| EngineError::Failed(e.to_string()))?.map_err(|e| EngineError::Invalid(format!("a comparison works in worktrees: {e}")))?;
        let base = RunBase { branch: info.branch, sha: info.sha, dirty: info.dirty };
        // Check commands the owner has not approved for this project are asked once, before anything is made (section 22.3).
        let pending = self.pending_checks(&def, &project, req.attended)?;
        let candidates: Vec<Candidate> = shuffled(n)
            .into_iter()
            .enumerate()
            .map(|(label, i)| Candidate { label: LABELS[label].to_string(), worker: req.workers[i].clone(), run: None, state: CandidateState::Queued, reason: String::new() })
            .collect();
        let now = Utc::now();
        let c = Comparison {
            id: format!("cmp_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
            project,
            workflow: def.name.clone(),
            definition: def,
            title: title_of(&goal),
            goal,
            base,
            budget: req.budget,
            candidates,
            kept: None,
            awaiting_checks: !pending.is_empty(),
            pending_checks: pending,
            stopped: false,
            halted: false,
            reason: String::new(),
            started_by: crate::audit::remote::current(),
            created_at: now,
            updated_at: now,
        };
        self.save_comparison(&c).map_err(|e| EngineError::Failed(format!("the comparison cannot be saved: {e}")))?;
        let id = c.id.clone();
        if c.awaiting_checks {
            self.agent.emit(crate::protocol::AgentEvent::keyed_notice("warn", format!("Comparison \"{}\" needs you: approve its check commands for this project, they run after each round, as you, without a sandbox", cut(&c.title, 80)), format!("compare:{id}:checks")));
        } else {
            self.advance_comparison(&id).await;
        }
        // In the list first, asked then (behind.rs).
        if crate::audit::remote::is_out(&c.started_by) {
            let _ = self.stop_comparison_for(&id, crate::audit::remote::REVOKED).await;
            return Err(EngineError::Conflict(crate::audit::remote::REVOKED.into()));
        }
        self.comparison(&id).ok_or_else(|| EngineError::Failed("the comparison is gone".into()))
    }
}
