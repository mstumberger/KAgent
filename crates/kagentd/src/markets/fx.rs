//! Holdings totals in one currency (markets.md section 14.11), with the ECB euro foreign exchange reference rates (`plans/facts-ecb-rates.md`).
//! Off until the owner turns it on (`settings.markets.fx.enabled`). The file the ECB sends is untrusted data: a size limit, no entity or DTD, only
//! `Cube` elements with an ISO code and a decimal rate are read, and what does not fit is dropped or refuses the whole file. A rate that is missing
//! or too old gives `unknown`, never a guessed total: nothing here has a fallback rate.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::amount::{self, SCALE};
use super::holdings::{one_decimal, Total};
use super::Markets;

/// The daily file of the ECB (the page says the rates are for information, not for transactions).
pub const ECB_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
/// The most bytes of the file that are read (the real file is under 2 KB).
pub const MAX_BYTES: usize = 64 * 1024;
/// A rate older than this many days is not used: the ECB publishes on working days, so a long weekend or two holidays still fit.
pub const MAX_AGE_DAYS: i64 = 5;
/// The file is fetched again after this long (it changes once a working day, around 16:00 CET).
pub const REFETCH_SECS: i64 = 6 * 3600;
/// After a failure the next try waits this long.
pub const RETRY_SECS: i64 = 1800;
const MAX_RATES: usize = 100;
const KEY: &str = "fx.rates";
const TRY_KEY: &str = "fx.try";

/// The rates of one day: units of a currency for one euro, as counts of 10^-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rates {
    pub date: chrono::NaiveDate,
    pub per_eur: BTreeMap<String, i64>,
}

/// The text between `attr='` and the next quote (either kind) in `tag`, or none.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let end = rest[1..].find(quote)?;
    Some(&rest[1..1 + end])
}

fn iso(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

/// Read the daily file. Untrusted: more than `MAX_BYTES`, a DTD or an entity, a date that is not a day, no rate, a rate that is not a decimal above 0
/// with at most 8 decimals, a code that is not three capital letters, or more than 100 rates refuses the whole file.
pub fn parse_ecb(text: &str) -> Result<Rates, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("the file is over {} KB: not read", MAX_BYTES / 1024));
    }
    if text.contains("<!DOCTYPE") || text.contains("<!ENTITY") || text.contains("<!doctype") {
        return Err("the file has a DTD or an entity: not read".into());
    }
    let mut date = None;
    let mut per_eur = BTreeMap::new();
    let mut rest = text;
    while let Some(at) = rest.find("<Cube") {
        rest = &rest[at + 5..];
        let end = rest.find('>').ok_or("a Cube element is not closed")?;
        let tag = &rest[..end];
        if let Some(day) = attr(tag, "time") {
            if date.is_some() {
                return Err("the file has more than one day: only the daily file is read".into());
            }
            date = Some(chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| "the date of the rates is not a day")?);
        } else if let (Some(code), Some(rate)) = (attr(tag, "currency"), attr(tag, "rate")) {
            if !iso(code) {
                return Err("a currency code is not three capital letters".into());
            }
            let n = amount::parse(rate).filter(|n| *n > 0 && *n <= 1_000_000 * SCALE).ok_or("a rate is not a decimal above 0")?;
            if per_eur.insert(code.to_string(), n).is_some() {
                return Err("a currency appears twice".into());
            }
            if per_eur.len() > MAX_RATES {
                return Err("more rates than any ECB file has".into());
            }
        }
        rest = &rest[end..];
    }
    let date = date.ok_or("the file has no date")?;
    if per_eur.is_empty() {
        return Err("the file has no rate".into());
    }
    Ok(Rates { date, per_eur })
}

/// `v * num / den`, with the sign kept, rounded half away from zero, or `None` when it does not fit.
fn mul_div(v: i128, num: i128, den: i128) -> Option<i128> {
    let neg = v < 0;
    let a = v.checked_abs()?;
    let (q, r) = (a / den, a % den);
    let whole = q.checked_mul(num)?;
    let part = r.checked_mul(num)?.checked_add(den / 2)? / den;
    let out = whole.checked_add(part)?;
    Some(if neg { -out } else { out })
}

impl Rates {
    /// The rate of `code` per euro (the euro itself is 1).
    fn of(&self, code: &str) -> Option<i64> {
        if code == "EUR" { Some(SCALE) } else { self.per_eur.get(code).copied() }
    }

    /// `amount` (10^-16) of `from` in `to`, through the euro.
    pub fn convert(&self, amount: i128, from: &str, to: &str) -> Result<i128, String> {
        if from == to {
            return Ok(amount);
        }
        let (f, t) = (self.of(from).ok_or_else(|| format!("the ECB publishes no rate for {from}"))?, self.of(to).ok_or_else(|| format!("the ECB publishes no rate for {to}"))?);
        mul_div(amount, i128::from(t), i128::from(f)).ok_or_else(|| "the amount is too large to convert".to_string())
    }
}

/// The totals of every currency in one: what was counted, never what was guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub currency: String,
    pub positions: usize,
    pub counted: usize,
    pub cost: i128,
    pub value: i128,
    pub day_change: i128,
    /// The date of the rates used, when a rate was needed.
    pub rate_date: Option<chrono::NaiveDate>,
    /// `(currency, units of it per euro)` of the rates used.
    pub used: Vec<(String, i64)>,
}

