//! The watchlist as the screen, the tool and Telegram show it: price, change, delayed, a sparkline (markets.md section 5).

use serde_json::{json, Value};

use super::prices::day_of;
use super::types::Asset;
use super::Markets;

/// A quote older than this many times its interval is stale.
const STALE_FACTOR: i64 = 2;

pub struct Row {
    pub asset: Asset,
    pub price: Option<f64>,
    pub change_pct: Option<f64>,
    pub ts: Option<i64>,
    pub source: String,
    pub delayed: bool,
    pub stale: bool,
    pub note: String,
    pub spark: Vec<f64>,
}

impl Row {
    pub fn json(&self) -> Value {
        json!({"ticker": self.asset.ticker, "name": self.asset.name, "aliases": self.asset.aliases, "class": self.asset.class.name(), "price": self.price,
               "changePct": self.change_pct, "ts": self.ts, "source": self.source, "delayed": self.delayed, "stale": self.stale, "note": self.note, "spark": self.spark})
    }
}

impl Markets {
    pub fn rows(&self) -> Vec<Row> {
        let now = self.clock.now();
        self.watchlist()
            .assets
            .into_iter()
            .map(|asset| {
                let last = self.store.last_quote(&asset.ticker);
                let day_ago = self.store.quotes_since(&asset.ticker, now - 26 * 3600).into_iter().next();
                let change_pct = last.as_ref().and_then(|l| {
                    let reference = day_ago.as_ref().filter(|d| l.ts - d.ts >= 20 * 3600).map(|d| d.price).or(l.prev).or(l.open);
                    reference.filter(|r| *r > 0.0).map(|r| (l.price - r) / r * 100.0)
                });
                let interval = self.sources.iter().find(|s| s.class() == asset.class).map(|s| s.interval()).unwrap_or(60);
                let spark: Vec<f64> = self.store.candles(&asset.ticker, 30).iter().map(|c| c.close).collect();
                Row {
                    price: last.as_ref().map(|l| l.price),
                    ts: last.as_ref().map(|l| l.ts),
                    source: last.as_ref().map(|l| l.source.clone()).unwrap_or_default(),
                    delayed: last.as_ref().is_some_and(|l| l.delayed),
                    stale: last.as_ref().is_some_and(|l| !l.delayed && now - l.ts > interval * STALE_FACTOR),
                    note: last.as_ref().filter(|l| l.delayed).map(|l| format!("delayed: close of {}", day_of(l.ts))).unwrap_or_default(),
                    change_pct,
                    spark,
                    asset,
                }
            })
            .collect()
    }
}
