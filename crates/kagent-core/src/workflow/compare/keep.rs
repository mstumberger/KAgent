//! Keep and clean up (workflows.md section 22.6): a label and a button. Nothing here merges, pushes or deletes a branch.

use std::sync::Arc;

use chrono::Utc;

use super::Comparison;
use crate::workflow::engine::{Engine, EngineError};
use crate::workflow::isolate::CleanupRow;

impl Engine {
    /// Mark a candidate kept, or clear the mark: a label and nothing else (section 22.6). No ref, worktree or file is touched.
    pub fn keep_candidate(&self, id: &str, label: Option<&str>) -> Result<Comparison, EngineError> {
        let c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        if let Some(l) = label {
            if c.candidate(l).is_none_or(|k| k.run.is_none()) {
                return Err(EngineError::Invalid(format!("label: no candidate '{l}' with a run to keep")));
            }
        }
        let mut c = c;
        c.kept = label.map(str::to_string);
        c.updated_at = Utc::now();
        self.save_comparison(&c).map_err(|e| EngineError::Failed(format!("the comparison cannot be saved: {e}")))?;
        self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))
    }

    /// The owner's button: remove the worktrees of the candidates that are not the kept one (all, when none is kept) by the rules of
    /// section 13.7. No branch is deleted.
    pub async fn cleanup_comparison(self: &Arc<Self>, id: &str) -> Result<Vec<(String, Vec<CleanupRow>)>, EngineError> {
        let c = self.comparison(id).ok_or_else(|| EngineError::NotFound(format!("no comparison '{id}'")))?;
        let mut out = Vec::new();
        for k in c.candidates.iter().filter(|k| c.kept.as_deref() != Some(k.label.as_str())) {
            if let Some(run) = &k.run {
                out.push((k.label.clone(), self.cleanup_worktrees(run).await?));
            }
        }
        Ok(out)
    }
}
