//! Polling prices (markets.md section 5): nothing while the feature is off, each source inside its budget, a backoff for a source that fails,
//! quotes and daily history into the store, and a `price` event when a threshold is crossed on a watched asset.

use super::prices::{backoff, day_of, Ledger, PriceSource, SourceError};
use super::thresholds::{check, Move};
use super::types::{Asset, AssetClass, Event, Source, Urgency};
use super::{pipeline, Markets};

/// What is known of a source between polls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceState {
    pub failures: u32,
    pub next_try: i64,
    pub error: String,
}

/// A price event is raised once per asset and direction in this many seconds.
const COOLDOWN: i64 = 4 * 3600;
/// Candles older than this many days are fetched again.
const STALE_DAYS: i64 = 2;

fn words(pct: f64) -> &'static str {
    if pct < 0.0 {
        "fell"
    } else {
        "rose"
    }
}

impl Markets {
    fn permit(&self, src: &dyn PriceSource, now: i64) -> bool {
        let day = day_of(now);
        let mut ledgers = self.ledgers.lock().unwrap();
        let ledger = ledgers.entry(src.name().to_string()).or_insert_with(|| {
            let saved = self.store.meta(&format!("budget:{}", src.name())).unwrap_or_default();
            match saved.split_once(':') {
                Some((d, n)) => Ledger::with_day(d, n.parse().unwrap_or(0)),
                None => Ledger::default(),
            }
        });
        ledger.permit(src.budget(), now, &day).is_ok()
    }

    fn spent(&self, src: &dyn PriceSource, now: i64) {
        let mut ledgers = self.ledgers.lock().unwrap();
        if let Some(ledger) = ledgers.get_mut(src.name()) {
            ledger.record(now);
            let (day, n) = ledger.used_today();
            let _ = self.store.set_meta(&format!("budget:{}", src.name()), &format!("{day}:{n}"));
        }
    }

    fn failed(&self, src: &dyn PriceSource, now: i64, e: &SourceError) {
        if matches!(e, SourceError::NoKey | SourceError::Unknown(_)) {
            return;
        }
        let mut states = self.source_state.lock().unwrap();
        let st = states.entry(src.name().to_string()).or_default();
        st.failures += 1;
        st.next_try = now + backoff(st.failures);
        st.error = e.to_string();
    }

    fn worked(&self, src: &dyn PriceSource) {
        self.source_state.lock().unwrap().remove(src.name());
    }

    /// What a source said last: failures in a row and its words.
    pub fn source_status(&self, name: &str) -> SourceState {
        self.source_state.lock().unwrap().get(name).cloned().unwrap_or_default()
    }

    /// One pass over the price sources. Returns the price events raised.
    pub async fn poll_prices(&self) -> Vec<String> {
        let cfg = self.config();
        if !cfg.enabled {
            return Vec::new();
        }
        let now = self.clock.now();
        let watch = self.watchlist();
        let mut raised = Vec::new();
        let mut saved: Vec<String> = Vec::new();
        for src in &self.sources {
            let assets: Vec<Asset> = watch.assets.iter().filter(|a| a.class == src.class()).cloned().collect();
            if assets.is_empty() || !src.ready().await {
                continue;
            }
            if self.source_state.lock().unwrap().get(src.name()).is_some_and(|s| s.next_try > now) {
                continue;
            }
            let groups: Vec<Vec<Asset>> = if src.batch() { vec![assets.clone()] } else { assets.iter().map(|a| vec![a.clone()]).collect() };
            for group in groups {
                let key = format!("poll:{}:{}", src.name(), if src.batch() { String::new() } else { group[0].ticker.clone() });
                let last: i64 = self.store.meta(&key).and_then(|v| v.parse().ok()).unwrap_or(0);
                if now - last < src.interval() || !self.permit(src.as_ref(), now) {
                    continue;
                }
                self.spent(src.as_ref(), now);
                match src.quotes(&group, now).await {
                    Ok(quotes) => {
                        self.worked(src.as_ref());
                        let _ = self.store.set_meta(&key, &now.to_string());
                        for q in quotes {
                            let _ = self.store.save_quote(&q);
                            saved.push(q.ticker.clone());
                            if let Some(id) = self.threshold_event(&q.ticker, src.name(), q.ts.max(if src.delayed() { 0 } else { now }), &group, now) {
                                raised.push(id);
                            }
                        }
                    }
                    Err(e) => {
                        tracing::info!("markets: {} did not give quotes: {e}", src.name());
                        self.failed(src.as_ref(), now, &e);
                        break;
                    }
                }
            }
            self.fill_history(src.as_ref(), &assets, now).await;
        }
        raised.extend(self.evaluate_rules(&saved));
        raised
    }

