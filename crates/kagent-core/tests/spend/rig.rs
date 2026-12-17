//! The rig of the spend guard's tests: a fake `Spend` with fixed prices and caps (the owner's numbers: ask over 0.20 USD, 2.00 per
//! conversation per day, 5.00 per day), and a responder that answers every spend card from a queue and keeps what it saw.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalVia, PermissionBroker};
use kagent_core::protocol::{AgentEvent, Usage};
use tokio::sync::broadcast;

pub const USD: i64 = 1_000_000;

/// A price per million input tokens.
pub fn per_m(usd: i64) -> Priced {
    Priced::Input(usd * USD)
}

pub struct FakeSpend {
    pub caps: Caps,
    /// The price of each model; `fake::test` takes the next of `sequence` while it has one.
    pub prices: Mutex<HashMap<String, Priced>>,
    pub sequence: Mutex<VecDeque<Priced>>,
    pub spent: Mutex<HashMap<String, i64>>,
    pub day: Mutex<i64>,
    /// `(conversation, model)` of every answered request.
    pub answered: Mutex<Vec<(String, String)>>,
    /// What each answered request is said to cost.
    pub charge: i64,
}

impl FakeSpend {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            caps: Caps { currency: "USD".into(), ask_per_request: Some(USD / 5), per_conversation_per_day: Some(2 * USD), per_day: Some(5 * USD) },
            prices: Mutex::new(HashMap::new()),
            sequence: Mutex::new(VecDeque::new()),
            spent: Mutex::new(HashMap::new()),
            day: Mutex::new(0),
            answered: Mutex::new(Vec::new()),
            charge: 10_000,
        })
    }

    pub fn price(&self, model: &str, p: Priced) {
        self.prices.lock().unwrap().insert(model.into(), p);
    }

    pub fn spent_in(&self, conversation: &str, micro: i64, day: i64) {
        self.spent.lock().unwrap().insert(conversation.into(), micro);
        *self.day.lock().unwrap() = day;
    }
}

impl Spend for FakeSpend {
    fn caps(&self) -> Caps {
        self.caps.clone()
    }

    fn price(&self, model_ref: &str) -> Priced {
        if model_ref == "fake::test" {
            if let Some(p) = self.sequence.lock().unwrap().pop_front() {
                return p;
            }
        }
        self.prices.lock().unwrap().get(model_ref).cloned().unwrap_or_else(|| Priced::Unseen(format!("no price is set for {model_ref}: the spend guard cannot see it")))
    }

    /// Whether a model has a price, for the paid compaction line (compaction.md section 1): from the fixed prices, without taking
    /// a price of `sequence` (that is the price the guard sees for the next request).
    fn paid(&self, model_ref: &str) -> bool {
        matches!(self.prices.lock().unwrap().get(model_ref), Some(Priced::Input(micro)) if *micro > 0)
    }

    fn spent(&self, conversation: &str) -> Spent {
        Spent { conversation: self.spent.lock().unwrap().get(conversation).copied().unwrap_or(0), day: *self.day.lock().unwrap() }
    }

    fn answered(&self, conversation: &str, model_ref: &str, _usage: &Usage) -> Charge {
        self.answered.lock().unwrap().push((conversation.into(), model_ref.into()));
        let priced = model_ref == "fake::test" || matches!(self.prices.lock().unwrap().get(model_ref), Some(Priced::Input(_) | Priced::Free));
        if priced {
            Charge { micro: Some(self.charge), currency: "USD".into(), estimated: true }
        } else {
            Charge { micro: None, currency: String::new(), estimated: false }
        }
    }
}

/// Every card seen, and the answers given in order (a card with no answer left waits: a test that sees one too many times out).
pub struct Responder {
    pub cards: Arc<Mutex<Vec<ApprovalRequest>>>,
}

pub fn respond(mut events: broadcast::Receiver<AgentEvent>, broker: Arc<PermissionBroker>, answers: Vec<ApprovalDecision>) -> Responder {
    let cards = Arc::new(Mutex::new(Vec::new()));
    let seen = cards.clone();
    let mut answers: VecDeque<ApprovalDecision> = answers.into();
    tokio::spawn(async move {
        while let Ok(ev) = events.recv().await {
            if let AgentEvent::ApprovalRequested(request) = ev {
                seen.lock().unwrap().push(request.clone());
                if request.kind == ApprovalKind::Spend {
                    if let Some(answer) = answers.pop_front() {
                        assert!(broker.resolve(&request.request_id, answer, ApprovalVia::Click));
                    }
                }
            }
        }
    });
    Responder { cards }
}

impl Responder {
    pub fn spend_cards(&self) -> Vec<ApprovalRequest> {
        self.cards.lock().unwrap().iter().filter(|c| c.kind == ApprovalKind::Spend).cloned().collect()
    }
}

/// A system prompt of `tokens` estimated tokens (three characters each).
pub fn prompt_of(tokens: usize) -> String {
    "x".repeat(tokens * 3)
}
