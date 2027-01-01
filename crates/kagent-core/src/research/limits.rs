//! The limits of a research (research.md section 4) and its purse: what may still be asked of a model.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::Job;
use crate::agent::spend::{rules, Priced, Spend};
use crate::protocol::Usage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Depth {
    Quick,
    #[default]
    Normal,
    Thorough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub pages: usize,
    pub searches: usize,
    pub pages_per_site: usize,
    pub time: Duration,
    /// Micro-units, when the owner names no amount.
    pub cost: i64,
}

impl Depth {
    pub fn limits(self) -> Limits {
        let (pages, searches, pages_per_site, minutes, cost) = match self {
            Self::Quick => (6, 4, 2, 5, 200_000),
            Self::Normal => (15, 10, 2, 15, 500_000),
            Self::Thorough => (30, 16, 3, 30, 1_500_000),
        };
        Limits { pages, searches, pages_per_site, time: Duration::from_secs(minutes * 60), cost }
    }
}

/// Why no more is gathered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Stopped,
    Time,
    Cost,
    ConversationCap,
    DayCap,
}

impl Why {
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Stopped => "Ended early: the owner stopped it.",
            Self::Time => "Ended early: the time was up.",
            Self::Cost => "Ended early: the most it may cost was reached.",
            Self::ConversationCap => "Ended early: the spend cap of this conversation was reached.",
            Self::DayCap => "Ended early: the spend cap of the day was reached.",
        }
    }
}

/// A fifth of the time and of the money is kept for the report.
const KEPT_PARTS: u32 = 5;

/// What a research has spent and holds for requests on their way.
pub(super) struct Purse {
    spend: Option<Arc<dyn Spend>>,
    conversation: String,
    max: i64,
    /// Kept for the report: of the most it may cost, of the conversation's cap and of the day's (of what was left of them at the start).
    kept: [i64; 3],
    money: Mutex<Money>,
    pub gather_until: Instant,
    pub write_until: Instant,
}

#[derive(Default)]
struct Money {
    spent: i64,
    held: i64,
}

/// Money held for one request. Dropped without `settle` (a failure, a stop) it is let go.
pub(super) struct Hold<'a> {
    purse: &'a Purse,
    estimate: i64,
}

impl Purse {
    pub fn new(job: &Job, spend: Option<Arc<dyn Spend>>) -> Self {
        let (limits, now) = (job.depth.limits(), Instant::now());
        let max = job.max_cost.unwrap_or(limits.cost).max(0);
        let rooms = spend.as_ref().map(|s| (s.caps(), s.spent(&job.conversation))).map_or([None; 2], |(caps, today)| {
            [caps.per_conversation_per_day.map(|c| c - today.conversation), caps.per_day.map(|c| c - today.day)]
        });
        let part = |room: Option<i64>| room.map_or(max, |r| r.clamp(0, max)) / i64::from(KEPT_PARTS);
        Self {
            spend,
            conversation: job.conversation.clone(),
            max,
            kept: [part(None), part(rooms[0]), part(rooms[1])],
            money: Mutex::default(),
            gather_until: now + limits.time - limits.time / KEPT_PARTS,
            write_until: now + limits.time,
        }
    }

    pub fn spent(&self) -> i64 {
        self.money.lock().unwrap().spent
    }

    /// May a request of `tokens` to `model` be sent? What gathering may use leaves the report's part. Its money is held until it is answered.
    pub fn hold(&self, model: &str, tokens: u64, for_report: bool) -> Result<Hold<'_>, Why> {
        let mut money = self.money.lock().unwrap();
        let mut estimate = 0;
        if let Some(spend) = &self.spend {
            if let Priced::Input(per_m) = spend.price(model) {
                estimate = rules::input_cost(tokens, per_m);
                let next = money.held.saturating_add(estimate);
                let [kept, kept_conversation, kept_day] = if for_report { [0; 3] } else { self.kept };
                if money.spent.saturating_add(next) > self.max - kept {
                    return Err(Why::Cost);
                }
                let (caps, today) = (spend.caps(), spend.spent(&self.conversation));
                if caps.per_conversation_per_day.is_some_and(|cap| today.conversation.saturating_add(next) > cap - kept_conversation) {
                    return Err(Why::ConversationCap);
                }
                if caps.per_day.is_some_and(|cap| today.day.saturating_add(next) > cap - kept_day) {
                    return Err(Why::DayCap);
                }
            }
        }
        money.held += estimate;
        Ok(Hold { purse: self, estimate })
    }
}

impl Hold<'_> {
    /// The request was answered: what it cost, or its estimate when the cost is unknown.
    pub fn settle(self, model: &str, usage: &Usage) {
        let Some(spend) = &self.purse.spend else { return };
        let charge = spend.answered(&self.purse.conversation, model, usage);
        let mut money = self.purse.money.lock().unwrap();
        money.spent = money.spent.saturating_add(charge.micro.unwrap_or(self.estimate));
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.purse.money.lock().unwrap().held -= self.estimate;
    }
}
