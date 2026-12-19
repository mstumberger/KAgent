//! Prices of media calls (media.md section 8.1): money as whole micro-units, a price as a unit and a decimal amount in one currency, and the
//! estimate arithmetic. Nothing here knows a real price: an amount is what the owner typed or what a provider's list said. The price of a
//! chat model's tokens is `tokens.rs` (spend.md section 1), on the same money arithmetic.

#[path = "price/tokens.rs"]
pub mod tokens;
pub use tokens::{TokenCount, TokenPrice};

use serde::{Deserialize, Serialize};

/// One unit of a currency is this many micro-units.
pub const MICRO: i64 = 1_000_000;
/// The largest amount that can be set: one million units.
pub const MAX_AMOUNT_MICRO: i64 = 1_000_000 * MICRO;

/// What a price counts (media.md section 8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Each picture made.
    Image,
    /// Each million pixels of the pictures made.
    Megapixel,
    /// Each second of audio heard, or of video made.
    Second,
    /// Each 1000 characters spoken.
    Kchars,
    /// Each call.
    Request,
}

/// What a call of a tool is made of, for the estimate. A field the tool does not know stays `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Quantity {
    /// Pictures made.
    pub images: u64,
    /// Pixels of all the pictures made together.
    pub pixels: Option<u64>,
    /// Milliseconds of audio, rounded up.
    pub millis: Option<u64>,
    /// Characters spoken.
    pub chars: Option<u64>,
}

/// A price: `amount` of `currency` for each `unit`. Kept as `{"unit": "image", "amount": "0.04", "currency": "USD"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Price {
    pub unit: Unit,
    /// Micro-units of the currency.
    pub micro: i64,
    pub currency: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    unit: Unit,
    amount: String,
    currency: String,
}

impl TryFrom<Wire> for Price {
    type Error = String;
    fn try_from(w: Wire) -> Result<Self, String> {
        Price::new(w.unit, &w.amount, &w.currency)
    }
}

impl From<Price> for Wire {
    fn from(p: Price) -> Self {
        Wire { unit: p.unit, amount: format_micro(p.micro), currency: p.currency }
    }
}

impl Price {
    pub fn new(unit: Unit, amount: &str, currency: &str) -> Result<Self, String> {
        Ok(Self { unit, micro: parse_micro(amount)?, currency: check_currency(currency)? })
    }

    /// The cost of `q` in micro-units, rounded up; `None` when the quantity this price needs is not known.
    pub fn cost(&self, q: &Quantity) -> Option<i64> {
        let amount = i128::from(self.micro);
        let up = |n: i128, d: i128| (n + d - 1) / d;
        let total = match self.unit {
            Unit::Image => i128::from(q.images) * amount,
            Unit::Megapixel => up(i128::from(q.pixels?) * amount, 1_000_000),
            Unit::Second => up(i128::from(q.millis?) * amount, 1000),
            Unit::Kchars => up(i128::from(q.chars?) * amount, 1000),
            Unit::Request => amount,
        };
        Some(i64::try_from(total).unwrap_or(i64::MAX))
    }

    /// The units a tool can use: `create_image` image and megapixel, `create_audio` kchars and request, `transcribe` second and request,
    /// `create_video` second and request, `create_music` request and second (media.md sections 8.1 and 9.3).
    pub fn fits(&self, tool: &str) -> bool {
        match tool {
            "create_image" => matches!(self.unit, Unit::Image | Unit::Megapixel),
            "create_audio" => matches!(self.unit, Unit::Kchars | Unit::Request),
            "transcribe" | "create_video" | "create_music" => matches!(self.unit, Unit::Second | Unit::Request),
            _ => false,
        }
    }
}

/// `0.04` as micro-units: digits with at most 6 decimals, from 0 to 1 000 000. No sign, no exponent, no separators.
pub fn parse_micro(text: &str) -> Result<i64, String> {
    let t = text.trim();
    let (whole, frac) = t.split_once('.').unwrap_or((t, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(frac) || whole.len() > 7 {
        return Err(format!("'{t}' is not an amount: digits with up to 6 decimals, like 0.04"));
    }
    if frac.len() > 6 {
        return Err(format!("'{t}' has more than 6 decimals"));
    }
    let whole: i64 = whole.parse().map_err(|_| format!("'{t}' is not an amount"))?;
    let frac: i64 = format!("{frac:0<6}").parse().map_err(|_| format!("'{t}' is not an amount"))?;
    let micro = whole * MICRO + frac;
    if micro > MAX_AMOUNT_MICRO {
        return Err(format!("'{t}' is more than 1000000"));
    }
    Ok(micro)
}

/// micro-units as text: at least 2 decimals, at most 6, trailing zeros after the second cut (`0.04`, `2.00`, `0.000125`).
pub fn format_micro(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let m = micro.unsigned_abs();
    let (whole, frac) = (m / MICRO as u64, m % MICRO as u64);
    let mut f = format!("{frac:06}");
    while f.len() > 2 && f.ends_with('0') {
        f.pop();
    }
    format!("{sign}{whole}.{f}")
}

/// A currency code: three capital ASCII letters.
pub fn check_currency(code: &str) -> Result<String, String> {
    let c = code.trim();
    if c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(c.to_string())
    } else {
        Err(format!("'{c}' is not a currency code: three capital letters like USD or EUR"))
    }
}

/// `0.04 USD`.
pub fn money(micro: i64, currency: &str) -> String {
    format!("{} {currency}", format_micro(micro))
}

#[cfg(test)]
#[path = "price/tests.rs"]
mod tests;
