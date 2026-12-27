//! Starting a backtest (workflows.md section 32.3): everything that can be known is checked before anything is made.

use std::sync::Arc;

use chrono::Utc;

use super::super::budget::Limits;
use super::super::engine::{Engine, EngineError};
use super::record::{Backtest, BacktestState, Item, ItemState};
use super::Variant;
use crate::audit::remote;

/// What the owner asks for.
pub struct BacktestRequest {
    pub set: String,
    /// `None`: the latest.
    pub revision: Option<u32>,
    pub variant: Variant,
    /// Of each replay: at least one unit.
    pub budget: Limits,
    pub remove_worktrees: bool,
}

impl Engine {
    pub async fn start_backtest(self: &Arc<Self>, req: BacktestRequest) -> Result<Backtest, EngineError> {
        req.budget.check("budget").map_err(EngineError::Invalid)?;
        if req.budget.is_none() {
            return Err(EngineError::Invalid("a backtest needs a budget for each replay in at least one unit (requests, tokens or minutes)".into()));
        }
        req.variant.check().map_err(EngineError::Invalid)?;
        let revisions = self.evalsets.revisions(&req.set).map_err(EngineError::Failed)?;
        let rev = revisions.into_iter().rev().find(|r| req.revision.is_none_or(|n| r.revision == n)).ok_or_else(|| EngineError::NotFound(format!("no such revision of the evaluation set '{}'", req.set)))?;
        for model in [&req.variant.models.implementer, &req.variant.models.reviewer].into_iter().flatten() {
            self.agent.model_usable(model).map_err(|why| EngineError::Invalid(format!("the model {model} cannot be used now: {why}")))?;
        }
        // The variant has to fit every run of the revision: a role that is missing or a team's is refused now, not at its turn.
        for row in &rev.runs {
            if let Some(source) = self.get(&row.run) {
                self.replay_definition(&source, &req.variant).map_err(|why| EngineError::Invalid(format!("run {}: {why}", row.run)))?;
            }
        }
        let now = Utc::now();
        let mut b = Backtest {
            id: format!("bt_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
            set: rev.name,
            revision: rev.revision,
            variant: req.variant,
            budget: req.budget,
            remove_worktrees: req.remove_worktrees,
            state: BacktestState::Running,
            items: rev.runs.iter().map(|k| Item { source: k.run.clone(), replay: None, state: ItemState::Queued, why: String::new(), kept: Vec::new() }).collect(),
            disk: None,
            pending_checks: Vec::new(),
            reason: String::new(),
            started_by: remote::current(),
            created_at: now,
            updated_at: now,
        };
        {
            let _one = self.backtest_lock.lock().await;
            self.no_other_backtest()?;
            self.save_backtest(&mut b)?;
        }
        self.advance_backtest(&b.id).await;
        // In the list first, asked then (behind.rs).
        if remote::is_out(&b.started_by) {
            let _ = self.stop_backtest_for(&b.id, remote::REVOKED).await;
            return Err(EngineError::Conflict(remote::REVOKED.into()));
        }
        self.backtest(&b.id).ok_or_else(|| EngineError::Failed("the backtest is gone".into()))
    }
}
