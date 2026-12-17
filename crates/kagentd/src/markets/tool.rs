//! `market {action}` (markets.md section 8): the owner asks the Brain about his own watchlist. Read-only, from the store: it never fetches and never
//! trades. It asks first when the Brain is a cloud model, because the watchlist and its prices would go to that provider.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use kagent_core::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};
use serde_json::{json, Value};

use super::guard::seal;
use super::port::MarketsPort;
use super::{texts, Markets};

pub type MarketCell = Arc<OnceLock<Arc<Markets>>>;

pub struct MarketTool {
    contract: ToolContract,
    cell: MarketCell,
}

impl MarketTool {
    pub fn new(cell: MarketCell) -> Self {
        let contract = ToolContract::read_only(
            "market",
            "The owner's market watch, read from what KAgent already stored (it fetches nothing and trades nothing): `watchlist` (the assets with their last price, change and whether the quote is delayed), `events` (the latest news events with their urgency and why; optional `asset`, `hours`, `limit`), `quote` (one asset's last price, `asset` required) and `history` (daily closes of an asset over `days`, with the plain numbers: first and last close, high and low), `rules` (the owner's own price rules with their state, last fired and current reading; you can read them, never create, change or switch one: the owner does that on the Markets page) `holdings` (what the owner typed in that he holds: quantity, average price, cost, value now, gain, day change and his stop, each with the age of its price, and a total per currency; read only, you can never add, change or delete one: the owner does that on the Markets page; call it only when his question needs his holdings) and `backtest` (what a rule would have done on the stored daily history, as counts and distributions with fees not modelled; give `rule_id` of a stored rule or `rule_text` like 'ETH drawdown 20% 90d'; nothing is saved). Use it for 'what happened to Nvidia today?' or 'anything I should know about my coins?'. Answer from what it says and name its sources. It gives facts and numbers, never a forecast or advice, and you must not add either.",
            json!({"type":"object","required":["action"],"properties":{
                "action":{"type":"string","enum":["watchlist","events","quote","history","rules","holdings","backtest"]},
                "asset":{"type":"string","description":"A ticker of the watchlist, for events (filter), quote and history."},
                "hours":{"type":"integer","description":"events: how far back, 1 to 168, default 48."},
                "days":{"type":"integer","description":"history: how many days, 2 to 365, default 30."},
                "limit":{"type":"integer","description":"events: at most this many, 1 to 25, default 10."},
                "rule_id":{"type":"string","description":"backtest: the id of one of the owner's rules, like r1."},
                "rule_text":{"type":"string","description":"backtest: an ad-hoc rule that is not saved: TICKER condition value [Nd] [cooldown Nh], conditions drawdown, fall, rise, price_below, price_above, below_average, above_average, volatility_ratio, volume_ratio."}
            }}),
        );
        Self { contract, cell }
    }
}

fn history_text(m: &Markets, asset: &str, days: usize) -> String {
    let candles = m.store.candles(asset, days);
    let (Some(first), Some(last)) = (candles.first(), candles.last()) else {
        return seal(&format!("There is no daily history for {asset} yet; it is read from the price source after the feature is switched on."), "the stored daily history");
    };
    let high = candles.iter().map(|c| c.high).fold(f64::MIN, f64::max);
    let low = candles.iter().map(|c| c.low).fold(f64::MAX, f64::min);
    let change = if first.close > 0.0 { (last.close - first.close) / first.close * 100.0 } else { 0.0 };
    let tail: Vec<String> = candles.iter().rev().take(10).rev().map(|c| format!("{} {}", c.day, texts::price(c.close))).collect();
    seal(
        &format!(
            "{asset}, {} daily candles from {} to {}:\nFirst close {}, last close {} ({change:+.1} %). High {}, low {}.\nLast closes: {}.",
            candles.len(),
            first.day,
            last.day,
            texts::price(first.close),
            texts::price(last.close),
            texts::price(high),
            texts::price(low),
            tail.join("; ")
        ),
        "the daily candles stored from the price source",
    )
}

/// The text of `action`; an error is the sentence to give back.
pub fn describe(m: &Markets, input: &Value) -> Result<String, String> {
    if !m.config().enabled {
        return Ok(texts::off());
    }
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    let asset = input.get("asset").and_then(Value::as_str).map(|a| a.trim().trim_start_matches('$').to_uppercase()).filter(|a| !a.is_empty());
    let on_list = |a: &str| m.watchlist().assets.iter().any(|x| x.ticker == a);
    match action {
        "watchlist" => Ok(m.watchlist_text()),
        "events" => {
            let hours = crate::web::clamp(input.get("hours").and_then(Value::as_u64), 1, 168, 48) as i64;
            let limit = crate::web::clamp(input.get("limit").and_then(Value::as_u64), 1, 25, 10) as usize;
            let mut list = m.store.events_since(m.clock.now() - hours * 3600, 200);
            if let Some(a) = &asset {
                list.retain(|e| e.assets.contains(a));
            }
            list.retain(|e| e.urgency != super::types::Urgency::Drop);
            list.truncate(limit);
            Ok(texts::events(&list))
        }
        "quote" | "history" => {
            let a = asset.ok_or("give asset: a ticker of the watchlist")?;
            if !on_list(&a) {
                return Err(format!("{a} is not on the watchlist; the owner adds it in Settings -> Markets"));
            }
            if action == "history" {
                let days = crate::web::clamp(input.get("days").and_then(Value::as_u64), 2, 365, 30) as usize;
                return Ok(history_text(m, &a, days));
            }
            let row = m.rows().into_iter().find(|r| r.asset.ticker == a).ok_or("not on the watchlist")?;
            let when = row.ts.map(|t| format!(" at {}", texts::clock(t))).unwrap_or_default();
            Ok(seal(&format!("{}{when}, from {}.", texts::row_line(&row), if row.source.is_empty() { "no source yet" } else { &row.source }), "the last quote the price source gave"))
        }
        "rules" => Ok(m.rules_text()),
        "holdings" => Ok(m.holdings_text()),
        "backtest" => {
            let rule = m.rule_to_try(input.get("rule_id").and_then(Value::as_str).filter(|s| !s.is_empty()), None, input.get("rule_text").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))?;
            Ok(super::context::backtest_text(&m.backtest_rule(&rule)?, &rule.name))
        }
        _ => Err("action: watchlist, events, quote, history, rules, holdings or backtest".into()),
    }
}

#[async_trait]
impl Tool for MarketTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("watchlist");
        let cloud = self.cell.get().and_then(|m| m.env.get().and_then(|e| e.brain_cloud()));
        let summary = match &cloud {
            Some(provider) if action == "holdings" => format!("read your holdings (what you hold, what it cost, what it is worth now): all of it goes to {provider}, a cloud model"),
            Some(provider) => format!("read your market watch ({action}): your watchlist and its prices go to {provider}, a cloud model"),
            None => format!("read your market watch ({action})"),
        };
        let mut a = CallAssessment::from_contract(&self.contract, summary, format!("market {action}"));
        a.ask_first = cloud.is_some() && self.cell.get().is_some_and(|m| m.config().enabled);
        a
    }

    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(m) = self.cell.get() else { return Ok(ToolOutput::error("market watch is not running")) };
        Ok(match describe(m, &input) {
            Ok(text) => ToolOutput::ok(text),
            Err(why) => ToolOutput::not_done(&why, "check the action and the asset"),
        })
    }
}
