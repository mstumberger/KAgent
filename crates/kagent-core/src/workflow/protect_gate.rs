//! What happens to a round that changed a protected path (workflows.md section 31.3, security work): the gate before anything is committed
//! or checked, and the refusal, whoever found the change. Every way a round is accepted goes through `protect_look` (`protect_run.rs`).

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::engine::{Engine, EngineError};
use super::model::{Finding, Round, Run, Task, TaskState, Verdict};
use super::protect;
use super::protect_run::not_read;
use super::worker::Stop;

/// Findings and records of one round at most; the rest is counted.
const MAX_NAMED: usize = 50;
/// Paths in one sentence at most.
const MAX_SAID: usize = 10;

/// The protected paths that differ from the base, each with what is there now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Touched(pub BTreeMap<String, String>);

impl Touched {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What an Accept that was refused for these changes is known by: another change makes another one.
    fn mark(&self) -> String {
        format!("{:x}", Sha256::digest(serde_json::to_string(&self.0).unwrap_or_default()))
    }

    /// The first paths and how many more, for a sentence.
    fn listed(&self) -> String {
        let names = self.names();
        let more = names.len().saturating_sub(MAX_SAID);
        let first = names.into_iter().take(MAX_SAID).collect::<Vec<_>>().join(", ");
        if more > 0 { format!("{first} and {more} more (all are on the run's page)") } else { first }
    }

    /// The end of a notice about a round that goes to the owner for another reason.
    pub fn also(&self) -> String {
        if self.is_empty() { String::new() } else { format!("; it also changed what you protect: {}", self.listed()) }
    }

    /// The paths as a line of data shows them.
    fn names(&self) -> Vec<String> {
        self.0.keys().map(|p| super::conflict::shown(p)).collect()
    }
}

impl Engine {
    /// The look before anything is committed or checked: `true` when the round is not accepted (a protected path changed, or its worker is
    /// blocked by one) and the task went on to its next state.
    pub(super) async fn protect_gate(&self, run: &Run, task: &Task, round: u32, report: &str, cancel: &CancellationToken) -> Result<bool, Stop> {
        let touched = self.protect_look(&run.id, &task.id).await.map_err(not_read)?;
        if !touched.is_empty() {
            self.refuse_protected(run, task, Round::new(round, report.to_string()), &touched, "", cancel)?;
            return Ok(true);
        }
        let now = self.get(&run.id).and_then(|r| r.task(&task.id).cloned()).ok_or(Stop::Interrupted)?;
        let refused = now.write_refusals.iter().any(|w| w.how == "protect" && w.round == round);
        let Some(line) = protect::blocked_line(report).filter(|_| refused) else { return Ok(false) };
        self.end_round(run, task, Round::new(round, report.to_string()), true, cancel)?;
        self.needs_owner(&run.id, &format!("task {}: its worker reports it is blocked by a protected path: {line}", task.id));
        Ok(true)
    }

    /// The findings of a round that is not accepted for another reason and changed protected paths as well (recorded too), and whether that
    /// is the task's second such round.
    pub(super) fn protect_beside(&self, run: &Run, task: &Task, touched: &Touched) -> (Vec<Finding>, bool) {
        let again = !touched.is_empty() && self.changed_before(run, task);
        (self.protect_findings(run, task, &touched.names(), ""), again)
    }

    fn changed_before(&self, run: &Run, task: &Task) -> bool {
        self.get(&run.id).and_then(|r| r.task(&task.id).map(|t| t.write_refusals.iter().any(|w| w.how == "protect_diff"))).unwrap_or(false)
    }

    /// The owner's Accept looks again, whatever brought the task to them. Changes that were not named to the owner refuse it with their
    /// names; the next Accept takes exactly those. What is accepted is returned.
    pub(super) async fn protect_accept(&self, id: &str, task_id: &str) -> Result<Touched, EngineError> {
        let (touched, mark, why) = match self.protect_look(id, task_id).await {
            Ok(t) if t.is_empty() => return Ok(t),
            Ok(t) => {
                let why = format!("it changed what you protect: {}", t.listed());
                (t.clone(), t.mark(), why)
            }
            Err(e) => (Touched::default(), format!("unread: {e}"), format!("its protected paths could not be checked: {}", super::attempts::clean(&e))),
        };
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let task = run.task(task_id).ok_or_else(|| EngineError::NotFound(format!("no task '{task_id}' in this run")))?;
        if task.protect_named.as_ref() == Some(&mark) {
            return Ok(touched);
        }
        self.protect_findings(&run, task, &touched.names(), " (found at the owner's Accept)");
        self.modify(id, |r| {
            if let Some(t) = r.task_mut(task_id) {
                t.protect_named = Some(mark);
            }
        })?;
        self.needs_owner(id, &format!("task {task_id} is not accepted yet, {why}. Accept again to take it like this, or ask for one more round"));
        Err(EngineError::Conflict(format!("task {task_id}: {why}. Nothing was accepted. Accept again to take it like this, or ask for one more round")))
    }

    /// Record each path, and make its finding. `found`: where it was found when that was not the folder after the worker's turn.
    fn protect_findings(&self, run: &Run, task: &Task, names: &[String], found: &str) -> Vec<Finding> {
        let more = names.len().saturating_sub(MAX_NAMED);
        let mut findings: Vec<Finding> = names.iter().take(MAX_NAMED).map(|p| Finding::engine(p.clone(), 0, format!("{p} is protected: undo your change to it{found}"), "the owner protects it for this run; put it back exactly as it was, and say in your report what you would have changed".into())).collect();
        if let Some(last) = findings.last_mut().filter(|_| more > 0) {
            last.what.push_str(&format!(" (and to {more} more protected paths)"));
        }
        for p in names.iter().take(MAX_NAMED) {
            self.record_refusal(&run.id, &task.id, "protect_diff", "", p, &format!("{p} is protected and was changed{found}: the round was not accepted"));
        }
        findings
    }

    /// A round (`record`: what is known of it) that changed protected paths: a finding for each, sent back once; the second time the owner
    /// decides.
    pub(super) fn refuse_protected(&self, run: &Run, task: &Task, record: Round, touched: &Touched, found: &str, cancel: &CancellationToken) -> Result<(), Stop> {
        // Read before this round's own records are added.
        let again = self.changed_before(run, task);
        let names = touched.names();
        let mut findings = self.protect_findings(run, task, &names, found);
        super::findings::assign_ids(task, &mut findings);
        let last = record.round >= run.definition.max_rounds() + task.extra_rounds;
        self.end_round(run, task, Round { verdict: Some(Verdict::Changes), findings, ..record }, again || last, cancel)?;
        let first = &names[0];
        if again {
            self.needs_owner(&run.id, &format!("task {}: its worker changed the protected path {first} twice: one more round, accept it or drop it", task.id));
        } else if last {
            self.needs_owner(&run.id, &format!("task {}: its worker changed the protected path {first} in its last round: one more round, accept it or drop it", task.id));
        }
        Ok(())
    }

    /// Record a round that is not accepted; the owner decides, or the implementer goes on.
    fn end_round(&self, run: &Run, task: &Task, round: Round, owner: bool, cancel: &CancellationToken) -> Result<(), Stop> {
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            t.rounds.push(round);
            t.after_limit = false;
            t.resume_line = None;
            if owner {
                t.state = TaskState::NeedsOwner;
            } else {
                t.round += 1;
                t.state = TaskState::Changes;
            }
        });
        if applied { Ok(()) } else { Err(Stop::Interrupted) }
    }
}
