//! Usage per run, task and worker (workflows.md section 14): what the workers of a run asked of a model. A number the answer or the
//! tool did not report is `None`, never 0. A coder's numbers are untrusted data and are range-checked before they are added.

use serde::{Deserialize, Serialize};

/// The most tokens one report may hold; more is refused.
pub const MAX_TOKENS: u64 = 1_000_000_000;
/// The most requests one report may hold.
pub const MAX_REQUESTS: u64 = 100_000;
/// The largest cost (USD) one report may hold.
pub const MAX_COST: f64 = 10_000.0;

/// What one report said, as it came (nothing checked yet). `None` = not reported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reported {
    pub model: Option<String>,
    pub requests: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost: Option<f64>,
}

impl Reported {
    /// One answer of a model in a subagent's loop. An answer with no tokens at all reported none (a real one has input).
    pub fn answer(model: &str, input: u64, output: u64, cost: Option<f64>) -> Self {
        let counted = input > 0 || output > 0;
        Self { model: Some(model.to_string()), requests: Some(1), input_tokens: counted.then_some(input), output_tokens: counted.then_some(output), cost }
    }
}

/// The sums of a run, a task, a worker or an attempt (camelCase JSON). `None` = not reported.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Totals {
    pub requests: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// USD, only what answers or tools reported.
    pub cost: Option<f64>,
    /// Wall time of the workers.
    pub seconds: u64,
    /// Requests counted whose answer carried no token counts.
    pub unreported_requests: u64,
    /// Requests counted that carried no cost.
    pub unpriced_requests: u64,
    /// Reports that held a value out of range (refused, 14.3).
    pub refused: u32,
}

fn sum(a: &mut Option<u64>, b: Option<u64>) {
    if let Some(b) = b {
        *a = Some(a.unwrap_or(0).saturating_add(b));
    }
}

fn ok_count(n: Option<u64>, max: u64, refused: &mut bool) -> Option<u64> {
    match n {
        Some(n) if n <= max => Some(n),
        Some(_) => {
            *refused = true;
            None
        }
        None => None,
    }
}

impl Totals {
    /// Add one report. Every number is range-checked: a value out of range is refused (counted in `refused`, not added).
    pub fn add(&mut self, r: &Reported) {
        let mut refused = false;
        let requests = ok_count(r.requests, MAX_REQUESTS, &mut refused);
        let (input, output) = (ok_count(r.input_tokens, MAX_TOKENS, &mut refused), ok_count(r.output_tokens, MAX_TOKENS, &mut refused));
        let cost = match r.cost {
            Some(c) if c.is_finite() && (0.0..=MAX_COST).contains(&c) => Some(c),
            Some(_) => {
                refused = true;
                None
            }
            None => None,
        };
        sum(&mut self.requests, requests);
        sum(&mut self.input_tokens, input);
        sum(&mut self.output_tokens, output);
        if let Some(c) = cost {
            self.cost = Some(self.cost.unwrap_or(0.0) + c);
        }
        if let Some(n) = requests {
            if input.is_none() && output.is_none() {
                self.unreported_requests = self.unreported_requests.saturating_add(n);
            }
            if cost.is_none() {
                self.unpriced_requests = self.unpriced_requests.saturating_add(n);
            }
        }
        if refused {
            self.refused = self.refused.saturating_add(1);
        }
    }

    pub fn add_seconds(&mut self, seconds: u64) {
        self.seconds = self.seconds.saturating_add(seconds);
    }

    /// Everything of `other` (the sum of two holders).
    pub fn merge(&mut self, other: &Totals) {
        sum(&mut self.requests, other.requests);
        sum(&mut self.input_tokens, other.input_tokens);
        sum(&mut self.output_tokens, other.output_tokens);
        if let Some(c) = other.cost {
            self.cost = Some(self.cost.unwrap_or(0.0) + c);
        }
        self.seconds = self.seconds.saturating_add(other.seconds);
        self.unreported_requests = self.unreported_requests.saturating_add(other.unreported_requests);
        self.unpriced_requests = self.unpriced_requests.saturating_add(other.unpriced_requests);
        self.refused = self.refused.saturating_add(other.refused);
    }

