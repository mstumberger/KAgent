//! A provider rule per project in a run (workflows.md section 21, routes.md section 12.7): which workers the project's rule refuses, at
//! the start of a run, at the plan gate, at "Continue with another model", and in the report. The requests themselves are checked in
//! the provider layer, and each worker again when it starts (`start_child`, `start_coder`).

use serde_json::{json, Value};

use super::class::TaskClass;
use super::definition::{Definition, Kind, Role, WorkerRef};
use super::engine::{Engine, EngineError};
use super::model::Run;
use super::pins::Pins;

/// A worker the rule refuses: for which task (empty: the run), in which role, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub task: String,
    pub role: Role,
    pub worker: String,
    pub why: String,
}

impl Engine {
    /// Why `worker` with `model` (the task's or the step's; none: the profile's, else the chat model) may not work in `project`. The
    /// profile's model is the one the run recorded (`pins`): that is the model the worker will really run with.
    pub(super) fn worker_refusal(&self, project: &str, worker: &WorkerRef, model: Option<&str>, pins: Option<&Pins>) -> Option<String> {
        match worker.kind {
            Kind::Coder => self.agent.rule_refuses_coder(project, &worker.profile),
            Kind::Subagent => {
                let today = (self.profiles)(&worker.profile).map(|p| p.model).unwrap_or_default();
                let profile = pins.map_or(today.clone(), |p| p.model_of_subagent(&worker.profile, &today));
                let model = model.map(str::trim).filter(|m| !m.is_empty()).unwrap_or(profile.trim());
                self.agent.rule_refuses_model(Some(project), model)
            }
        }
    }

    /// The workers that run whatever the plan says: the planner, the reviewer, the implementer of the default class.
    pub fn refused_at_start(&self, def: &Definition, project: &str) -> Vec<Refused> {
        self.refused_at_start_pinned(def, project, None)
    }

    fn refused_at_start_pinned(&self, def: &Definition, project: &str, pins: Option<&Pins>) -> Vec<Refused> {
        let mut out = Vec::new();
        // Every worker node of a flow runs, each as it is drawn.
        if def.per_node {
            for s in &def.steps {
                let Some(worker) = &s.worker else { continue };
                if let Some(why) = self.worker_refusal(project, worker, s.model.as_deref(), pins) {
                    out.push(Refused { task: s.id.clone(), role: s.role, worker: worker.profile.clone(), why });
                }
            }
            return out;
        }
        for role in [Role::Planner, Role::Reviewer, Role::Implementer] {
            let picked = match role {
                Role::Implementer => def.implementer_for(TaskClass::Routine).map(|(w, m)| (w.clone(), m.map(str::to_string))),
                _ => def.step(role).and_then(|s| s.worker.clone().map(|w| (w, s.model.clone()))),
            };
            if let Some((worker, model)) = picked {
                if let Some(why) = self.worker_refusal(project, &worker, model.as_deref(), pins) {
                    out.push(Refused { task: String::new(), role, worker: worker.profile.clone(), why });
                }
            }
        }
        out
    }

    /// Refuse a start whose fixed workers the project's rule refuses.
    pub(super) fn check_rule_at_start(&self, def: &Definition, project: &str, pins: Option<&Pins>) -> Result<(), EngineError> {
        match self.refused_at_start_pinned(def, project, pins).first() {
            Some(r) => Err(EngineError::Invalid(format!("the {} ({}): {}", r.role.word(), r.worker, r.why))),
            None => Ok(()),
        }
    }

    /// Each task's implementer (of its class) and reviewer, with the models the owner picked for the task.
    pub fn refused_workers(&self, run: &Run) -> Vec<Refused> {
        let mut out = Vec::new();
        for t in &run.tasks {
            for role in [Role::Implementer, Role::Reviewer] {
                let picked = match role {
                    Role::Implementer => run.definition.worker_for(t).map(|(w, m)| (w.clone(), m.map(str::to_string))),
                    _ => run.definition.step(role).and_then(|s| s.worker.clone().map(|w| (w, s.model.clone()))),
                };
                let Some((worker, step_model)) = picked else { continue };
                let model = t.models.get(role.word()).cloned().or(step_model);
                if let Some(why) = self.worker_refusal(&run.project, &worker, model.as_deref(), run.pins.as_ref()) {
                    out.push(Refused { task: t.id.clone(), role, worker: worker.profile.clone(), why });
                }
            }
        }
        out
    }

    /// The plan gate: approval is refused while a task's worker is refused by the project's rule.
    pub(super) fn check_rule_at_gate(&self, run: &Run) -> Result<(), EngineError> {
        let refused = self.refused_workers(run);
        if refused.is_empty() {
            return Ok(());
        }
        let lines: Vec<String> = refused.iter().map(|r| format!("{} {} ({}): {}", r.task, r.role.word(), r.worker, r.why)).collect();
        Err(EngineError::Conflict(format!("the project's provider rule refuses a worker of this plan; change the task's class, the plan or the rule: {}", lines.join("; "))))
    }

    /// "Continue with another model" (17.6): a model the rule refuses is not a way on.
    pub(super) fn check_rule_for_model(&self, run: &Run, model: &str) -> Result<(), EngineError> {
        match self.agent.rule_refuses_model(Some(&run.project), model) {
            Some(why) => Err(EngineError::Invalid(why)),
            None => Ok(()),
        }
    }

    /// `providerRule` of the run's view: the rule in words and the refused workers; null without a rule that restricts.
    pub fn rule_view(&self, run: &Run) -> Value {
        let Some(text) = self.agent.rule_of(&run.project) else { return Value::Null };
        let mut refused: Vec<Value> = Vec::new();
        if run.state.is_active() {
            if run.tasks.is_empty() {
                refused.extend(self.refused_at_start(&run.definition, &run.project).into_iter().filter(|r| r.role == Role::Planner).map(row));
            }
            refused.extend(self.refused_workers(run).into_iter().map(row));
        }
        json!({"text": text, "refused": refused})
    }

    /// The report's lines (routes.md section 12.7): the rule, and the tasks whose worker it refused.
    pub(super) fn rule_lines(&self, run: &Run) -> String {
        let Some(text) = self.agent.rule_of(&run.project) else { return String::new() };
        let mut out = format!("\nProvider rule: {text}; every request of this run went through it (a request it refuses is not sent).\n");
        for t in run.tasks.iter().filter(|t| t.error.contains("not sent: ") || t.error.contains("not started: ")) {
            out.push_str(&format!("- refused by the rule: {}: {}\n", t.id, crate::agent::children::cut(&t.error, 300)));
        }
        out
    }
}

fn row(r: Refused) -> Value {
    json!({"task": r.task, "role": r.role.word(), "worker": r.worker, "why": r.why})
}
