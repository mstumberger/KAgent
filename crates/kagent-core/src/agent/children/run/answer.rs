//! A finished child held to its profile's output contract (agents.md section 12), here in the loop's own path so that every
//! child that ends `done` passes it: the answer is checked by code, and one that does not follow is asked for once more, with
//! the contract's schema and no tools.

use super::*;
use crate::agent::children::contract::{self, OutputContract};
use crate::agent::children::AnswerFact;

/// What the check leaves for the child's end.
pub(super) struct Checked {
    /// What the parent reads: the first answer, or the retry's when there was none.
    pub(super) output: String,
    /// The lines of the report about the contract.
    pub(super) detail: String,
}

impl Agent {
    /// `first` is the answer of the child's finished turn. `None`: the child was stopped meanwhile.
    pub(super) async fn hold_to_contract(self: &Arc<Self>, id: &str, contract: &OutputContract, first: String) -> Option<Checked> {
        let mut retried = false;
        let mut checked = contract::extract(&first, contract);
        let mut output = first;
        if !checked.valid() {
            self.children.hold_retry(id, Some(contract::schema(contract)));
            retried = true;
            let result = self.one_more(id, contract::retry_text(&checked.problems)).await;
            self.children.hold_retry(id, None);
            if self.children.stop_asked(id) || result.status == TurnStatus::Cancelled {
                return None;
            }
            // A retry that failed gave no answer: the first one's check stands.
            if result.status == TurnStatus::Completed {
                let second = self.answer(id).await;
                checked = contract::extract(&second, contract);
                if output.is_empty() {
                    output = second;
                }
            }
        }
        let profile = self.children.get(id).map(|(_, view, _, _)| view.profile).unwrap_or_default();
        let fact = AnswerFact::new(id, &profile, contract, checked, retried);
        self.keep_answer(&fact).await;
        let mut detail = self.fields_line(&fact);
        if !fact.valid {
            detail = format!("The answer did not follow the profile's output contract: {}\n{detail}", fact.problems.join("; "));
        }
        Some(Checked { output, detail })
    }

    /// One more turn of the child with `text`; not started when the owner stopped it between the turns.
    async fn one_more(self: &Arc<Self>, id: &str, text: String) -> TurnResult {
        if self.children.stop_asked(id) {
            return TurnResult::failed("stopped");
        }
        match self.send(id, text, Via::Agent).await {
            Ok(SendOutcome::Started { handle, .. }) => {
                // Stopped while the turn was being made: a cancel before it found nothing to cancel.
                if self.children.stop_asked(id) {
                    self.cancel(id).await;
                }
                let result = handle.wait().await;
                self.settle(id, result).await
            }
            Ok(SendOutcome::Queued) => self.wait_idle(id).await,
            Err(e) => TurnResult::failed(format!("{e:#}")),
        }
    }

    /// The turn that ends the child's work: the owner's interrupt (steering.md section 4) makes a cancelled turn be followed by
    /// one that holds the owner's message, started where the session settled. The child goes on; what ends is the last of them.
    pub(super) async fn settle(&self, id: &str, result: TurnResult) -> TurnResult {
        if !self.children.take_interrupt(id) {
            return result;
        }
        let read = self.children.queued_interrupts(id);
        self.steer_delivered(id, &read);
        self.wait_idle(id).await
    }
}
