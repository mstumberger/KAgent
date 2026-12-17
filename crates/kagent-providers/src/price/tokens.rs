//! What a chat model's tokens cost (spend.md section 1, usage.md section 9): a price per million tokens for each part of a request,
//! in one currency, and the cost of a request from its usage. The money arithmetic is `price.rs`'s (whole micro-units, decimal text).
//! Nothing here knows a real price: an amount is what the owner typed, what a template ships (from the provider's documentation) or
//! what a provider's own list said.

use serde::{Deserialize, Serialize};

use super::{check_currency, format_micro, parse_micro};

/// A price per million tokens: `input` for the uncached part of the prompt, `output` for the answer, and the two cache parts. A cache
/// part with no price of its own is charged at the input price (the cautious side: a write costs more than the input on Anthropic, a
/// read less). Kept as `{"inputPerMTok": "8.00", "outputPerMTok": "40.00", "cacheReadPerMTok": "0.20", "cacheWritePerMTok": "10.00",
/// "currency": "USD"}`; the two cache fields may be left out. An unknown field is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct TokenPrice {
    /// Micro-units of the currency per million tokens.
    pub input: i64,
    pub output: i64,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    pub currency: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    #[serde(rename = "inputPerMTok")]
    input: String,
    #[serde(rename = "outputPerMTok")]
    output: String,
    #[serde(rename = "cacheReadPerMTok", default, skip_serializing_if = "Option::is_none")]
    cache_read: Option<String>,
    #[serde(rename = "cacheWritePerMTok", default, skip_serializing_if = "Option::is_none")]
    cache_write: Option<String>,
    currency: String,
}

impl TryFrom<Wire> for TokenPrice {
    type Error = String;
    fn try_from(w: Wire) -> Result<Self, String> {
        let part = |name: &str, text: &str| parse_micro(text).map_err(|e| format!("{name}: {e}"));
        Ok(Self {
            input: part("inputPerMTok", &w.input)?,
            output: part("outputPerMTok", &w.output)?,
            cache_read: w.cache_read.as_deref().map(|t| part("cacheReadPerMTok", t)).transpose()?,
            cache_write: w.cache_write.as_deref().map(|t| part("cacheWritePerMTok", t)).transpose()?,
            currency: check_currency(&w.currency)?,
        })
    }
}

impl From<TokenPrice> for Wire {
    fn from(p: TokenPrice) -> Self {
        Wire { input: format_micro(p.input), output: format_micro(p.output), cache_read: p.cache_read.map(format_micro), cache_write: p.cache_write.map(format_micro), currency: p.currency }
    }
}

/// The tokens of one answered request, by how they are billed. `input` is the whole prompt (usage.md section 2: the cached parts are in
/// it), so the uncached part is what is left after the two cache parts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenCount {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
}

impl TokenCount {
    /// The part of the prompt billed at the input price.
    pub fn uncached(&self) -> u64 {
        self.input.saturating_sub(self.cache_read).saturating_sub(self.cache_write)
    }
}

/// `tokens` at `per_m` micro-units per million tokens, in micro-units (not rounded: the sum is).
fn part(tokens: u64, per_m: i64) -> i128 {
    i128::from(tokens) * i128::from(per_m)
}

/// A sum of parts in micro-units times a million, rounded up to a whole micro-unit.
fn whole(sum: i128) -> i64 {
    i64::try_from((sum + 999_999) / 1_000_000).unwrap_or(i64::MAX)
}

impl TokenPrice {
    /// A price from the four amounts as decimal text (the cache parts may be empty: no price of their own).
    pub fn new(input: &str, output: &str, cache_read: Option<&str>, cache_write: Option<&str>, currency: &str) -> Result<Self, String> {
        Wire { input: input.into(), output: output.into(), cache_read: cache_read.map(Into::into), cache_write: cache_write.map(Into::into), currency: currency.into() }.try_into()
    }

    /// What a request cost: each part at its price, summed and rounded up to a micro-unit.
    pub fn cost(&self, t: &TokenCount) -> i64 {
        let read = self.cache_read.unwrap_or(self.input);
        let write = self.cache_write.unwrap_or(self.input);
        whole(part(t.uncached(), self.input) + part(t.cache_read, read) + part(t.cache_write, write) + part(t.output, self.output))
    }

    /// What `tokens` of prompt cost with no cache hit: the estimate the spend guard asks with (spend.md section 3).
    pub fn input_cost(&self, tokens: u64) -> i64 {
        whole(part(tokens, self.input))
    }

