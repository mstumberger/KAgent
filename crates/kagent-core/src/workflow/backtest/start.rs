//! A replay of one run (workflows.md section 32.4): the recorded definition with the variant, the recorded pins, plan, base commit and
//! protections, started on the engine's ordinary start path.

use std::sync::Arc;

use super::super::budget::Limits;
use super::super::definition::{Definition, Kind, Role};
use super::super::engine::{Engine, EngineError, StartRequest};
use super::super::evalset::SetRun;
use super::super::model::{PlanDoc, Run, RunBase, Task};
use super::super::pins::hash_of;
use super::super::rerun::Pinned;
use super::super::protect::patterns;
use super::super::team::{self, TaskTeam};
use super::super::writeset::pattern_problem;
use super::super::{worktree, writeset_check};
use super::{BacktestTag, Variant};

/// A source that passed [`Engine::checked_source`].
pub(super) struct Source {
    pub run: Run,
    pub base: RunBase,
    pub plan: PlanDoc,
}

/// The one sentence for a recorded commit that is not there.
pub(in crate::workflow) fn gone_base(sha: &str) -> String {
    format!("the recorded base commit {sha} is not in the repository any more: it is not replayed from another one")
}

/// What the start path takes for a replay: no planner runs, the run starts at this commit with this plan.
pub(in crate::workflow) struct Replay {
    pub base: RunBase,
    pub plan: PlanDoc,
    pub tag: BacktestTag,
}

/// What a planner's plan passes before it is taken, for the loaded one and for the run's protected paths.
fn plan_checks(run: &Run, plan: &mut PlanDoc) -> Result<(), String> {
    writeset_check::plan_problems(&run.definition, plan)?;
    team::plan_problems(&run.definition, plan)?;
    let protected = patterns(&run.protected);
    let written = plan.tasks.iter().flat_map(|t| t.may_change.iter().flatten());
    written.chain(&protected).find_map(|p| pattern_problem(p)).map_or(Ok(()), Err)
}

/// The task as the plan had it: what was planned and nothing of what happened.
fn planned(t: &Task) -> Task {
    Task {
        description: t.description.clone(),
        done_when: t.done_when.clone(),
        depends_on: t.depends_on.clone(),
        files: t.files.clone(),
        ticket: t.ticket.clone(),
        class: t.class,
        class_note: t.class_note.clone(),
        class_by: t.class_by,
        // There is no plan gate: the classes are fixed.
        class_fixed: true,
        may_change: t.may_change.clone(),
        actions: t.actions.clone(),
        team: t.team.as_ref().map(|x| TaskTeam { assignee: x.assignee.clone(), by: x.by, ..Default::default() }),
        ..Task::new(&t.id, &t.title)
    }
}

impl Engine {
    /// The plan of a run as it was approved: the plan file of a planner, else the run's one task.
    pub(in crate::workflow) fn recorded_plan(&self, run: &Run) -> Result<PlanDoc, String> {
        let plan = if run.definition.step(Role::Planner).is_some() {
            self.store.load_plan(&run.id).map_err(|e| format!("the plan file of run {} cannot be read: {e}", run.id))?
        } else {
            PlanDoc { summary: run.plan_summary.clone(), tasks: run.tasks.clone() }
        };
        if plan.tasks.is_empty() {
            return Err(format!("the recorded plan of run {} has no task", run.id));
        }
        Ok(PlanDoc { summary: plan.summary, tasks: plan.tasks.iter().map(planned).collect() })
    }

    /// The definition a replay of `source` runs with `variant` (before its budget).
    pub(in crate::workflow) fn replay_definition(&self, source: &Run, variant: &Variant) -> Result<Definition, String> {
        variant.apply(&source.definition, &|kind, name| match kind {
            Kind::Subagent => (self.profiles)(name).is_some(),
            Kind::Coder => self.agent.coder_profile(name).is_some(),
        })
    }

    /// Everything a replay takes from its source, checked (workflows.md section 32.4): asked before the disk is read and before a card is
    /// shown, and again by the start.
    pub(super) async fn checked_source(&self, row: &SetRun) -> Result<Source, EngineError> {
        let run = self.get(&row.run).ok_or_else(|| EngineError::NotFound(format!("the run {} is gone", row.run)))?;
        let invalid = EngineError::Invalid;
        if !std::path::Path::new(&run.project).is_dir() {
            return Err(invalid(format!("the project folder {} no longer exists", run.project)));
        }
        self.record_verifies(&run).map_err(|why| invalid(format!("the record of run {} cannot be trusted: {why}", run.id)))?;
        let base = run.base.clone().ok_or_else(|| invalid(format!("run {} has no recorded base commit", run.id)))?;
        if base.sha != row.base || hash_of(&run.definition) != row.definition_hash || hash_of(&run.goal) != row.goal_hash {
            return Err(invalid(format!("the record of run {} changed since it joined the set", run.id)));
        }
        if row.plan_hash.is_empty() || row.protected_hash.is_empty() {
            return Err(invalid(format!("run {} joined the set before sets recorded its plan and protections: remove it from the set and add it again", run.id)));
        }
        let mut plan = self.recorded_plan(&run).map_err(invalid)?;
        if hash_of(&plan) != row.plan_hash || hash_of(&run.protected) != row.protected_hash {
            return Err(invalid(format!("the record of run {} changed since it joined the set", run.id)));
        }
        plan_checks(&run, &mut plan).map_err(|why| invalid(format!("the recorded plan of run {} does not pass the checks of a plan: {why}", run.id)))?;
        let (project, sha) = (run.project.clone(), base.sha.clone());
        if !tokio::task::spawn_blocking(move || worktree::has_commit(&project, &sha)).await.map_err(|e| EngineError::Failed(e.to_string()))? {
            return Err(invalid(gone_base(&base.sha)));
        }
        Ok(Source { run, base, plan })
    }

    /// Start the replay of the set's row `row` for the backtest `id`. A refusal starts nothing; a `Conflict` means no slot is free now.
    pub async fn replay(self: &Arc<Self>, row: &SetRun, variant: &Variant, budget: &Limits, id: &str, attended: bool) -> Result<Run, EngineError> {
        let Source { run: source, base, plan } = self.checked_source(row).await?;
        let invalid = EngineError::Invalid;
        let mut definition = self.replay_definition(&source, variant).map_err(invalid)?;
        definition.budget.run = budget.or(definition.budget.run);
        let recorded = source.pins.as_ref().ok_or_else(|| invalid(format!("run {} has no recorded pins", source.id)))?;
        let pins = variant.pins(&definition, recorded, self.make_pins(&definition));
        self.replay_usable(&definition, &pins)?;
        let req = StartRequest { workflow: source.workflow.clone(), project: source.project.clone(), goal: source.goal.clone(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended, desk: false, trigger: None, event: source.event.clone() };
        let pinned = Pinned { definition, pins, protected: source.protected.clone() };
        let replay = Replay { base, plan, tag: BacktestTag { id: id.to_string(), source: source.id.clone() } };
        self.start_inner_on(req, None, None, Some(pinned), None, super::super::engine::Extra::Replay(Box::new(replay))).await
    }
}
