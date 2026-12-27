//! Which model a run of the desk asked for and which one it really used (coders.md section 3.2, factory.md section 5.4). The used one
//! is what the tool reported and nothing else: a tool that reports none leaves it empty, it is never filled in from what was asked.

use kagent_core::workflow::definition::Role;
use serde::Serialize;

use super::store::{Entry, Phase};
use super::Desk;

/// One run's models, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRun {
    pub asked: Option<String>,
    pub used: Option<String>,
    /// Both are known and the one used is not the one asked for (an alias such as `sonnet` is part of the full name).
    pub differs: bool,
}

impl ModelRun {
    pub fn new(asked: Option<String>, used: Option<String>) -> Self {
        let differs = matches!((&asked, &used), (Some(a), Some(u)) if a != "default" && !u.to_ascii_lowercase().contains(&a.to_ascii_lowercase()));
        Self { asked, used, differs }
    }
}

impl Desk {
    /// The plan (or research) run of `key` ended: keep what it asked for and what it reported, before the end is handled.
    pub(super) async fn keep_model(&self, key: &str, run: &str) {
        let Ok(meta) = self.agent.store().meta(run).await else { return };
        let Some(coder) = meta.coder else { return };
        let _guard = self.lock.lock().await;
        let mut e = self.entry(key);
        if e.plan_run.as_deref() != Some(run) {
            return;
        }
        e.plan_model_asked = coder.model_asked;
        e.plan_model_used = coder.model_used;
        if let Err(err) = self.save(&mut e, None) {
            tracing::warn!(key, "the desk's state was not saved: {}", err.message());
        }
    }

    /// The models of the plan run that ended; none while a new round is made, and none for a ticket with no run.
    pub(super) fn plan_model(&self, e: &Entry) -> Option<ModelRun> {
        if e.plan_run.is_none() || e.phase == Phase::Planning {
            return None;
        }
        Some(ModelRun::new(e.plan_model_asked.clone(), e.plan_model_used.clone()))
    }

    /// The models of the build: the implementer's of the go's run, once a worker of it ended.
    pub(super) fn build_model(&self, e: &Entry) -> Option<ModelRun> {
        let run = self.engine.get()?.get(e.build_run.as_deref()?)?;
        let worker = run.tasks.iter().flat_map(|t| &t.workers).filter(|w| w.role == Role::Implementer.word() && w.ended_at.is_some()).next_back()?;
        let asked = run.definition.step(Role::Implementer).and_then(|s| s.model.clone());
        Some(ModelRun::new(asked, worker.model.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differs_only_when_both_are_known_and_the_used_one_is_not_the_asked_one() {
        let of = |a: Option<&str>, u: Option<&str>| ModelRun::new(a.map(str::to_string), u.map(str::to_string)).differs;
        assert!(!of(Some("sonnet"), Some("claude-sonnet-9-9")));
        assert!(!of(Some("claude-sonnet-9-9"), Some("claude-sonnet-9-9")));
        assert!(of(Some("fable"), Some("claude-opus-9-9")), "a replaced model is marked");
        assert!(!of(Some("fable"), None), "not reported is not a difference");
        assert!(!of(None, Some("claude-opus-9-9")));
        assert!(!of(Some("default"), Some("claude-opus-9-9")));
    }
}
