//! The line of today's budget in the note that reports a child's end (agents.md section 2a, the owner's "pace to the budget"): what
//! is left under the spend guard's caps, when the child's model has a price. Everything is the daemon's own data (spend.md section 8).

use super::super::spend::rules::{money, Caps, Spent};
use super::super::spend::Priced;
use super::super::Agent;
use crate::protocol::Via;

/// `Spend left today: 1.20 USD of 2.00 USD in this conversation, 3.10 USD of 5.00 USD in all.`; `None` when no cap is set.
pub fn budget_text(caps: &Caps, spent: Spent) -> Option<String> {
    let left = |cap: i64, used: i64| format!("{} of {}", money((cap - used).max(0), &caps.currency), money(cap, &caps.currency));
    let mut parts = Vec::new();
    if let Some(cap) = caps.per_conversation_per_day {
        parts.push(format!("{} in this conversation", left(cap, spent.conversation)));
    }
    if let Some(cap) = caps.per_day {
        parts.push(format!("{} in all", left(cap, spent.day)));
    }
    (!parts.is_empty()).then(|| format!("Spend left today: {}.", parts.join(", ")))
}

impl Agent {
    /// The budget line for a child of `parent` that ran on `model`: only with a guard, a cap and a price in the guard's currency
    /// (a local model, a model with no price or one the guard cannot see: nothing).
    pub(super) async fn budget_line(&self, parent: &str, model: Option<&str>) -> Option<String> {
        let model = model.filter(|m| !m.trim().is_empty())?;
        let ctx = self.spend_context(parent, Via::Agent).await?;
        if !matches!(ctx.source.price(model), Priced::Input(micro) if micro > 0) {
            return None;
        }
        budget_text(&ctx.source.caps(), ctx.source.spent(&ctx.conversation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_what_is_left_under_each_cap_that_is_set() {
        let caps = Caps { currency: "USD".into(), ask_per_request: Some(200_000), per_conversation_per_day: Some(2_000_000), per_day: Some(5_000_000) };
        assert_eq!(budget_text(&caps, Spent { conversation: 800_000, day: 1_900_000 }).as_deref(), Some("Spend left today: 1.20 USD of 2.00 USD in this conversation, 3.10 USD of 5.00 USD in all."));
        assert_eq!(budget_text(&caps, Spent { conversation: 2_500_000, day: 0 }).as_deref(), Some("Spend left today: 0.00 USD of 2.00 USD in this conversation, 5.00 USD of 5.00 USD in all."), "never below nothing");
        let day_only = Caps { per_conversation_per_day: None, ..caps.clone() };
        assert_eq!(budget_text(&day_only, Spent::default()).as_deref(), Some("Spend left today: 5.00 USD of 5.00 USD in all."));
        assert_eq!(budget_text(&Caps { per_day: None, ..day_only }, Spent::default()), None, "no cap: no line");
    }
}
