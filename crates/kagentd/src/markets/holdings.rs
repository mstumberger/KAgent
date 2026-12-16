//! Holdings the owner types in (markets.md section 14): lots, the position made of them, its value and gain against the last quote, the totals per
//! quote currency, and who writes. Amounts are integers (`amount.rs`); no amount is ever logged. The owner's routes are `holdings_http.rs`.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::amount::{self, MAX_UNITS};
use super::evaluate::{FRESH, FRESH_DELAYED};
use super::prices::day_of;
use super::store_holdings::Lot;
use super::texts::currency;
use super::types::AssetClass;
use super::Markets;

pub const MAX_LOTS: usize = 500;
pub const MAX_PER_ASSET: usize = 50;
pub const NOTE_MAX: usize = 120;

/// What a rule on a position reads (14.5): the position as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Pos {
    pub ticker: String,
    pub currency: &'static str,
    /// 10^-8.
    pub qty: i64,
    /// 10^-16.
    pub cost: i128,
    /// 10^-8.
    pub stop: Option<i64>,
}

impl Pos {
    /// `(value, gain)` in 10^-16 at a price in 10^-8.
    pub fn at(&self, price: i64) -> (i128, i128) {
        let value = i128::from(self.qty) * i128::from(price);
        (value, value - self.cost)
    }

    /// The gain as a percent of the cost (one f64 of the exact ratio).
    pub fn gain_pct(&self, gain: i128) -> f64 {
        gain as f64 / self.cost as f64 * 100.0
    }
}

/// The fields of a lot as the owner sends them. Amounts are text; a JSON number is read through its own digits.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LotInput {
    #[serde(default)]
    pub ticker: String,
    #[serde(default)]
    pub quantity: Value,
    #[serde(default)]
    pub price: Value,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

fn amount_field(v: &Value, field: &str) -> Result<i64, String> {
    let sentence = || format!("{field} is a number above 0 with at most 8 decimals");
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(sentence()),
    };
    let n = amount::parse(&text).filter(|n| *n > 0).ok_or_else(sentence)?;
    if n > MAX_UNITS * amount::SCALE {
        return Err(format!("{field} is at most {MAX_UNITS}"));
    }
    Ok(n)
}

