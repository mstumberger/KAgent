//! Amounts of holdings (markets.md section 14.1 and 14.2): a quantity or a price is an integer count of 10^-8 (`i64`), a cost, a value and a gain are
//! the exact product in 10^-16 (`i128`). Typed text is parsed strictly; money is rounded half away from zero, once, at the end.

pub const SCALE: i64 = 100_000_000;
/// The largest quantity or price: one billion units.
pub const MAX_UNITS: i64 = 1_000_000_000;
/// 10^-16 per cent.
const CENT: i128 = 100_000_000_000_000;

/// A decimal text as a count of 10^-8: digits with at most one point and at most 8 decimals; no sign, exponent, comma or unit. `None` for anything else.
pub fn parse(text: &str) -> Option<i64> {
    let t = text.trim();
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, f),
        None => (t, ""),
    };
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && frac.is_empty()) || !digits(whole) || !digits(frac) || frac.len() > 8 || whole.len() > 12 || (whole.is_empty() && t.starts_with('.') && frac.is_empty()) {
        return None;
    }
    let w: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let f: i64 = if frac.is_empty() { 0 } else { format!("{frac:0<8}").parse().ok()? };
    w.checked_mul(SCALE)?.checked_add(f)
}

/// The count of 10^-8 as text: at least 2 and at most 8 decimals, trailing zeros trimmed down to 2.
pub fn fmt(n: i64) -> String {
    let neg = n < 0;
    let a = n.unsigned_abs();
    let mut frac = format!("{:08}", a % SCALE as u64);
    while frac.len() > 2 && frac.ends_with('0') {
        frac.pop();
    }
    format!("{}{}.{frac}", if neg { "-" } else { "" }, a / SCALE as u64)
}

/// The price of a source (f64) as a count of 10^-8, or `None` when it is not a finite price above 0 that fits.
pub fn from_price(p: f64) -> Option<i64> {
    if !p.is_finite() || p <= 0.0 || p > MAX_UNITS as f64 {
        return None;
    }
    let n = (p * SCALE as f64).round() as i64;
    (n > 0).then_some(n)
}

/// `x` (10^-16) rounded half away from zero to cents.
pub fn cents(x: i128) -> i128 {
    let half = CENT / 2;
    if x >= 0 { (x + half) / CENT } else { -((-x + half) / CENT) }
}

/// Cents as `1,234.50` with a sign for a negative amount.
pub fn money(c: i128) -> String {
    let a = c.unsigned_abs();
    let whole = (a / 100).to_string();
    let mut out = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{}{out}.{:02}", if c < 0 { "-" } else { "" }, a % 100)
}

/// An amount in 10^-16 as text of money (rounded once).
pub fn money16(x: i128) -> String {
    money(cents(x))
}

/// The amount per unit: `cost` (10^-16) over `qty` (10^-8) in 10^-8, rounded half away from zero.
pub fn per_unit(cost: i128, qty: i64) -> i64 {
    if qty <= 0 {
        return 0;
    }
    let q = i128::from(qty);
    ((cost + q / 2) / q) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers_keep_eight_decimals_and_refuse_everything_else() {
        assert_eq!(parse("0.00012345"), Some(12_345));
        assert_eq!(parse("1.5"), Some(150_000_000));
        assert_eq!(parse(" 42 "), Some(42 * SCALE));
        assert_eq!(parse(".5"), Some(50_000_000));
        assert_eq!(parse("5."), Some(5 * SCALE));
        for bad in ["", ".", "-1", "+1", "1e-7", "1,000", "1 000", "NaN", "inf", "0.123456789", "1.2.3", "1usd", "٣", "1234567890123"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn amounts_are_written_with_two_to_eight_decimals() {
        assert_eq!(fmt(150_000_000), "1.50");
        assert_eq!(fmt(12_345), "0.00012345");
        assert_eq!(fmt(4_000_000_000_000), "40000.00");
        assert_eq!(fmt(-50_000_000), "-0.50");
    }

    #[test]
    fn money_rounds_half_away_from_zero_once() {
        let x = 5 * CENT / 10; // half a cent
        assert_eq!(cents(x), 1);
        assert_eq!(cents(-x), -1);
        assert_eq!(cents(x - 1), 0);
        assert_eq!(money(123_456_789), "1,234,567.89");
        assert_eq!(money(-5), "-0.05");
        assert_eq!(money16(-500 * CENT), "-5.00");
    }

    #[test]
    fn a_price_of_a_source_becomes_an_integer_once() {
        assert_eq!(from_price(59_654.9), Some(5_965_490_000_000));
        assert_eq!(from_price(0.0), None);
        assert_eq!(from_price(-1.0), None);
        assert_eq!(from_price(f64::NAN), None);
        assert_eq!(from_price(f64::INFINITY), None);
        assert_eq!(per_unit(3 * 10_000_000_000_000_000, 2 * SCALE), 150_000_000);
    }
}
