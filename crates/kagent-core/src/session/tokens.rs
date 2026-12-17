//! What a conversation's model requests used, summed (context.md section 2): kept in the meta, so a restart keeps it.

use serde::{Deserialize, Serialize};

use crate::protocol::Usage;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenTotals {
    pub requests: u64,
    /// Prompt tokens, their cached part included.
    pub input: u64,
    pub cached: u64,
    /// The part of `input` written to the provider's prompt cache (context.md section 6.4); a meta of before has none.
    #[serde(default)]
    pub written: u64,
    pub output: u64,
    pub reasoning: u64,
    /// The sum of the costs the answers reported (USD); `None` while none did (usage.md section 9: never an estimate).
    #[serde(default)]
    pub cost_usd: Option<f64>,
}

impl TokenTotals {
    /// Count one answered request.
    pub fn add(&mut self, usage: &Usage) {
        self.requests += 1;
        self.input += usage.input_tokens;
        self.cached += usage.cache_read_tokens;
        self.written += usage.cache_write_tokens;
        self.output += usage.output_tokens;
        self.reasoning += usage.reasoning_tokens;
        if let Some(cost) = usage.cost.filter(|c| c.is_finite() && *c >= 0.0) {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_add_up_and_a_cost_only_when_one_was_reported() {
        let mut t = TokenTotals::default();
        t.add(&Usage { input_tokens: 1_000, cache_read_tokens: 900, output_tokens: 50, reasoning_tokens: 20, ..Default::default() });
        t.add(&Usage { input_tokens: 2_000, output_tokens: 10, ..Default::default() });
        assert_eq!((t.requests, t.input, t.cached, t.output, t.reasoning, t.cost_usd), (2, 3_000, 900, 60, 20, None));
        t.add(&Usage { input_tokens: 1, cost: Some(0.25), ..Default::default() });
        t.add(&Usage { input_tokens: 1, cost: Some(f64::NAN), ..Default::default() });
        assert_eq!(t.cost_usd, Some(0.25));
        assert_eq!(serde_json::to_value(&t).unwrap()["costUsd"], 0.25);
    }
}