    /// Daily candles for the assets that have none, or none lately; as many as the budget allows.
    async fn fill_history(&self, src: &dyn PriceSource, assets: &[Asset], now: i64) {
        for a in assets {
            let candles = self.store.candles(&a.ticker, 1);
            let fresh = candles.last().is_some_and(|c| c.day >= day_of(now - STALE_DAYS * 86_400));
            let key = format!("history:{}:{}", src.name(), a.ticker);
            // A source that is slow with its allowance (a day's quota) is asked once a day per asset at most.
            let tried: i64 = self.store.meta(&key).and_then(|v| v.parse().ok()).unwrap_or(0);
            if fresh || now - tried < 20 * 3600 || self.source_state.lock().unwrap().get(src.name()).is_some_and(|s| s.next_try > now) || !self.permit(src, now) {
                continue;
            }
            self.spent(src, now);
            let _ = self.store.set_meta(&key, &now.to_string());
            match src.daily(a).await {
                Ok(c) => {
                    self.worked(src);
                    let _ = self.store.save_candles(&a.ticker, &c);
                }
                Err(e) => {
                    self.failed(src, now, &e);
                    if matches!(e, SourceError::Limit(_) | SourceError::Down(_)) {
                        break;
                    }
                }
            }
        }
    }

    /// The `price` event for a threshold crossed on `ticker` now, when there is one and it was not raised lately.
    fn threshold_event(&self, ticker: &str, source: &str, ts: i64, group: &[Asset], now: i64) -> Option<String> {
        let class = group.iter().find(|a| a.ticker == ticker)?.class;
        let cfg = self.config();
        let t = match class {
            AssetClass::Crypto => &cfg.thresholds.crypto,
            AssetClass::Stock => &cfg.thresholds.stock,
        };
        let since = now - i64::from(t.hours) * 3600 - 300;
        let series: Vec<(i64, f64)> = self.store.quotes_since(ticker, since).iter().map(|q| (q.ts, q.price)).collect();
        let latest = self.store.last_quote(ticker)?;
        let mv = check(t, &series, (latest.ts, latest.price), latest.prev)?;
        let _ = ts;
        self.raise_price(ticker, source, &mv, t.pct, now)
    }

    fn raise_price(&self, ticker: &str, source: &str, mv: &Move, threshold: f64, now: i64) -> Option<String> {
        let dir = if mv.pct < 0.0 { "down" } else { "up" };
        let id = format!("px_{ticker}_{dir}_{}", now / COOLDOWN);
        if self.store.event(&id).is_some() {
            return None;
        }
        let span = if mv.hours >= 24 && mv.hours.is_multiple_of(24) { format!("{} d", mv.hours / 24) } else { format!("{} h", mv.hours) };
        let title = format!("{ticker} {} {:.1} % in {span}", words(mv.pct), mv.pct.abs());
        let number = format!("{ticker}: {:.2} to {:.2} ({:+.1} %) over {span}; your threshold is {threshold:.1} %", mv.from, mv.to, mv.pct);
        let mut e = Event {
            id: id.clone(),
            title,
            first_ts: now,
            last_ts: now,
            sources: vec![Source { feed: format!("price:{}", source.to_lowercase()), feed_name: source.into(), link: String::new(), title: number.clone(), ts: now }],
            assets: vec![ticker.into()],
            tags: vec![],
            classes: vec![],
            types: vec![],
            opinion: None,
            urgency: Urgency::Digest,
            rule: String::new(),
            why: String::new(),
            numbers: vec![number],
            kind: "price".into(),
            alerted: None,
            held: false,
            told: vec![],
        };
        pipeline::rate(&mut e, &self.config().rules, now);
        self.store.save_event(&e).ok()?;
        Some(id)
    }
}

#[cfg(test)]
mod tests;
