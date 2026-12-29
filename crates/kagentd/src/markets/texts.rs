//! Every text market watch makes (markets.md sections 1 and 8): alerts, digests, the lists of the tool and the commands. Built from facts only:
//! a source and its time, a measured number, a rule's name. A source's headline is quoted; every text is sealed (`guard::seal`).

use chrono::DateTime;

use super::guard::{quote, seal};
use super::types::Event;
use super::view::Row;

pub fn price(p: f64) -> String {
    if p >= 1000.0 {
        let whole = format!("{:.0}", p);
        let mut out = String::new();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out
    } else if p >= 1.0 {
        format!("{p:.2}")
    } else {
        format!("{p:.4}")
    }
}

/// The currency of an asset's prices: both price sources quote in US dollars; no conversion exists (markets.md 14.1).
pub fn currency(_class: super::types::AssetClass) -> &'static str {
    "USD"
}

pub fn clock(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0).map(|d| d.format("%H:%M UTC").to_string()).unwrap_or_default()
}

fn names(e: &Event) -> String {
    let mut n: Vec<&str> = e.sources.iter().map(|s| s.feed_name.as_str()).collect();
    n.sort_unstable();
    n.dedup();
    n.join(", ")
}

/// What an event is based on, for the last line.
pub fn basis(e: &Event) -> String {
    if e.kind == "rule" {
        let name = e.sources.first().map(|s| s.title.as_str()).unwrap_or("");
        format!("your rule {} and the daily history stored from the price source", quote(name))
    } else if e.kind == "price" {
        format!("the {} price feed and your threshold", e.sources.first().map(|s| s.feed_name.as_str()).unwrap_or("price"))
    } else {
        let n = e.source_count();
        format!("{n} source{} ({}) and the rule \"{}\"", if n == 1 { "" } else { "s" }, names(e), e.rule)
    }
}

fn links(e: &Event, max: usize) -> String {
    let mut seen = std::collections::HashSet::new();
    e.sources.iter().filter(|s| !s.link.is_empty() && seen.insert(s.link.clone())).take(max).map(|s| format!("- {}: {}", s.feed_name, s.link)).collect::<Vec<_>>().join("\n")
}

fn numbers(e: &Event) -> String {
    e.numbers.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n")
}

/// The alert of a `now` event.
pub fn alert(e: &Event) -> String {
    let mut out = format!("Market alert: {}\nWhy: {}.", quote(&e.title), e.why.trim_end_matches('.'));
    if !e.assets.is_empty() {
        out.push_str(&format!("\nWatchlist: {}.", e.assets.join(", ")));
    }
    let n = numbers(e);
    if !n.is_empty() {
        out.push_str(&format!("\nNumbers:\n{n}"));
    }
    let l = links(e, 5);
    if !l.is_empty() {
        out.push_str(&format!("\nSources:\n{l}"));
    }
    seal(&out, &basis(e))
}

/// The line the spoken channel says: short, and it ends the same way.
pub fn spoken(e: &Event) -> String {
    seal(&format!("Market alert: {}. {} source{}.", quote(&e.title), e.source_count(), if e.source_count() == 1 { "" } else { "s" }), &basis(e))
}

/// The full evidence of an event: what the "Details" button and the tool give.
pub fn details(e: &Event) -> String {
    let mut out = format!("{}\nUrgency: {} (rule \"{}\"). {}\nFirst report {}, last {}.", quote(&e.title), e.urgency.name(), e.rule, e.why.trim_end_matches('.').to_string() + ".", clock(e.first_ts), clock(e.last_ts));
    if !e.assets.is_empty() || !e.tags.is_empty() {
        out.push_str(&format!("\nMatched: {}{}{}.", e.assets.join(", "), if e.assets.is_empty() || e.tags.is_empty() { "" } else { "; " }, e.tags.join(", ")));
    }
    if !e.types.is_empty() {
        out.push_str(&format!("\nTypes found in the words: {}.", e.types.join(", ")));
    }
    if let Some(o) = &e.opinion {
        out.push_str(&format!("\nLabel by a {} model: {}, {}, scope {}, {}, confidence {:.1}. The label is not what decided the urgency.", o.by, o.event_type, o.direction, o.scope, o.novelty, o.confidence));
    }
    let n = numbers(e);
    if !n.is_empty() {
        out.push_str(&format!("\nNumbers:\n{n}"));
    }
    let src: Vec<String> = e.sources.iter().map(|s| format!("- {} {}: {}{}", clock(s.ts), s.feed_name, quote(&s.title), if s.link.is_empty() { String::new() } else { format!(" {}", s.link) })).collect();
    out.push_str(&format!("\nSources ({}):\n{}", e.source_count(), src.join("\n")));
    seal(&out, &basis(e))
}

