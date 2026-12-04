//! The conditions of a rule on the owner's position (markets.md section 14.5), pure: the gain of the position at a price, or the distance from the
//! stop he set. Amounts are integers (`amount.rs`); the only float is the percent, one f64 of an exact ratio. The words of a reading carry what the
//! alert may carry (14.5) and no quantity, cost or total.

use super::amount;
use super::holdings::Pos;
use super::measure::{Pt, Reading};
use super::rules::{Condition, Rule};
use super::texts::price;

fn pct(x: f64) -> String {
    format!("{x:.1}")
}

/// The reading of a position rule at the price of `cur`.
pub fn reading(cur: &Pt, rule: &Rule, pos: &Pos) -> Result<Reading, String> {
    let t = rule.ticker.as_str();
    let p = amount::from_price(cur.close).ok_or("there is no usable price")?;
    let (_, gain) = pos.at(p);
    let v = rule.value;
    match rule.condition {
        Condition::PositionGainPct => {
            let g = pos.gain_pct(gain);
            let fired = if v > 0.0 { g >= v } else { g <= v };
            Ok(Reading { fired, value: g, text: format!("{t}: your position is {} % {} its cost", pct(g.abs()), if gain < 0 { "below" } else { "above" }) })
        }
        Condition::PositionGainMoney => {
            let want = (v.abs() * amount::SCALE as f64).round() as i128 * i128::from(amount::SCALE);
            let fired = if v > 0.0 { gain >= want } else { gain <= -want };
            Ok(Reading { fired, value: gain as f64 / 1e16, text: format!("{t}: your position is {} {} {} its cost", amount::money16(gain.abs()), pos.currency, if gain < 0 { "below" } else { "above" }) })
        }
        Condition::StopDistance => {
            let stop = pos.stop.ok_or_else(|| format!("you set no stop for {t}"))?;
            let hundredths = (v * 100.0).round() as i128;
            let fired = i128::from(p) * 10_000 <= i128::from(stop) * (10_000 + hundredths);
            let d = (p - stop) as f64 / stop as f64 * 100.0;
            let text = if p <= stop { format!("{t} {} is {} % under your stop {}", price(cur.close), pct(d.abs()), price(stop as f64 / amount::SCALE as f64)) } else { format!("{t} {} is {} % above your stop {}", price(cur.close), pct(d), price(stop as f64 / amount::SCALE as f64)) };
            Ok(Reading { fired, value: d, text })
        }
        _ => Err("not a rule on a position".into()),
    }
}

/// Why a rule on a position cannot be read when there is none.
pub fn none(ticker: &str) -> String {
    format!("you hold no {ticker}, so a rule on your position has nothing to read")
}
