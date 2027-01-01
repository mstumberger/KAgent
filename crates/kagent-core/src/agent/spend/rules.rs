//! The rules of the spend guard (spend.md section 3), pure so each can be tested with fixed numbers: the caps, the ask line, what an
//! answer "Send" covers, and the words of every ending. Money is whole micro-units of the guard's currency.

use crate::agent::notes::HEADER;
use crate::protocol::{Message, Via};

/// What the owner set (`settings.spend`); a rule that is `None` is off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caps {
    pub currency: String,
    pub ask_per_request: Option<i64>,
    pub per_conversation_per_day: Option<i64>,
    pub per_day: Option<i64>,
}

/// What is spent today: by the conversation (its subagents included) and by all of KAgent's model requests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spent {
    pub conversation: i64,
    pub day: i64,
}

/// Which cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Conversation,
    Day,
}

/// What the guard says about the next request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Send,
    /// This request fits, one more of its size would pass the cap: it is the turn's last (no tools; it answers).
    Wrap(Cap),
    /// The request itself would pass the cap: it is not sent.
    Stop(Cap),
    /// Over the ask line and not covered: the owner is asked.
    Ask,
    /// Over the ask line and nobody to ask: it is not sent.
    StopUnattended,
}

/// One request before it is sent.
#[derive(Debug, Clone, Copy)]
pub struct Judge<'a> {
    pub caps: &'a Caps,
    /// The estimated input cost of the request (no cache hit).
    pub estimate: i64,
    pub spent: Spent,
    /// The owner can answer a card (spend.md section 4).
    pub attended: bool,
    /// What an earlier "Send" of this turn covers: a request up to this estimate is not asked again.
    pub cover: Option<i64>,
    /// The request is already the turn's last: the wrap rule is not applied again.
    pub wrapping: bool,
}

/// How many times the estimate of an answered card a "Send" covers for the rest of the turn.
pub const COVER_TIMES: i64 = 3;

/// The context over which a switch to a priced model asks at once (spend.md section 3.2).
pub const SWITCH_TOKENS: u64 = 50_000;

/// The caps first (a request that passes one is never sent, asked or not), then the ask line, then the wrap.
pub fn judge(j: &Judge<'_>) -> Verdict {
    let caps = [(Cap::Conversation, j.caps.per_conversation_per_day, j.spent.conversation), (Cap::Day, j.caps.per_day, j.spent.day)];
    for (cap, limit, spent) in caps {
        if limit.is_some_and(|limit| spent.saturating_add(j.estimate) > limit) {
            return Verdict::Stop(cap);
        }
    }
    let covered = j.cover.is_some_and(|c| j.estimate <= c);
    if j.caps.ask_per_request.is_some_and(|line| j.estimate > line) && !covered {
        return if j.attended { Verdict::Ask } else { Verdict::StopUnattended };
    }
    if !j.wrapping {
        for (cap, limit, spent) in caps {
            if limit.is_some_and(|limit| spent.saturating_add(j.estimate.saturating_mul(2)) > limit) {
                return Verdict::Wrap(cap);
            }
        }
    }
    Verdict::Send
}

/// The input cost of `tokens` at `per_m` micro-units per million tokens, rounded up.
pub fn input_cost(tokens: u64, per_m: i64) -> i64 {
    i64::try_from((i128::from(tokens) * i128::from(per_m) + 999_999) / 1_000_000).unwrap_or(i64::MAX)
}

/// `2.04 USD`; under a cent and not nothing: `under 0.01 USD`.
pub fn money(micro: i64, currency: &str) -> String {
    if micro > 0 && micro < 10_000 {
        return format!("under 0.01 {currency}");
    }
    let cents = (micro + 5_000) / 10_000;
    format!("{}.{:02} {currency}", cents / 100, cents % 100)
}

