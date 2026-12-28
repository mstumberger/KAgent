//! Who may join a set (workflows.md section 32.2): a final run with pins that verify, a recorded base commit and a recorded plan. And the
//! owner's two ways of making a revision.

use super::{Revision, SetRun, MAX_NOTE, MAX_RUNS};
use crate::workflow::definition::{valid_name, Role};
use crate::workflow::engine::{Engine, EngineError};
use crate::workflow::model::Run;
use crate::workflow::gitrun::is_commit_id;
use crate::workflow::pins::{hash_of, Signed};

impl Engine {
    /// The row a set keeps of `run`, or everything that is missing, named.
    pub fn can_join(&self, id: &str) -> Result<SetRun, EngineError> {
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let mut missing = Vec::new();
        if !run.state.is_final() {
            missing.push(format!("it is {}: only a run that ended joins", run.state.word()));
        }
        match &run.pins {
            None => missing.push("it has no recorded pins".to_string()),
            Some(_) => {
                if let Err(why) = self.record_verifies(&run) {
                    missing.push(format!("its pins do not verify: {why}"));
                }
            }
        }
        match &run.base {
            None => missing.push("it has no recorded base commit (it did not work in worktrees)".to_string()),
            Some(base) if !is_commit_id(&base.sha) => missing.push("its recorded base is not a commit id".to_string()),
            Some(_) => {}
        }
        let mut plan = None;
        if !self.plan_recorded(&run) {
            missing.push("its plan file is missing".to_string());
        } else {
            match self.recorded_plan(&run) {
                Ok(p) => plan = Some(p),
                Err(why) => missing.push(why),
            }
        }
        match (&run.base, plan, missing.is_empty()) {
            (Some(base), Some(plan), true) => Ok(SetRun { run: run.id.clone(), workflow: run.workflow.clone(), base: base.sha.clone(), definition_hash: hash_of(&run.definition), goal_hash: hash_of(&run.goal), plan_hash: hash_of(&plan), protected_hash: hash_of(&run.protected) }),
            _ => Err(EngineError::Invalid(format!("run {id} cannot join a set: {}", missing.join("; ")))),
        }
    }

    /// May the run's record be deleted or trimmed (workflows.md section 32.2)? The ONE test every delete or trim of a run's folder calls.
    /// A run in any revision of any set may not, and neither may any run while a set cannot be read.
    pub fn deletable(&self, run: &str) -> Result<(), EngineError> {
        match self.evalsets.holds(run) {
            Ok(None) => Ok(()),
            Ok(Some(set)) => Err(EngineError::Conflict(format!("run {run} is in the evaluation set {set}: its record is kept"))),
            Err(why) => Err(EngineError::Failed(format!("run {run} is kept: {why}"))),
        }
    }

    /// The run's pins are the daemon's and match its definition (section 28.5).
    pub(crate) fn record_verifies(&self, run: &Run) -> Result<(), String> {
        let pins = run.pins.as_ref().ok_or("it has no recorded pins")?;
        pins.verify(self.pin_key().as_deref(), &Signed { id: &run.id, workflow: &run.workflow, project: &run.project, goal: &run.goal })?;
        match pins.unusable(&run.definition) {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    /// A planner writes the plan file; without a planner the plan is the one task of the goal, held by the run itself.
    pub(crate) fn plan_recorded(&self, run: &Run) -> bool {
        if run.definition.step(Role::Planner).is_some() {
            self.store.run_dir(&run.id).join("plan.json").is_file()
        } else {
            !run.tasks.is_empty()
        }
    }

    /// A new set: revision 1 with the runs of `add`.
    pub fn create_set(&self, name: &str, add: &[String], note: &str) -> Result<Revision, EngineError> {
        let _sets = self.sets_lock.lock().unwrap();
        if !valid_name(name) {
            return Err(EngineError::Invalid("name: lower case letters, digits and hyphens, at most 64, starting with a letter or digit".into()));
        }
        if self.evalsets.latest(name).map_err(EngineError::Failed)?.is_some() {
            return Err(EngineError::Conflict(format!("the set {name} exists already: add a revision to it")));
        }
        self.next_revision(name, None, add, &[], note)
    }

    /// The next revision of a set: the latest one's runs without `remove`, then `add`.
    pub fn revise_set(&self, name: &str, add: &[String], remove: &[String], note: &str) -> Result<Revision, EngineError> {
        // Not beside a delete: a revision written into a set that is going would bring it back.
        let _sets = self.sets_lock.lock().unwrap();
        let last = self.evalsets.latest(name).map_err(EngineError::Failed)?.ok_or_else(|| EngineError::NotFound(format!("no evaluation set '{name}'")))?;
        self.next_revision(name, Some(last), add, remove, note)
    }

    /// Delete a set with all its revisions (the owner's click alone). Its runs are free again; the backtests of it keep what they hold and
    /// say that their set is gone. Refused while one of them is open.
    pub async fn delete_set(&self, name: &str) -> Result<(), EngineError> {
        // No backtest starts meanwhile.
        let _one = self.backtest_lock.lock().await;
        let _sets = self.sets_lock.lock().unwrap();
        if !self.evalsets.exists(name) {
            return Err(EngineError::NotFound(format!("no evaluation set '{name}'")));
        }
        let of_set: Vec<_> = self.list_backtests().into_iter().filter(|b| b.set == name).collect();
        if let Some(b) = of_set.iter().find(|b| b.state.is_open()) {
            return Err(EngineError::Conflict(format!("a backtest of the set {name} is open ({}): stop it or wait for it", b.id)));
        }
        for mut b in of_set.into_iter().filter(|b| !b.set_deleted) {
            b.set_deleted = true;
            self.save_backtest(&mut b)?;
        }
        self.evalsets.delete(name).map_err(|e| EngineError::Failed(format!("the set cannot be deleted: {e}")))
    }

    fn next_revision(&self, name: &str, last: Option<Revision>, add: &[String], remove: &[String], note: &str) -> Result<Revision, EngineError> {
        let note = note.trim();
        if note.chars().count() > MAX_NOTE {
            return Err(EngineError::Invalid(format!("note: at most {MAX_NOTE} characters")));
        }
        if add.is_empty() && remove.is_empty() {
            return Err(EngineError::Invalid("nothing to change: name a run to add or to remove".into()));
        }
        let revision = last.as_ref().map_or(0, |r| r.revision) + 1;
        let mut runs = last.map(|r| r.runs).unwrap_or_default();
        for id in remove {
            let at = runs.iter().position(|k| &k.run == id).ok_or_else(|| EngineError::Invalid(format!("run {id} is not in the set {name}")))?;
            runs.remove(at);
        }
        for id in add {
            if runs.iter().any(|k| &k.run == id) {
                return Err(EngineError::Invalid(format!("run {id} is in the set {name} already")));
            }
            runs.push(self.can_join(id)?);
        }
        if runs.is_empty() || runs.len() > MAX_RUNS {
            return Err(EngineError::Invalid(format!("a set holds 1 to {MAX_RUNS} runs, not {}", runs.len())));
        }
        let rev = Revision { name: name.into(), revision, created_at: self.now(), note: note.into(), runs };
        self.evalsets.write(&rev).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => EngineError::Conflict(format!("revision {revision} of {name} was made a moment ago: look again")),
            _ => EngineError::Failed(format!("the revision cannot be saved: {e}")),
        })?;
        Ok(rev)
    }
}