impl Converted {
    pub fn json(&self) -> Value {
        let gain = self.value - self.cost;
        json!({"currency": self.currency, "positions": self.positions, "counted": self.counted, "notCounted": self.positions - self.counted, "cost": amount::money16(self.cost),
               "value": amount::money16(self.value), "gain": amount::money16(gain), "gainPct": (self.cost > 0).then(|| one_decimal(gain as f64 / self.cost as f64 * 100.0)), "dayChange": amount::money16(self.day_change),
               "rateDate": self.rate_date.map(|d| d.to_string()), "rates": self.used.iter().map(|(c, r)| json!({"currency": c, "perEur": amount::fmt(*r)})).collect::<Vec<_>>()})
    }
}

/// The view of the conversion: `None` while it is off, else the total or why there is none.
pub enum View {
    Total(Converted),
    Unknown { currency: String, why: String },
}

impl View {
    pub fn json(&self) -> Value {
        match self {
            View::Total(c) => json!({"enabled": true, "currency": c.currency, "total": c.json(), "unknown": null}),
            View::Unknown { currency, why } => json!({"enabled": true, "currency": currency, "total": null, "unknown": why}),
        }
    }
}

/// The total in `target` of the per-currency `totals`, with `rates` (none: none fetched).
pub fn convert_totals(totals: &[Total], target: &str, rates: Option<&Rates>, today: chrono::NaiveDate) -> View {
    let unknown = |why: String| View::Unknown { currency: target.to_string(), why };
    let mut out = Converted { currency: target.to_string(), positions: 0, counted: 0, cost: 0, value: 0, day_change: 0, rate_date: None, used: Vec::new() };
    if totals.is_empty() {
        return View::Total(out);
    }
    let needs = totals.iter().any(|t| t.currency != target);
    if needs {
        let Some(rates) = rates else { return unknown("no ECB rate has been fetched yet, so there is no total in one currency".into()) };
        let age = (today - rates.date).num_days();
        if age > MAX_AGE_DAYS {
            return unknown(format!("the last ECB rate is of {}, {age} days old: a total is not made from a rate that old", rates.date));
        }
        if age < -1 {
            return unknown(format!("the ECB rate is dated {}, in the future: not used", rates.date));
        }
        out.rate_date = Some(rates.date);
        for t in totals.iter().filter(|t| t.currency != target) {
            for code in [t.currency, target] {
                if let Some(r) = rates.of(code).filter(|_| code != "EUR") {
                    if !out.used.iter().any(|(c, _)| c.as_str() == code) {
                        out.used.push((code.to_string(), r));
                    }
                }
            }
        }
    }
    for t in totals {
        let step = |x: i128| match rates {
            Some(r) => r.convert(x, t.currency, target),
            None => Ok(x),
        };
        let (cost, value, day) = match (step(t.cost), step(t.value), step(t.day_change)) {
            (Ok(c), Ok(v), Ok(d)) => (c, v, d),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return unknown(e),
        };
        out.positions += t.positions;
        out.counted += t.counted;
        out.cost += cost;
        out.value += value;
        out.day_change += day;
    }
    View::Total(out)
}

impl Markets {
    /// The rates last stored, if any.
    pub fn fx_rates(&self) -> Option<(Rates, i64)> {
        let text = self.store.meta(KEY)?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let fetched = v["fetched"].as_i64()?;
        let rates = parse_ecb(&stored_xml(&v)?).ok()?;
        Some((rates, fetched))
    }

    /// The holdings' totals in one currency, or `None` while the owner has not turned it on.
    pub fn fx_view(&self, totals: &[Total]) -> Option<View> {
        let cfg = self.config().fx;
        if !cfg.enabled {
            return None;
        }
        let today = self.clock.local(self.clock.now()).date();
        let rates = self.fx_rates().map(|(r, _)| r);
        Some(convert_totals(totals, &cfg.currency, rates.as_ref(), today))
    }

    /// Fetch the daily file when it is on and due. A failure is kept as a word and tried again after `RETRY_SECS`; the stored rates stay as they were
    /// (and are refused by `convert_totals` once they are too old).
    pub async fn fx_refresh(&self) {
        if !self.config().fx.enabled {
            return;
        }
        let now = self.clock.now();
        let fetched = self.fx_rates().map(|(_, at)| at);
        if fetched.is_some_and(|at| now - at < REFETCH_SECS) {
            return;
        }
        if self.store.meta(TRY_KEY).and_then(|t| t.parse::<i64>().ok()).is_some_and(|at| now - at < RETRY_SECS) {
            return;
        }
        let _ = self.store.set_meta(TRY_KEY, &now.to_string());
        let url = self.fx_url.get().cloned().unwrap_or_else(|| ECB_URL.to_string());
        let answer = match self.reader.transport.send(crate::web::Request::get(&url)).await {
            Ok(a) if (200..300).contains(&a.status) => a,
            Ok(a) => return tracing::warn!("markets: the ECB rates answered {}", a.status),
            Err(f) => return tracing::warn!("markets: the ECB rates could not be fetched: {f}"),
        };
        let body = match answer.body(MAX_BYTES).await {
            Ok(b) => b,
            Err(f) => return tracing::warn!("markets: the ECB file was not read: {f}"),
        };
        let text = String::from_utf8_lossy(&body).to_string();
        match parse_ecb(&text) {
            Ok(_) => {
                let _ = self.store.set_meta(KEY, &json!({"fetched": now, "xml": text}).to_string());
            }
            Err(why) => tracing::warn!("markets: the ECB file was refused: {why}"),
        }
    }
}

fn stored_xml(v: &Value) -> Option<String> {
    v["xml"].as_str().map(str::to_string)
}
