//! Crypto prices from Kraken's public market data, no key (markets.md section 5). `Ticker` for quotes, `OHLC` with `interval=1440` for daily candles.

use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::Value;

use super::prices::{day_of, num, Budget, Candle, PriceSource, Quote, SourceError};
use super::types::{Asset, AssetClass};
use crate::web::{Request, Transport};

pub const BASE: &str = "https://api.kraken.com";

pub struct Kraken {
    pub transport: Transport,
    pub base: String,
    /// Tickers Kraken said it does not know: not asked again until restart.
    unknown: Mutex<HashSet<String>>,
}

impl Kraken {
    pub fn new(transport: Transport, base: &str) -> Self {
        Self { transport, base: base.trim_end_matches('/').into(), unknown: Mutex::new(HashSet::new()) }
    }
}

/// The pair Kraken knows for a ticker: `BTC` is `XBT` there, `DOGE` is `XDG`.
pub fn pair_of(ticker: &str) -> String {
    let base = match ticker {
        "BTC" => "XBT",
        "DOGE" => "XDG",
        other => other,
    };
    format!("{base}USD")
}

/// `XXBTZUSD` as `XBTUSD`, `XETHZUSD` as `ETHUSD`, `SOLUSD` as it is.
pub fn normal(key: &str) -> String {
    if key.len() == 8 && key.starts_with('X') && key.as_bytes()[4] == b'Z' {
        format!("{}{}", &key[1..4], &key[5..])
    } else {
        key.to_string()
    }
}

fn errors(v: &Value) -> Option<SourceError> {
    let first = v.get("error")?.as_array()?.first()?.as_str()?.to_string();
    Some(if first.contains("Rate limit") || first.contains("Too many") || first.contains("Throttled") {
        SourceError::Limit(format!("Kraken: {first}"))
    } else if first.contains("Unknown asset pair") {
        SourceError::Unknown("Kraken does not know this pair".into())
    } else {
        SourceError::Down(format!("Kraken: {first}"))
    })
}

/// The quotes of a `Ticker` answer for `assets`, as of `now`.
pub fn read_ticker(body: &Value, assets: &[Asset], now: i64) -> Result<Vec<Quote>, SourceError> {
    if let Some(e) = errors(body) {
        return Err(e);
    }
    let result = body.get("result").and_then(Value::as_object).ok_or_else(|| SourceError::Down("Kraken answered something unreadable".into()))?;
    let mut out = Vec::new();
    for (key, t) in result {
        let Some(asset) = assets.iter().find(|a| pair_of(&a.ticker) == normal(key)) else { continue };
        let Some(price) = t.pointer("/c/0").and_then(num) else { continue };
        out.push(Quote { ticker: asset.ticker.clone(), price, ts: now, source: "Kraken".into(), delayed: false, prev_close: None, open: t.get("o").and_then(num), note: String::new() });
    }
    Ok(out)
}

/// The candles of an `OHLC` answer.
pub fn read_ohlc(body: &Value) -> Result<Vec<Candle>, SourceError> {
    if let Some(e) = errors(body) {
        return Err(e);
    }
    let result = body.get("result").and_then(Value::as_object).ok_or_else(|| SourceError::Down("Kraken answered something unreadable".into()))?;
    let rows = result.iter().find(|(k, _)| k.as_str() != "last").and_then(|(_, v)| v.as_array()).ok_or_else(|| SourceError::Down("Kraken sent no candles".into()))?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let r = r.as_array()?;
            Some(Candle { day: day_of(r.first()?.as_i64()?), open: num(r.get(1)?)?, high: num(r.get(2)?)?, low: num(r.get(3)?)?, close: num(r.get(4)?)?, volume: r.get(6).and_then(num).unwrap_or(0.0) })
        })
        .collect())
}

impl Kraken {
    async fn get(&self, path: &str, query: Vec<(&'static str, &str)>) -> Result<Value, SourceError> {
        let url = format!("{}{path}", self.base);
        let answer = self.transport.send(Request { query, ..Request::get(&url) }).await.map_err(|f| SourceError::Down(f.to_string()))?;
        if answer.status == 429 {
            return Err(SourceError::Limit("Kraken answered 429 Too Many Requests".into()));
        }
        if answer.status >= 500 {
            return Err(SourceError::Down(format!("Kraken answered {}", answer.status)));
        }
        let body = answer.body(1 << 20).await.map_err(|f| SourceError::Down(f.to_string()))?;
        serde_json::from_slice(&body).map_err(|_| SourceError::Down("Kraken answered something that is not JSON".into()))
    }
}

#[async_trait]
impl PriceSource for Kraken {
    fn name(&self) -> &'static str {
        "Kraken"
    }

    fn class(&self) -> AssetClass {
        AssetClass::Crypto
    }

    /// Kraken states no figure for public calls; KAgent keeps to 20 a minute (markets.md section 5).
    fn budget(&self) -> Budget {
        Budget { per_min: 20, per_day: None }
    }

    fn interval(&self) -> i64 {
        60
    }

    fn delayed(&self) -> bool {
        false
    }

    /// All pairs in one call.
    fn batch(&self) -> bool {
        true
    }

    async fn ready(&self) -> bool {
        true
    }

    async fn quotes(&self, assets: &[Asset], now: i64) -> Result<Vec<Quote>, SourceError> {
        let askable: Vec<&Asset> = { let bad = self.unknown.lock().unwrap(); assets.iter().filter(|a| !bad.contains(&a.ticker)).collect() };
        if askable.is_empty() {
            return Ok(Vec::new());
        }
        let pairs = askable.iter().map(|a| pair_of(&a.ticker)).collect::<Vec<_>>().join(",");
        match self.get("/0/public/Ticker", vec![("pair", &pairs)]).await.and_then(|b| read_ticker(&b, assets, now)) {
            Err(SourceError::Unknown(_)) if askable.len() > 1 => {
                // One pair is not known and Kraken refuses the whole call: ask one by one, and remember which.
                let mut out = Vec::new();
                for a in askable {
                    let pair = pair_of(&a.ticker);
                    match self.get("/0/public/Ticker", vec![("pair", &pair)]).await.and_then(|b| read_ticker(&b, std::slice::from_ref(a), now)) {
                        Ok(mut q) => out.append(&mut q),
                        Err(SourceError::Unknown(_)) => {
                            self.unknown.lock().unwrap().insert(a.ticker.clone());
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(out)
            }
            Err(SourceError::Unknown(_)) => {
                self.unknown.lock().unwrap().insert(askable[0].ticker.clone());
                Ok(Vec::new())
            }
            other => other,
        }
    }

    async fn daily(&self, asset: &Asset) -> Result<Vec<Candle>, SourceError> {
        let pair = pair_of(&asset.ticker);
        read_ohlc(&self.get("/0/public/OHLC", vec![("pair", &pair), ("interval", "1440")]).await?)
    }
}

#[cfg(test)]
mod tests;