impl Markets {
    fn clean_lot(&self, input: &LotInput, ticker: &str) -> Result<Lot, String> {
        let qty = amount_field(&input.quantity, "quantity")?;
        let price = amount_field(&input.price, "price")?;
        let date = match input.date.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            None => String::new(),
            Some(d) => {
                let ok = super::measure::day_num(d).is_some() && d.len() == 10 && d <= day_of(self.clock.now()).as_str();
                if !ok {
                    return Err("date is a day like 2026-11-30, not in the future".into());
                }
                d.to_string()
            }
        };
        let note = input.note.as_deref().unwrap_or("").trim().to_string();
        if note.chars().count() > NOTE_MAX || note.chars().any(char::is_control) {
            return Err(format!("the note is at most {NOTE_MAX} characters without control characters"));
        }
        Ok(Lot { id: 0, ticker: ticker.into(), qty, price, date, note })
    }

    /// `POST /api/markets/holdings`: one lot more.
    pub fn add_lot(&self, input: LotInput) -> Result<Value, String> {
        let ticker = input.ticker.trim().trim_start_matches('$').to_uppercase();
        if !self.tickers().contains(&ticker) {
            return Err(format!("{} is not on the watchlist: add it in Settings -> Markets first", if ticker.is_empty() { "the asset" } else { &ticker }));
        }
        let lot = self.clean_lot(&input, &ticker)?;
        let all = self.store.lots();
        if all.len() >= MAX_LOTS {
            return Err(format!("at most {MAX_LOTS} lots"));
        }
        if all.iter().filter(|l| l.ticker == ticker).count() >= MAX_PER_ASSET {
            return Err(format!("at most {MAX_PER_ASSET} lots for one asset"));
        }
        self.store.add_lot(&lot).map_err(|_| "the lot could not be saved".to_string())?;
        self.position_json(&ticker)
    }

    /// `PUT /api/markets/holdings/lots/{id}`: the lot is replaced; its asset stays.
    pub fn update_lot(&self, id: i64, input: LotInput) -> Result<Value, String> {
        let old = self.store.lot(id).ok_or_else(|| format!("no lot {id}"))?;
        let given = input.ticker.trim().trim_start_matches('$').to_uppercase();
        if !given.is_empty() && given != old.ticker {
            return Err("a lot keeps its asset".into());
        }
        let mut lot = self.clean_lot(&input, &old.ticker)?;
        lot.id = id;
        self.store.replace_lot(&lot).map_err(|_| "the lot could not be saved".to_string())?;
        self.position_json(&old.ticker)
    }

    pub fn delete_lot(&self, id: i64) -> Result<(), String> {
        match self.store.delete_lot(id) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("no lot {id}")),
            Err(_) => Err("the lot could not be deleted".into()),
        }
    }

    pub fn delete_position(&self, ticker: &str) -> Result<(), String> {
        let t = ticker.trim().to_uppercase();
        match self.store.delete_position(&t) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("you hold no {t}")),
            Err(_) => Err("the position could not be deleted".into()),
        }
    }

    /// `PUT /api/markets/holdings/{ticker}/stop {stop}`: a price as text, or null to clear.
    pub fn set_stop(&self, ticker: &str, stop: &Value) -> Result<Value, String> {
        let t = ticker.trim().to_uppercase();
        if self.store.lots_of(&t).is_empty() {
            return Err(if stop.is_null() { format!("you hold no {t}") } else { "set a stop on a position you hold".into() });
        }
        let price = if stop.is_null() { None } else { Some(amount_field(stop, "stop")?) };
        self.store.set_stop(&t, price).map_err(|_| "the stop could not be saved".to_string())?;
        self.position_json(&t)
    }

    /// The position of `ticker` as a rule reads it (14.5), or none when there is no lot.
    pub fn position(&self, ticker: &str) -> Option<Pos> {
        let lots = self.store.lots_of(ticker);
        if lots.is_empty() {
            return None;
        }
        let class = self.watchlist().assets.iter().find(|a| a.ticker == ticker).map(|a| a.class).unwrap_or(AssetClass::Crypto);
        Some(Pos {
            ticker: ticker.into(),
            currency: currency(class),
            qty: lots.iter().map(|l| l.qty).sum(),
            cost: lots.iter().map(|l| i128::from(l.qty) * i128::from(l.price)).sum(),
            stop: self.store.stop(ticker),
        })
    }

    /// Every position with what the last quote says (14.2, 14.3), in ticker order.
    pub fn positions(&self) -> Vec<View> {
        let now = self.clock.now();
        let rows = self.rows();
        let mut tickers: Vec<String> = self.store.lots().into_iter().map(|l| l.ticker).collect();
        tickers.dedup();
        tickers.into_iter().filter_map(|t| {
            let pos = self.position(&t)?;
            let row = rows.iter().find(|r| r.asset.ticker == t);
            let age = row.and_then(|r| r.ts).map(|ts| now - ts);
            let delayed = row.is_some_and(|r| r.delayed);
            let price = row.and_then(|r| r.price).and_then(amount::from_price);
            let current = price.is_some() && age.is_some_and(|a| a <= if delayed { FRESH_DELAYED } else { FRESH });
            Some(View { name: row.map(|r| r.asset.name.clone()).unwrap_or_default(), class: row.map(|r| r.asset.class), lots: self.store.lots_of(&t), price, age, delayed, current, change_pct: row.and_then(|r| r.change_pct), note: row.map(|r| r.note.clone()).unwrap_or_default(), on_list: row.is_some(), pos })
        }).collect()
    }

    fn position_json(&self, ticker: &str) -> Result<Value, String> {
        self.positions().into_iter().find(|v| v.pos.ticker == ticker).map(|v| v.json()).ok_or_else(|| format!("you hold no {ticker}"))
    }

    /// `GET /api/markets/holdings`.
    pub fn holdings_json(&self) -> Value {
        let views = self.positions();
        let totals = totals(&views);
        json!({"positions": views.iter().map(View::json).collect::<Vec<_>>(), "totals": totals.iter().map(Total::json).collect::<Vec<_>>(),
               "converted": self.fx_view(&totals).map(|v| v.json()),
               "limits": {"lots": MAX_LOTS, "perAsset": MAX_PER_ASSET, "note": NOTE_MAX}})
    }
}

