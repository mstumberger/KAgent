//! The holdings as the `market` tool gives them (markets.md section 14.7): facts and numbers, sealed, the owner's notes quoted. Only the tool's
//! `holdings` action reads this; no other text of market watch holds an amount of a position.

use serde_json::Value;

use super::guard::{quote, seal};
use super::fx;
use super::holdings::{totals, View};
use super::Markets;

fn age(secs: i64) -> String {
    match secs {
        s if s >= 86_400 => format!("{} day{}", s / 86_400, if s / 86_400 == 1 { "" } else { "s" }),
        s if s >= 3600 => format!("{} hours", s / 3600),
        s => format!("{} minutes", (s / 60).max(0)),
    }
}

fn signed(s: &str) -> String {
    if s.starts_with('-') { s.to_string() } else { format!("+{s}") }
}

fn line(v: &View) -> String {
    let j = v.json();
    let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
    let cur = v.pos.currency;
    let mut out = format!("- {}: {} held, average price {cur} {}, cost {cur} {}", v.pos.ticker, s("quantity"), s("avgPrice"), s("cost"));
    match (v.price, v.age) {
        (None, _) => out.push_str("; no price yet, so no value or gain"),
        (Some(_), age_secs) => {
            let as_of = if v.current { String::new() } else { format!(" as of {} ago, not current", age(age_secs.unwrap_or(0))) };
            out.push_str(&format!("; price {} ({} old{}); value {cur} {}{as_of}, gain {cur} {} ({} %)", s("price"), age(age_secs.unwrap_or(0)), if v.delayed { ", delayed" } else { "" }, s("value"), signed(&s("gain")), signed(&format!("{:.1}", j["gainPct"].as_f64().unwrap_or(0.0)))));
            if let Some(d) = j["dayChange"].as_str() {
                out.push_str(&format!("; day change {cur} {}", signed(d)));
            }
        }
    }
    if let Some(stop) = j["stop"].as_str() {
        out.push_str(&format!("; your stop {stop}{}", j["stopDistancePct"].as_f64().map(|d| format!(" ({d:+.1} % from the price)")).unwrap_or_default()));
    }
    for l in &v.lots {
        let date = if l.date.is_empty() { "no date".to_string() } else { l.date.clone() };
        let note = if l.note.is_empty() { String::new() } else { format!(" {}", quote(&l.note)) };
        out.push_str(&format!("\n  lot {date}: {} at {}{note}", super::amount::fmt(l.qty), super::amount::fmt(l.price)));
    }
    out
}

impl Markets {
    pub fn holdings_text(&self) -> String {
        let views = self.positions();
        if views.is_empty() {
            return seal("The owner has typed in no holdings. He does that on the Markets page.", "the lots you typed in");
        }
        let mut out = format!("The owner's holdings, typed in by him ({} position{}):\n{}", views.len(), if views.len() == 1 { "" } else { "s" }, views.iter().map(line).collect::<Vec<_>>().join("\n"));
        let all = totals(&views);
        for t in &all {
            let j: Value = t.json();
            let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
            out.push_str(&format!("\nTotal in {}: {} of {} positions have a current price; for those cost {}, value {}, gain {}{}, day change {}.{}", t.currency, t.counted, t.positions, s("cost"), s("value"), signed(&s("gain")), j["gainPct"].as_f64().map(|p| format!(" ({} %)", signed(&format!("{p:.1}")))).unwrap_or_default(), signed(&s("dayChange")), if t.counted < t.positions { format!(" {} without a current price are not in it.", t.positions - t.counted) } else { String::new() }));
        }
        match self.fx_view(&all) {
            None => out.push_str("\nNo currency is converted: each currency has its own total."),
            Some(fx::View::Unknown { currency, why }) => out.push_str(&format!("\nTotal in {currency}: unknown, {why}. The totals above are per currency and none is converted.")),
            Some(fx::View::Total(c)) => {
                let j = c.json();
                let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
                let source = match c.rate_date {
                    Some(d) => format!("calculated by KAgent from the euro reference rates of the European Central Bank of {d}, for information only"),
                    None => "no conversion was needed".to_string(),
                };
                out.push_str(&format!("\nTotal in {} ({source}): {} of {} positions have a current price; for those cost {}, value {}, gain {}, day change {}.", c.currency, c.counted, c.positions, s("cost"), s("value"), signed(&s("gain")), signed(&s("dayChange"))));
            }
        }
        seal(&out, "the lots you typed in and the last quotes stored")
    }
}