/// More alerts than the cap: one message for them.
pub fn folded(events: &[Event]) -> String {
    let list: Vec<String> = events.iter().take(8).map(|e| format!("- {} ({} source{})", quote(&e.title), e.source_count(), if e.source_count() == 1 { "" } else { "s" })).collect();
    let more = if events.len() > 8 { format!("\nand {} more", events.len() - 8) } else { String::new() };
    seal(&format!("{} more market alerts since the limit of the hour:\n{}{more}", events.len(), list.join("\n")), "the same rules as every alert; details are in the Markets view")
}

fn line(e: &Event) -> String {
    format!("- {} [{}, {} source{}]", quote(&e.title), e.urgency.name(), e.source_count(), if e.source_count() == 1 { "" } else { "s" })
}

/// A digest: `head` says which one. `moves` are lines about the watchlist.
pub fn digest(head: &str, events: &[Event], moves: &[String], held: usize) -> String {
    let mut out = format!("{head}\n");
    if events.is_empty() {
        out.push_str("No new events on your watchlist.\n");
    }
    for e in events.iter().take(10) {
        out.push_str(&line(e));
        out.push('\n');
    }
    if events.len() > 10 {
        out.push_str(&format!("and {} more in the Markets view\n", events.len() - 10));
    }
    if held > 0 {
        out.push_str(&format!("{held} of them {} held during the quiet hours.\n", if held == 1 { "was" } else { "were" }));
    }
    for m in moves {
        out.push_str(&format!("{m}\n"));
    }
    seal(out.trim_end(), "the feeds and prices read by KAgent; each event is listed with its rule in the Markets view")
}

pub fn row_line(r: &Row) -> String {
    let price_part = match r.price {
        Some(p) => format!("{} {}", r.asset.ticker, price(p)),
        None => format!("{} no quote yet", r.asset.ticker),
    };
    let change = r.change_pct.map(|c| format!(" ({c:+.1} %)")).unwrap_or_default();
    let tag = if r.delayed { format!(" [{}]", r.note) } else if r.stale { " [stale]".into() } else { String::new() };
    format!("{price_part}{change}{tag}")
}

/// `/markets` and the tool's `watchlist`.
pub fn watchlist(rows: &[Row]) -> String {
    if rows.is_empty() {
        return seal("The watchlist is empty. Add assets in Settings -> Markets.", "your watchlist file");
    }
    let lines: Vec<String> = rows.iter().map(|r| format!("- {}", row_line(r))).collect();
    seal(&format!("Watchlist:\n{}", lines.join("\n")), "the last quotes the price sources gave; delayed ones are marked")
}

/// `/events` and the tool's `events`.
pub fn events(list: &[Event]) -> String {
    if list.is_empty() {
        return seal("No market events yet.", "the feeds KAgent reads");
    }
    let lines: Vec<String> = list.iter().map(|e| format!("{} {} ({})", e.id, line(e), clock(e.last_ts))).collect();
    seal(&format!("Market events, newest first:\n{}", lines.join("\n")), "the feeds and prices read by KAgent and the rules in Settings -> Markets -> Alerts")
}

pub fn off() -> String {
    seal("Market watch is off. The owner switches it on in Settings -> Markets; nothing is read or fetched until then.", "the setting markets.enabled")
}

/// A short sentence of KAgent's own, sealed.
pub fn seal_plain(text: &str, basis: &str) -> String {
    seal(text, basis)
}

#[cfg(test)]
mod tests;
