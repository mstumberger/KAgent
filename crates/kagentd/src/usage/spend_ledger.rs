//! What each conversation spent per day on model requests (spend.md section 2.3): the table `model_spend` of `usage.sqlite`, on the
//! counters' connection and local days. A row is a day, a top-level conversation (its subagents included) and a currency; a request
//! with no price is counted in `unpriced` under no currency, never as 0. The day's total over all requests is read from the counters
//! (`usage`), which also hold the requests made outside a turn (a title, a summary).

use chrono::{DateTime, Local};
use kagent_core::agent::spend::Charge;
use rusqlite::{params, Connection};

use super::store::{Counters, Window};

pub(super) fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS model_spend(
           day TEXT NOT NULL, conversation TEXT NOT NULL, currency TEXT NOT NULL, micro INTEGER NOT NULL, requests INTEGER NOT NULL,
           estimated INTEGER NOT NULL, unpriced INTEGER NOT NULL, PRIMARY KEY(day, conversation, currency)) WITHOUT ROWID;",
    )
}

/// One day's spend in one currency, over all model requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendDay {
    pub day: String,
    pub micro: i64,
    pub requests: u64,
    pub estimated: u64,
    pub unpriced: u64,
}

/// What one conversation spent in a range of days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendConversation {
    pub conversation: String,
    pub micro: i64,
    pub requests: u64,
    pub unpriced: u64,
}

impl Counters {
    /// One answered request of `conversation`.
    pub fn conversation_charge(&self, at: DateTime<Local>, conversation: &str, charge: &Charge) {
        let (currency, micro, unpriced) = match charge.micro.filter(|m| *m >= 0) {
            Some(m) => (charge.currency.as_str(), m, 0),
            None => ("", 0, 1),
        };
        let c = self.conn.lock().unwrap();
        let done = c.execute(
            "INSERT INTO model_spend(day,conversation,currency,micro,requests,estimated,unpriced) VALUES(?1,?2,?3,?4,1,?5,?6)
             ON CONFLICT(day,conversation,currency) DO UPDATE SET micro=micro+excluded.micro, requests=requests+1, estimated=estimated+excluded.estimated, unpriced=unpriced+excluded.unpriced",
            params![Window::Day.key(at), conversation, currency, micro, i64::from(charge.estimated && unpriced == 0), unpriced],
        );
        if let Err(e) = done {
            tracing::warn!("the spend of a conversation was not recorded: {e}");
        }
    }

    /// What `conversation` spent today in `currency`.
    pub fn conversation_spent(&self, at: DateTime<Local>, conversation: &str, currency: &str) -> i64 {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT COALESCE(SUM(micro),0) FROM model_spend WHERE day=?1 AND conversation=?2 AND currency=?3", params![Window::Day.key(at), conversation, currency], |r| r.get(0)).unwrap_or(0)
    }

    /// What all model requests spent today in `currency` (the counters' day rows).
    pub fn day_spent(&self, at: DateTime<Local>, currency: &str) -> i64 {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT COALESCE(SUM(cost_micro),0) FROM usage WHERE win='day' AND start=?1 AND currency=?2", params![Window::Day.key(at), currency], |r| r.get(0)).unwrap_or(0)
    }