    /// A price from a provider's list (USD per million tokens as numbers, `ModelDetails`): none when either is missing, negative or not finite.
    pub fn of_list(input: Option<f64>, output: Option<f64>) -> Option<Self> {
        let micro = |v: f64| (v.is_finite() && (0.0..=1_000_000.0).contains(&v)).then(|| (v * 1_000_000.0).round() as i64);
        Some(Self { input: micro(input?)?, output: micro(output?)?, cache_read: None, cache_write: None, currency: "USD".into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fable() -> TokenPrice {
        // From documentation, not recorded (plans/facts-anthropic-caching.md, "Prices"): claude-fable-5-2.
        TokenPrice::new("8.00", "40.00", Some("0.20"), Some("10.00"), "USD").unwrap()
    }

    #[test]
    fn a_request_costs_each_part_at_its_price() {
        // 250,000 prompt tokens of which 200,000 read and 40,000 written, 1,000 out.
        let t = TokenCount { input: 250_000, cache_read: 200_000, cache_write: 40_000, output: 1_000 };
        assert_eq!(t.uncached(), 10_000);
        // 10,000 x 8 + 200,000 x 0.20 + 40,000 x 10 + 1,000 x 40 = 80,000 + 40,000 + 400,000 + 40,000 = 560,000 micro-USD per million.
        assert_eq!(fable().cost(&t), 560_000, "0.56 USD");
        // The incident's request: 250,000 tokens with no cache at all, 1,000 out: 2.04 USD.
        assert_eq!(fable().cost(&TokenCount { input: 250_000, output: 1_000, ..Default::default() }), 2_040_000);
        assert_eq!(fable().input_cost(250_000), 2_000_000, "the guard's estimate: no cache hit");
    }

    #[test]
    fn a_cache_part_without_a_price_is_charged_at_the_input_price_and_a_part_of_a_micro_unit_rounds_up() {
        let p = TokenPrice::new("2.00", "10.00", None, None, "EUR").unwrap();
        assert_eq!(p.cost(&TokenCount { input: 1_000, cache_read: 500, cache_write: 500, output: 0 }), 2_000);
        assert_eq!(p.input_cost(1), 2, "2 micro-units for one token");
        assert_eq!(TokenPrice::new("0.10", "0.50", None, None, "USD").unwrap().input_cost(1), 1, "0.1 micro-units rounds up to one");
        assert_eq!(p.cost(&TokenCount::default()), 0);
    }

    #[test]
    fn the_wire_form_round_trips_and_refuses_unknown_fields_and_bad_amounts() {
        let raw = r#"{"inputPerMTok":"8.00","outputPerMTok":"40.00","cacheReadPerMTok":"0.20","cacheWritePerMTok":"10.00","currency":"USD"}"#;
        let p: TokenPrice = serde_json::from_str(raw).unwrap();
        assert_eq!(p, fable());
        assert_eq!(serde_json::to_string(&p).unwrap(), raw);
        let short: TokenPrice = serde_json::from_str(r#"{"inputPerMTok":"1","outputPerMTok":"2","currency":"EUR"}"#).unwrap();
        assert_eq!((short.cache_read, short.cache_write), (None, None));
        assert_eq!(serde_json::to_string(&short).unwrap(), r#"{"inputPerMTok":"1.00","outputPerMTok":"2.00","currency":"EUR"}"#);
        for bad in [
            r#"{"inputPerMTok":"8","outputPerMTok":"40","currency":"USD","perRequest":"1"}"#,
            r#"{"inputPerMTok":"-8","outputPerMTok":"40","currency":"USD"}"#,
            r#"{"inputPerMTok":"8","currency":"USD"}"#,
            r#"{"inputPerMTok":"8","outputPerMTok":"40","currency":"usd"}"#,
            r#"{"inputPerMTok":8,"outputPerMTok":"40","currency":"USD"}"#,
        ] {
            assert!(serde_json::from_str::<TokenPrice>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_list_price_needs_both_numbers() {
        assert_eq!(TokenPrice::of_list(Some(3.0), Some(15.0)).map(|p| (p.input, p.output, p.currency)), Some((3_000_000, 15_000_000, "USD".to_string())));
        assert_eq!(TokenPrice::of_list(Some(0.0), Some(0.0)).map(|p| p.input), Some(0), "a free model of the list is a price of nothing");
        assert!(TokenPrice::of_list(Some(3.0), None).is_none() && TokenPrice::of_list(Some(-1.0), Some(1.0)).is_none() && TokenPrice::of_list(Some(f64::NAN), Some(1.0)).is_none());
    }
}
