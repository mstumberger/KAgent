//! The spend guard in the loop (spend.md, security work): before every model request of a turn the estimate of its input cost is held
//! against the owner's caps and his ask line, and after the answer its cost is recorded. Everything here is computed by the daemon from
//! its own data: the estimate from the request as it is sent, the price and the caps from the daemon (`Spend`). Nothing a model writes,
//! no tool output and no message content reaches a number of the guard, answers its card, or marks a request as cheap. An answer "Send"
//! covers only the rest of its own turn.

pub mod card;
pub mod rules;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use self::rules::{Caps, Spent};
use super::Agent;
use crate::protocol::{Usage, Via};
use crate::session::SessionOrigin;

/// What the guard knows of a model's price, in the guard's currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Priced {
    /// Micro-units per million input tokens.
    Input(i64),
    /// A model on this machine: nothing is paid.
    Free,
    /// The guard cannot see it (no price, or a price in another currency): the sentence of its note.
    Unseen(String),
}

/// What one answered request cost. `micro` none: unknown (no price), never 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Charge {
    pub micro: Option<i64>,
    pub currency: String,
    /// From a price, not reported by the provider.
    pub estimated: bool,
}

/// The daemon's side of the guard.
pub trait Spend: Send + Sync {
    /// `settings.spend`, read now.
    fn caps(&self) -> Caps;
    /// The price of `model_ref`'s input as the guard sees it.
    fn price(&self, model_ref: &str) -> Priced;
    /// Whether `model_ref` has a price greater than zero, in any currency (spend.md section 1: the price in use): such a model is
    /// summarized at `compaction.maxContextTokensPaid` (compaction.md section 1). No price, or a local model: false.
    fn paid(&self, model_ref: &str) -> bool {
        matches!(self.price(model_ref), Priced::Input(micro) if micro > 0)
    }
    /// What `conversation` (a top-level session id) and all model requests spent today, in the caps' currency.
    fn spent(&self, conversation: &str) -> Spent;
    /// A request of `conversation` to `model_ref` was answered: its cost, recorded against the conversation's day.
    fn answered(&self, conversation: &str, model_ref: &str, usage: &Usage) -> Charge;
}

/// The guard's memory: the source, the notes given today, and the answer of a switch card waiting for its first request.
#[derive(Default)]
pub(crate) struct SpendState {
    source: Mutex<Option<Arc<dyn Spend>>>,
    /// `(conversation, model)` to the local day its note was stored.
    noted: Mutex<HashMap<(String, String), String>>,
    /// Session to `(model, estimate)`: the owner answered Send on the card of a switch (section 3.2); taken by the next request.
    preapproved: Mutex<HashMap<String, (String, i64)>>,
}

/// Who a turn spends for: its top-level conversation, and whether the owner can answer a card.
#[derive(Clone)]
pub(crate) struct SpendCtx {
    pub source: Arc<dyn Spend>,
    pub conversation: String,
    pub attended: bool,
}

/// The guard's state of one turn.
#[derive(Debug, Default)]
pub(crate) struct TurnSpend {
    /// What the owner's "Send" of this turn covers (`rules::COVER_TIMES` its estimate).
    pub cover: Option<i64>,
    /// The next request was approved without a cover (after "Summarize first").
    pub approved_once: bool,
    /// The turn's last request was made for a cap: how the turn ends after it.
    pub ending: Option<String>,
}

/// What the loop does with the request it built.
pub(crate) enum Gate {
    Send,
    /// Build the request again: the history was summarized, or the next request is the turn's last.
    Again,
    /// The turn ends with this text, stored; nothing is sent.
    End(String),
}

/// The origins whose turns nobody attends (spend.md section 4): a scheduled task, an alert, Telegram, a workflow run, a mailbox watch.
fn unattended_origin(origin: SessionOrigin) -> bool {
    matches!(origin, SessionOrigin::Task | SessionOrigin::Alert | SessionOrigin::Telegram | SessionOrigin::Run | SessionOrigin::Mail)
}