    /// The days from `from` to `to` (inclusive) that had a request, oldest first: the cost in `currency` (a local model's free requests
    /// add 0), the requests, how many are estimates and how many unknown. Speech is not a model's and stays out.
    pub fn spend_days(&self, from: &str, to: &str, currency: &str) -> Vec<SpendDay> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare(
            "SELECT start, COALESCE(SUM(CASE WHEN currency=?3 THEN cost_micro END),0), SUM(requests), COALESCE(SUM(CASE WHEN currency=?3 THEN estimated END),0), SUM(unpriced)
             FROM usage WHERE win='day' AND start>=?1 AND start<=?2 AND provider NOT LIKE 'voice:%' GROUP BY start ORDER BY start",
        ) else {
            return Vec::new();
        };
        let n = |r: &rusqlite::Row, i: usize| r.get::<_, i64>(i).map(|v| v as u64);
        let rows = st.query_map(params![from, to, currency], |r| Ok(SpendDay { day: r.get(0)?, micro: r.get(1)?, requests: n(r, 2)?, estimated: n(r, 3)?, unpriced: n(r, 4)? }));
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The conversations that spent in the range, the most expensive first: the cost in `currency`, the requests, the unknown ones.
    pub fn spend_conversations(&self, from: &str, to: &str, currency: &str) -> Vec<SpendConversation> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare(
            "SELECT conversation, COALESCE(SUM(CASE WHEN currency=?3 THEN micro END),0) AS spent, SUM(requests), SUM(unpriced) FROM model_spend
             WHERE day>=?1 AND day<=?2 GROUP BY conversation ORDER BY spent DESC, conversation",
        ) else {
            return Vec::new();
        };
        let rows = st.query_map(params![from, to, currency], |r| Ok(SpendConversation { conversation: r.get(0)?, micro: r.get(1)?, requests: r.get::<_, i64>(2)? as u64, unpriced: r.get::<_, i64>(3)? as u64 }));
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The ledger's rows before `day` go with the counters' (`prune`).
    pub(super) fn prune_ledger(c: &Connection, day: &str) {
        let _ = c.execute("DELETE FROM model_spend WHERE day<?1", params![day]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::tests::at;

    fn usd(micro: i64) -> Charge {
        Charge { micro: Some(micro), currency: "USD".into(), estimated: true }
    }

    #[test]
    fn a_conversation_s_day_adds_up_by_currency_and_an_unknown_cost_is_counted_apart() {
        let c = Counters::memory().unwrap();
        let (t, yesterday) = (at(2026, 12, 12, 10, 0), at(2026, 12, 11, 23, 0));
        c.conversation_charge(t, "a", &usd(560_000));
        c.conversation_charge(t, "a", &usd(40_000));
        c.conversation_charge(t, "a", &Charge { micro: None, currency: String::new(), estimated: false });
        c.conversation_charge(t, "a", &Charge { micro: Some(9), currency: "EUR".into(), estimated: true });
        c.conversation_charge(yesterday, "a", &usd(1_000_000));
        c.conversation_charge(t, "b", &usd(1));
        assert_eq!(c.conversation_spent(t, "a", "USD"), 600_000, "today only, dollars only");
        assert_eq!(c.conversation_spent(t, "a", "EUR"), 9);
        assert_eq!(c.conversation_spent(t, "nobody", "USD"), 0);
        let rows = c.spend_conversations("2026-12-11", "2026-12-12", "USD");
        assert_eq!(rows[0], SpendConversation { conversation: "a".into(), micro: 1_600_000, requests: 5, unpriced: 1 });
        assert_eq!(rows[1].conversation, "b");
    }

    #[test]
    fn the_day_is_every_priced_request_of_the_counters_in_the_currency() {
        let c = Counters::memory().unwrap();
        let t = at(2026, 12, 12, 10, 0);
        c.record_cached(t, "anthropic", "claude-x", "chat", (1_000, 10), Default::default(), &usd(300_000)).unwrap();
        c.record_cached(t, "anthropic", "claude-x", "other", (1_000, 10), Default::default(), &usd(200_000)).unwrap();
        c.record(t, "openrouter", "m", "chat", 5, 5, Some(0.25)).unwrap();
        c.record(t, "gemini", "flash", "chat", 5, 5, None).unwrap();
        assert_eq!(c.day_spent(t, "USD"), 750_000, "estimates and reports, every source");
        assert_eq!(c.day_spent(at(2026, 12, 13, 10, 0), "USD"), 0);
        let days = c.spend_days("2026-12-12", "2026-12-12", "USD");
        assert_eq!(days, vec![SpendDay { day: "2026-12-12".into(), micro: 750_000, requests: 4, estimated: 2, unpriced: 1 }]);
    }
}
