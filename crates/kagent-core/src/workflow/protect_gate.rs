//! What happens to a round that changed a protected path (workflows.md section 31.3, security work): the gate before anything is committed
//! or checked, and the refusal, whoever found the change. Every way a round is accepted goes through `protect_look` (`protect_run.rs`).

use std::collections::BTreeMap;

use tokio_util::sync::CancellationToken;

use super::engine::Engine;
use super::model::{Finding, Round, Run, Task, TaskState, Verdict};
use super::protect;
use super::protect_run::not_read;
use super::worker::Stop;

/// Findings and records of one round at most; the rest is counted.
const MAX_NAMED: usize = 50;

/// The protected paths that differ from the base, each with what is there now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Touched(pub BTreeMap<String, String>);

impl Touched {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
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
        let again = self.get(&run.id).and_then(|r| r.task(&task.id).cloned()).ok_or(Stop::Interrupted)?.write_refusals.iter().any(|w| w.how == "protect_diff");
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