    /// Nothing at all was counted (a task that never ran).
    pub fn is_empty(&self) -> bool {
        *self == Totals::default()
    }

    /// One line for the report and `workflow_status`: engine-made numbers only.
    pub fn line(&self) -> String {
        let requests = self.requests.map_or("requests not reported".to_string(), |n| format!("{n} request{}", if n == 1 { "" } else { "s" }));
        let tokens = match (self.input_tokens, self.output_tokens) {
            (None, None) => "tokens not reported".to_string(),
            (i, o) => {
                let part = if self.unreported_requests > 0 { format!(" ({} requests without counts)", self.unreported_requests) } else { String::new() };
                format!("{} in / {} out tokens{part}", i.unwrap_or(0), o.unwrap_or(0))
            }
        };
        let cost = match self.cost {
            None => "cost not reported".to_string(),
            Some(c) if self.unpriced_requests > 0 => format!("cost ${c:.4} (partial, as reported)"),
            Some(c) => format!("cost ${c:.4} (as reported)"),
        };
        let refused = if self.refused > 0 { format!(", {} values refused", self.refused) } else { String::new() };
        format!("{requests}, {tokens}, {cost}, {}s{refused}", self.seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_reported_stays_none_and_sums_add_up() {
        let mut t = Totals::default();
        assert!(t.is_empty());
        t.add(&Reported::answer("m", 0, 0, None));
        assert_eq!((t.requests, t.input_tokens, t.output_tokens, t.cost, t.unreported_requests), (Some(1), None, None, None, 1));
        t.add(&Reported::answer("m", 100, 20, Some(0.5)));
        t.add(&Reported::answer("m", 10, 2, Some(0.25)));
        assert_eq!((t.requests, t.input_tokens, t.output_tokens), (Some(3), Some(110), Some(22)));
        assert_eq!((t.cost, t.unreported_requests, t.unpriced_requests), (Some(0.75), 1, 1));
        assert!(t.line().contains("3 requests, 110 in / 22 out tokens (1 requests without counts), cost $0.7500 (partial, as reported)"), "{}", t.line());
        let mut s = Totals::default();
        s.add_seconds(5);
        assert!(s.line().starts_with("requests not reported, tokens not reported, cost not reported, 5s"), "{}", s.line());
    }

    #[test]
    fn values_out_of_range_are_refused_and_never_added() {
        let mut t = Totals::default();
        t.add(&Reported { requests: Some(2), input_tokens: Some(u64::MAX), output_tokens: Some(5), cost: Some(f64::NAN), model: None });
        assert_eq!((t.requests, t.input_tokens, t.output_tokens, t.cost, t.refused), (Some(2), None, Some(5), None, 1));
        t.add(&Reported { cost: Some(-1.0), ..Default::default() });
        t.add(&Reported { cost: Some(f64::INFINITY), ..Default::default() });
        t.add(&Reported { cost: Some(MAX_COST + 1.0), ..Default::default() });
        t.add(&Reported { requests: Some(MAX_REQUESTS + 1), ..Default::default() });
        assert_eq!((t.cost, t.requests, t.refused), (None, Some(2), 5));
        assert!(t.line().contains("5 values refused"));
        t.add(&Reported { cost: Some(MAX_COST), input_tokens: Some(MAX_TOKENS), ..Default::default() });
        assert_eq!((t.cost, t.input_tokens), (Some(MAX_COST), Some(MAX_TOKENS)));
        // The sums saturate.
        t.add(&Reported { input_tokens: Some(MAX_TOKENS), ..Default::default() });
        let mut big = Totals { input_tokens: Some(u64::MAX), ..Default::default() };
        big.add(&Reported { input_tokens: Some(1), ..Default::default() });
        assert_eq!(big.input_tokens, Some(u64::MAX));
    }

    #[test]
    fn json_is_camel_case_with_null_for_not_reported() {
        let v = serde_json::to_value(Totals::default()).unwrap();
        assert!(v["requests"].is_null() && v["inputTokens"].is_null() && v["cost"].is_null() && v["seconds"] == 0, "{v}");
        let back: Totals = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(back.is_empty());
    }
}
