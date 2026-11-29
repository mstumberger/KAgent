//! Quotes and daily history in `markets.sqlite` (markets.md section 5). Quotes are kept 48 hours, candles for good.

use rusqlite::params;

use super::prices::{Candle, Quote};
use super::store::Store;

/// What is kept of a quote.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    pub ts: i64,
    pub price: f64,
    pub source: String,
    pub delayed: bool,
    pub prev: Option<f64>,
    pub open: Option<f64>,
}

impl Store {
    pub fn save_quote(&self, q: &Quote) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO quotes(asset, ts, price, source, delayed, prev, open) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![q.ticker, q.ts, q.price, q.source, q.delayed as i64, q.prev_close, q.open],
        )?;
        Ok(())
    }

    /// The quotes of an asset at or after `since`, oldest first.
    pub fn quotes_since(&self, asset: &str, since: i64) -> Vec<Stored> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT ts, price, source, delayed, prev, open FROM quotes WHERE asset=?1 AND ts >= ?2 ORDER BY ts") else { return Vec::new() };
        let rows = q.query_map(params![asset, since], |r| Ok(Stored { ts: r.get(0)?, price: r.get(1)?, source: r.get(2)?, delayed: r.get::<_, i64>(3)? != 0, prev: r.get(4)?, open: r.get(5)? }));
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    pub fn last_quote(&self, asset: &str) -> Option<Stored> {
        self.quotes_since(asset, 0).pop()
    }

    pub fn save_candles(&self, asset: &str, candles: &[Candle]) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for k in candles {
            tx.execute("INSERT OR REPLACE INTO daily(asset, day, open, high, low, close, volume) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![asset, k.day, k.open, k.high, k.low, k.close, k.volume])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The last `days` candles of an asset, oldest first.
    pub fn candles(&self, asset: &str, days: usize) -> Vec<Candle> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT day, open, high, low, close, volume FROM (SELECT * FROM daily WHERE asset=?1 ORDER BY day DESC LIMIT ?2) ORDER BY day") else { return Vec::new() };
        let rows = q.query_map(params![asset, days as i64], |r| Ok(Candle { day: r.get(0)?, open: r.get(1)?, high: r.get(2)?, low: r.get(3)?, close: r.get(4)?, volume: r.get(5)? }));
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(ts: i64, price: f64) -> Quote {
        Quote { ticker: "BTC".into(), price, ts, source: "Kraken".into(), delayed: false, prev_close: None, open: Some(1.0), note: String::new() }
    }

    #[test]
    fn quotes_and_candles_round_trip_in_order() {
        let s = Store::memory().unwrap();
        for (ts, p) in [(300, 3.0), (100, 1.0), (200, 2.0)] {
            s.save_quote(&quote(ts, p)).unwrap();
        }
        assert_eq!(s.quotes_since("BTC", 150).iter().map(|q| q.price).collect::<Vec<_>>(), [2.0, 3.0]);
        assert_eq!(s.last_quote("BTC").unwrap().price, 3.0);
        assert!(s.last_quote("ETH").is_none());
        let c = |day: &str, close: f64| Candle { day: day.into(), open: 1.0, high: 2.0, low: 0.5, close, volume: 3.0 };
        s.save_candles("BTC", &[c("2026-11-27", 9.0), c("2026-11-26", 8.0), c("2026-11-28", 10.0)]).unwrap();
        s.save_candles("BTC", &[c("2026-11-28", 11.0)]).unwrap();
        let got = s.candles("BTC", 2);
        assert_eq!(got.iter().map(|k| (k.day.as_str(), k.close)).collect::<Vec<_>>(), [("2026-11-27", 9.0), ("2026-11-28", 11.0)]);
        assert_eq!(s.candles("BTC", 10).len(), 3);
    }
}
