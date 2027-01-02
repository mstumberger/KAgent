//! "Re-run with the same pins" (workflows.md section 28): the pins of a run are written when it starts, and a new run can be started from
//! them. It is the owner's act (the route is his), it goes through every check a new run goes through (the project's provider rule, the
//! check commands' approval, the limit of active runs), and it takes nothing from the old run but what was recorded: not its approvals, its
//! plan, its tickets, its conversation or its schedule.

use std::sync::Arc;

use super::definition::{Definition, Kind, Role};
use super::engine::{Engine, EngineError, StartRequest};
use super::model::Run;
use super::pins::{hash_of, models_of, workers_of, PinnedProfile, Pins, Signed, PINS_VERSION};

/// What a run that is started from pins takes from the old one.
pub(super) struct Pinned {
    pub definition: Definition,
    pub pins: Pins,
    /// The protections the old run ended with (section 31.1): the new run never has fewer.
    pub protected: Vec<super::protect::Protected>,
}

fn gone_profile(name: &str) -> EngineError {
    EngineError::Invalid(format!("the profile '{name}' no longer exists: nothing is started with another one"))
}

fn gone_model(model: &str, who: &str, why: &str) -> EngineError {
    EngineError::Invalid(format!("the model {model} ({who}) cannot be used now: {why}. Nothing is started with another model"))
}

impl Engine {
    /// The key that signs the pins of the runs (`<config>/runs.secret`, a secret no tool can read): without one the runs are not signed and
    /// none can be re-run.
    pub fn set_pin_key(&self, key: Vec<u8>) {
        *self.pin_key.lock().unwrap() = Some(key);
    }

    pub(super) fn pin_key(&self) -> Option<Vec<u8>> {
        self.pin_key.lock().unwrap().clone()
    }

    /// The pins, signed for the run they are written into.
    pub(super) fn signed_pins(&self, mut pins: Pins, run: &Signed) -> Pins {
        pins.mac = String::new();
        if let Some(key) = self.pin_key() {
            pins.sign(&key, run);
        }
        pins
    }

    /// The pins of a definition as it is now: the profiles its workers resolve to, the models, the hashes.
    pub(super) fn make_pins(&self, def: &Definition) -> Pins {
        let mut profiles: Vec<PinnedProfile> = Vec::new();
        let mut workers = workers_of(def);
        // A team member reviews with the built-in reviewer, or with the plan profile of its program (workflows.md section 26.4).
        for m in &def.team {
            if let Ok((w, _)) = self.review_worker(m) {
                if !workers.contains(&w) {
                    workers.push(w);
                }
            }
        }
        for w in &workers {
            profiles.push(match w.kind {
                Kind::Subagent => PinnedProfile::of_subagent(&w.profile, (self.profiles)(&w.profile).as_ref()),
                Kind::Coder => PinnedProfile::of_coder(&w.profile, self.agent.coder_profile(&w.profile).as_ref()),
            });
        }
        let models = models_of(def, &|w| match w.kind {
            Kind::Subagent => (self.profiles)(&w.profile).map(|p| p.model).unwrap_or_default(),
            Kind::Coder => self.agent.coder_profile(&w.profile).map(|p| p.model).unwrap_or_default(),
        });
        Pins {
            version: PINS_VERSION,
            engine: env!("CARGO_PKG_VERSION").to_string(),
            definition_hash: hash_of(def),
            checks_hash: hash_of(&def.checks),
            profiles,
            models,
            rerun_of: None,
            mac: String::new(),
        }
    }

    /// What a re-run of `old` would need and no longer finds today: the first thing that is missing, named. `None`: nothing is missing.
    pub fn pins_missing(&self, old: &Run) -> Result<(), EngineError> {
        super::flow::not_for_a_flow(old, "start the flow again instead of re-running it from its pins")?;
        let Some(pins) = &old.pins else {
            return Err(EngineError::Invalid(format!("run {} has no recorded pins (it was made before runs recorded them): it cannot be re-run with the same pins", old.id)));
        };
        let key = self.pin_key();
        if let Err(why) = pins.verify(key.as_deref(), &Signed { id: &old.id, workflow: &old.workflow, project: &old.project, goal: &old.goal }) {
            return Err(EngineError::Invalid(format!("run {} cannot be re-run with the same pins: {why}", old.id)));
        }
        if let Some(why) = pins.unusable(&old.definition) {
            return Err(EngineError::Invalid(format!("run {} cannot be re-run with the same pins: {why}", old.id)));
        }
        if !std::path::Path::new(&old.project).is_dir() {
            return Err(EngineError::Invalid(format!("the project folder {} no longer exists: nothing is started in another one", old.project)));
        }
        self.pins_usable(pins)
    }