/// One position with its quote.
pub struct View {
    pub pos: Pos,
    pub name: String,
    pub class: Option<AssetClass>,
    pub lots: Vec<Lot>,
    pub price: Option<i64>,
    pub age: Option<i64>,
    pub delayed: bool,
    pub current: bool,
    pub change_pct: Option<f64>,
    pub note: String,
    pub on_list: bool,
}

pub(super) fn one_decimal(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

impl View {
    /// `(value, gain)` at the last price, current or not.
    pub fn valued(&self) -> Option<(i128, i128)> {
        self.price.map(|p| self.pos.at(p))
    }

    /// The day's change in money (10^-16): the value now less the value at the row's reference price. Only for a current price.
    pub fn day_change(&self) -> Option<i128> {
        let (value, _) = self.valued().filter(|_| self.current)?;
        let pct = self.change_pct.filter(|p| p.is_finite() && *p > -100.0)?;
        Some(value - (value as f64 / (1.0 + pct / 100.0)).round() as i128)
    }

    pub fn json(&self) -> Value {
        let p = &self.pos;
        let valued = self.valued();
        let day = self.day_change();
        json!({
            "ticker": p.ticker, "name": self.name, "class": self.class.map(AssetClass::name), "currency": p.currency, "onWatchlist": self.on_list,
            "quantity": amount::fmt(p.qty), "avgPrice": amount::fmt(amount::per_unit(p.cost, p.qty)), "cost": amount::money16(p.cost), "stop": p.stop.map(amount::fmt),
            "lots": self.lots.iter().map(|l| json!({"id": l.id, "quantity": amount::fmt(l.qty), "price": amount::fmt(l.price), "date": l.date, "note": l.note})).collect::<Vec<_>>(),
            "price": self.price.map(amount::fmt), "ageSecs": self.age, "current": self.current, "delayed": self.delayed, "note": self.note,
            "value": valued.map(|v| amount::money16(v.0)), "gain": valued.map(|v| amount::money16(v.1)), "gainPct": valued.map(|v| one_decimal(p.gain_pct(v.1))),
            "dayChange": day.map(amount::money16), "dayChangePct": day.and(self.change_pct).map(one_decimal),
            "stopDistancePct": p.stop.zip(self.price).map(|(s, pr)| one_decimal((pr - s) as f64 / s as f64 * 100.0)),
        })
    }
}

/// The total of one quote currency (14.2): the counted positions only.
pub struct Total {
    pub currency: &'static str,
    pub positions: usize,
    pub counted: usize,
    pub cost: i128,
    pub value: i128,
    pub day_change: i128,
}

impl Total {
    pub fn json(&self) -> Value {
        let gain = self.value - self.cost;
        json!({"currency": self.currency, "positions": self.positions, "counted": self.counted, "notCounted": self.positions - self.counted, "cost": amount::money16(self.cost),
               "value": amount::money16(self.value), "gain": amount::money16(gain), "gainPct": (self.cost > 0).then(|| one_decimal(gain as f64 / self.cost as f64 * 100.0)),
               "dayChange": amount::money16(self.day_change)})
    }
}

pub fn totals(views: &[View]) -> Vec<Total> {
    let mut by: BTreeMap<&'static str, Total> = BTreeMap::new();
    for v in views {
        let t = by.entry(v.pos.currency).or_insert(Total { currency: v.pos.currency, positions: 0, counted: 0, cost: 0, value: 0, day_change: 0 });
        t.positions += 1;
        if let (true, Some((value, _))) = (v.current, v.valued()) {
            t.counted += 1;
            t.cost += v.pos.cost;
            t.value += value;
            t.day_change += v.day_change().unwrap_or(0);
        }
    }
    by.into_values().collect()
}