/// `250,000`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn cap_words(cap: Cap, limit: i64, spent: i64, currency: &str) -> String {
    match cap {
        Cap::Conversation => format!("the spend cap of {} per conversation per day ({} spent today in this conversation)", money(limit, currency), money(spent, currency)),
        Cap::Day => format!("the spend cap of {} per day ({} spent today by all of KAgent's model requests)", money(limit, currency), money(spent, currency)),
    }
}

/// The limit and the spent amount of `cap`.
pub fn of_cap(cap: Cap, caps: &Caps, spent: Spent) -> (i64, i64) {
    match cap {
        Cap::Conversation => (caps.per_conversation_per_day.unwrap_or(0), spent.conversation),
        Cap::Day => (caps.per_day.unwrap_or(0), spent.day),
    }
}

/// The card's sentence (spend.md section 3.1).
pub fn card_text(tokens: u64, model: &str, estimate: i64, currency: &str) -> String {
    format!("This request sends about {} tokens to {model}: about {}. ", thousands(tokens), money(estimate, currency))
}

/// The stored message when a request would pass a cap.
pub fn stop_text(cap: Cap, caps: &Caps, spent: Spent, estimate: i64) -> String {
    let (limit, spent) = of_cap(cap, caps, spent);
    format!(
        "Stopped before the next model request: it would pass {} (the request is about {}). The owner can raise the cap in Settings -> Usage.",
        cap_words(cap, limit, spent, &caps.currency),
        money(estimate, &caps.currency)
    )
}

/// Why a side question was not sent (side-question.md section 5).
pub fn side_stop_text(cap: Cap, caps: &Caps, spent: Spent, estimate: i64) -> String {
    let (limit, spent) = of_cap(cap, caps, spent);
    format!("Not sent: it would pass {} (the question is about {}). You can raise the cap in Settings -> Usage.", cap_words(cap, limit, spent, &caps.currency), money(estimate, &caps.currency))
}

/// The stored message when an unattended turn would have asked.
pub fn unattended_text(tokens: u64, model: &str, estimate: i64, caps: &Caps) -> String {
    let line = caps.ask_per_request.unwrap_or(0);
    format!(
        "Stopped before the next model request: it sends about {} tokens to {model} (about {}), over the {} a request at which the owner is asked, and nobody can answer here. The owner can raise spend.askPerRequest in Settings -> Usage, or run this from the chat.",
        thousands(tokens),
        money(estimate, &caps.currency),
        money(line, &caps.currency)
    )
}

/// The stored message when the owner cancelled on the card.
pub fn cancel_text(tokens: u64, model: &str, estimate: i64, currency: &str, reason: Option<&str>) -> String {
    let why = reason.filter(|r| !r.trim().is_empty()).map(|r| format!(" ({r})")).unwrap_or_default();
    format!("Not sent: the owner cancelled a request of about {} tokens to {model} (about {}){why}.", thousands(tokens), money(estimate, currency))
}

/// The note before the turn's last request when one more would pass a cap.
pub fn wrap_note(cap: Cap, caps: &Caps, spent: Spent) -> Message {
    let (limit, spent) = of_cap(cap, caps, spent);
    Message::user(format!(
        "{HEADER}\n- This is the last model request of this turn: one more would pass {}. Make no more tool calls: answer now with what is done and how it was checked, what is not done, and what should happen next.",
        cap_words(cap, limit, spent, &caps.currency)
    ))
    .with_via(Via::Note)
}

/// How a wrapped turn ends after its last answer.
pub fn wrap_error(cap: Cap, caps: &Caps, spent: Spent) -> String {
    let (limit, spent) = of_cap(cap, caps, spent);
    format!("stopped before {}: the owner can raise it in Settings -> Usage", cap_words(cap, limit, spent, &caps.currency))
}

/// The note of a model the guard cannot see, once a day per conversation and model.
pub fn unseen_note(text: &str) -> Message {
    Message::user(format!("{HEADER}\n- {text}")).with_via(Via::Note)
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