    /// Every profile of the pins exists and every model of them can be used now.
    pub(super) fn pins_usable(&self, pins: &Pins) -> Result<(), EngineError> {
        for p in &pins.profiles {
            let found = match p.kind {
                Kind::Subagent => (self.profiles)(&p.name).is_some(),
                Kind::Coder => self.agent.coder_profile(&p.name).is_some(),
            };
            if !found {
                return Err(gone_profile(&p.name));
            }
        }
        for (who, model) in pins.model_refs() {
            self.agent.model_usable(&model).map_err(|why| gone_model(&model, &who, &why))?;
        }
        Ok(())
    }

    /// What a replay needs today (section 32.4): the profile and the effective model of every worker it can start, which is the
    /// implementer's (routine and hard), the reviewer's and the team members'. The planner does not run.
    pub(super) fn replay_usable(&self, def: &Definition, pins: &Pins) -> Result<(), EngineError> {
        let steps = def.steps.iter().filter(|s| matches!(s.role, Role::Implementer | Role::Reviewer));
        let of_steps = steps.flat_map(|s| {
            let routine = s.worker.iter().map(move |w| (s.role.word().to_string(), w, &s.model));
            routine.chain(s.hard.iter().map(move |h| (format!("{} (hard)", s.role.word()), &h.worker, &h.model)))
        });
        for (who, worker, own) in of_steps.chain(def.team.iter().map(|m| (m.name.clone(), &m.worker, &m.model))) {
            let today = match worker.kind {
                Kind::Subagent => (self.profiles)(&worker.profile).map(|p| p.model),
                Kind::Coder => self.agent.coder_profile(&worker.profile).map(|p| p.model),
            };
            let today = today.ok_or_else(|| gone_profile(&worker.profile))?;
            let pinned = pins.profile(worker.kind, &worker.profile).map(|p| p.model.clone());
            let model = own.clone().filter(|m| !m.trim().is_empty()).or(pinned).unwrap_or(today);
            if !model.trim().is_empty() {
                self.agent.model_usable(&model).map_err(|why| gone_model(&model, &who, &why))?;
            }
        }
        Ok(())
    }

    /// Start a new run of `id` from its recorded pins. The goal and the project are the old run's; the ticket, the conversation and the
    /// schedule are not (a re-run starts from nothing the old run was allowed). `attended` as for any start: the owner is at the board.
    pub async fn rerun(self: &Arc<Self>, id: &str, attended: bool) -> Result<Run, EngineError> {
        let old = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        self.pins_missing(&old)?;
        let mut pins = old.pins.clone().ok_or_else(|| EngineError::Invalid("no pins".into()))?;
        pins.rerun_of = Some(old.id.clone());
        let req = StartRequest { workflow: old.workflow.clone(), project: old.project.clone(), goal: old.goal.clone(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended, desk: false, trigger: None, event: old.event.clone() };
        self.start_inner_on(req, None, None, Some(Pinned { definition: old.definition.clone(), pins, protected: old.protected.clone() }), None, super::engine::Extra::None).await
    }

    /// The profile of a run's subagent worker: today's, with the prompt and the model the run recorded (workflows.md section 28). `None`: the
    /// profile is gone today, and nothing is started with a recorded copy of it.
    pub(super) fn profile_for_run(&self, run: &Run, name: &str) -> Option<crate::agent::children::Profile> {
        let today = (self.profiles)(name)?;
        Some(match &run.pins {
            Some(pins) => pins.subagent_today(today),
            None => today,
        })
    }
}