impl Agent {
    /// Where prices, caps and spending are asked of. Unset: no guard and no cost.
    pub fn set_spend(&self, source: Arc<dyn Spend>) {
        *self.spend.source.lock().unwrap() = Some(source);
    }

    pub(crate) fn spend_source(&self) -> Option<Arc<dyn Spend>> {
        self.spend.source.lock().unwrap().clone()
    }

    /// The top-level conversation of `session_id` (a subagent's parents walked up) and whether its owner is there: a turn sent from a
    /// task or Telegram is not, nor one whose conversation began as a task, an alert, a Telegram chat or a workflow run, nor a chain
    /// that cannot be read to its top.
    pub(crate) async fn spend_context(&self, session_id: &str, via: Via) -> Option<SpendCtx> {
        let source = self.spend_source()?;
        let mut attended = !matches!(via, Via::Task | Via::Telegram);
        let mut id = session_id.to_string();
        let mut top = false;
        for _ in 0..16 {
            let Ok(meta) = self.store.meta(&id).await else { break };
            if unattended_origin(meta.origin) {
                attended = false;
            }
            match (meta.origin, meta.parent) {
                (SessionOrigin::Subagent, Some(parent)) => id = parent,
                (SessionOrigin::Subagent, None) => break,
                _ => {
                    top = true;
                    break;
                }
            }
        }
        Some(SpendCtx { source, conversation: id, attended: attended && top })
    }

    /// The answer of a request: its cost, recorded; `None` without a guard.
    pub(crate) fn spend_answered(&self, ctx: Option<&SpendCtx>, model_ref: &str, usage: &Usage) -> Option<Charge> {
        ctx.map(|c| c.source.answered(&c.conversation, model_ref, usage))
    }

    /// The note of a model the guard cannot see is due: once a local day per conversation and model.
    pub(crate) fn spend_note_due(&self, conversation: &str, model_ref: &str) -> bool {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let mut noted = self.spend.noted.lock().unwrap();
        let key = (conversation.to_string(), model_ref.to_string());
        if noted.get(&key) == Some(&today) {
            return false;
        }
        noted.insert(key, today);
        true
    }

    /// The owner's "Send" on a switch card: the next request of `session_id` to `model_ref` is covered (once).
    pub(crate) fn spend_preapprove(&self, session_id: &str, model_ref: &str, estimate: i64) {
        self.spend.preapproved.lock().unwrap().insert(session_id.to_string(), (model_ref.to_string(), estimate));
    }

    /// The switch card's answer for this request, taken: what it covers when the model is the same.
    pub(crate) fn spend_take_preapproval(&self, session_id: &str, model_ref: &str) -> Option<i64> {
        let mut map = self.spend.preapproved.lock().unwrap();
        match map.remove(session_id) {
            Some((model, estimate)) if model == model_ref => Some(estimate.saturating_mul(rules::COVER_TIMES)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unattended_origins_are_those_of_the_spec() {
        for o in [SessionOrigin::Task, SessionOrigin::Alert, SessionOrigin::Telegram, SessionOrigin::Run, SessionOrigin::Mail] {
            assert!(unattended_origin(o), "{o:?}");
        }
        for o in [SessionOrigin::Chat, SessionOrigin::Voice, SessionOrigin::Subagent] {
            assert!(!unattended_origin(o), "{o:?}: a subagent is judged by its top");
        }
    }

    #[test]
    fn a_charge_of_no_price_is_unknown_not_zero() {
        let unknown = Charge { micro: None, currency: String::new(), estimated: false };
        assert_eq!(serde_json::to_value(&unknown).unwrap()["micro"], serde_json::Value::Null);
        let known = Charge { micro: Some(0), currency: "USD".into(), estimated: true };
        assert_eq!(serde_json::to_value(&known).unwrap()["micro"], 0);
    }
}
