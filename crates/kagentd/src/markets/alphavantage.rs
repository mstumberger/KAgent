//! Stock prices from Alpha Vantage, with the owner's free key (markets.md section 5). Written from its documentation only: `GLOBAL_QUOTE` and
//! `TIME_SERIES_DAILY`. The free key allows 25 requests a day and its quotes are those of the close, so every quote is labelled delayed.

use async_trait::async_trait;
use chrono::NaiveDate;
use serde_json::Value;

use super::prices::{num, Budget, Candle, PriceSource, Quote, SourceError};
use super::types::{Asset, AssetClass};
use crate::secrets::TokenStore;
use crate::web::{Request, Transport};

pub const BASE: &str = "https://www.alphavantage.co";

pub struct AlphaVantage {
    pub transport: Transport,
    pub base: String,
    pub key: TokenStore,
}

impl AlphaVantage {
    pub fn new(transport: Transport, base: &str, key: TokenStore) -> Self {
        Self { transport, base: base.trim_end_matches('/').into(), key }
    }

    async fn call(&self, function: &'static str, symbol: &str, extra: Option<(&'static str, &'static str)>) -> Result<Value, SourceError> {
        let key = self.key.get().await.ok().flatten().ok_or(SourceError::NoKey)?;
        let url = format!("{}/query", self.base);
        let mut query = vec![("function", function), ("symbol", symbol), ("apikey", key.as_str())];
        query.extend(extra);
        // The key is in the request and nowhere else: failures below never repeat the address.
        let answer = self.transport.send(Request { query, ..Request::get(&url) }).await.map_err(|f| SourceError::Down(f.to_string()))?;
        if answer.status == 429 {
            return Err(SourceError::Limit("Alpha Vantage answered 429 Too Many Requests".into()));
        }
        if answer.status >= 400 {
            return Err(SourceError::Down(format!("Alpha Vantage answered {}", answer.status)));
        }
        let body = answer.body(2 << 20).await.map_err(|f| SourceError::Down(f.to_string()))?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| SourceError::Down("Alpha Vantage answered something that is not JSON".into()))?;
        refusal(&v).map_or(Ok(v), Err)
    }
}

/// `Note`, `Information` and `Error Message` answers are never data (markets.md section 5).
pub fn refusal(v: &Value) -> Option<SourceError> {
    if v.get("Note").is_some() || v.get("Information").is_some() {
        return Some(SourceError::Limit("Alpha Vantage's allowance is used up (25 requests a day on the free key)".into()));
    }
    v.get("Error Message").map(|_| SourceError::Unknown("Alpha Vantage does not know this symbol".into()))
}

/// 21:00 UTC of a trading day: the close, to the hour.
fn close_of(day: &str) -> Option<i64> {
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?.and_hms_opt(21, 0, 0).map(|d| d.and_utc().timestamp())
}

pub fn read_quote(v: &Value, ticker: &str) -> Result<Quote, SourceError> {
    let q = v.get("Global Quote").and_then(Value::as_object).filter(|q| !q.is_empty()).ok_or_else(|| SourceError::Unknown(format!("Alpha Vantage has no quote for {ticker}")))?;
    let price = q.get("05. price").and_then(num).ok_or_else(|| SourceError::Down("Alpha Vantage sent no price".into()))?;
    let day = q.get("07. latest trading day").and_then(Value::as_str).unwrap_or_default();
    Ok(Quote {
        ticker: ticker.into(),
        price,
        ts: close_of(day).unwrap_or(0),
        source: "Alpha Vantage".into(),
        delayed: true,
        prev_close: q.get("08. previous close").and_then(num),
        open: q.get("02. open").and_then(num),
        note: format!("delayed: close of {day}"),
    })
}

pub fn read_daily(v: &Value) -> Result<Vec<Candle>, SourceError> {
    let series = v.get("Time Series (Daily)").and_then(Value::as_object).ok_or_else(|| SourceError::Down("Alpha Vantage sent no daily series".into()))?;
    let mut out: Vec<Candle> = series
        .iter()
        .filter_map(|(day, c)| Some(Candle { day: day.clone(), open: num(c.get("1. open")?)?, high: num(c.get("2. high")?)?, low: num(c.get("3. low")?)?, close: num(c.get("4. close")?)?, volume: c.get("5. volume").and_then(num).unwrap_or(0.0) }))
        .collect();
    out.sort_by(|a, b| a.day.cmp(&b.day));
    Ok(out)
}

#[async_trait]
impl PriceSource for AlphaVantage {
    fn name(&self) -> &'static str {
        "Alpha Vantage"
    }

    fn class(&self) -> AssetClass {
        AssetClass::Stock
    }

    /// 25 a day on the free key; one a minute at most (markets.md section 5).
    fn budget(&self) -> Budget {
        Budget { per_min: 1, per_day: Some(25) }
    }

    /// A quote of the close changes once a day.
    fn interval(&self) -> i64 {
        20 * 3600
    }

    fn delayed(&self) -> bool {
        true
    }

    /// One symbol a request.
    fn batch(&self) -> bool {
        false
    }

    async fn ready(&self) -> bool {
        self.key.get().await.ok().flatten().is_some()
    }

    async fn quotes(&self, assets: &[Asset], _now: i64) -> Result<Vec<Quote>, SourceError> {
        let mut out = Vec::new();
        for a in assets {
            out.push(read_quote(&self.call("GLOBAL_QUOTE", &a.ticker, None).await?, &a.ticker)?);
        }
        Ok(out)
    }

    async fn daily(&self, asset: &Asset) -> Result<Vec<Candle>, SourceError> {
        read_daily(&self.call("TIME_SERIES_DAILY", &asset.ticker, Some(("outputsize", "compact"))).await?)
    }
}

#[cfg(test)]
mod tests;
