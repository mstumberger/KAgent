//! From feed items to events (markets.md section 4): dedupe, cluster, match, and give each event its urgency by the table.

use std::collections::BTreeSet;

use super::cluster::{self, Entry, WINDOW};
use super::feed_parse::FeedItem;
use super::matching::{self, Matched};
use super::types::{Asset, Event, Source, Urgency};
use super::urgency::{decide, Facts};
use super::Markets;

/// An item older than this at first sight is not news: it is marked seen and nothing is made of it.
const TOO_OLD: i64 = 24 * 3600;
/// An event whose first report was older than this when we first saw it is backlog: it is listed, never told.
const BACKLOG: i64 = 6 * 3600;

/// The facts the table needs, counted from an event.
pub fn facts(e: &Event, now: i64) -> Facts {
    let m = Matched { assets: e.assets.clone(), tags: e.tags.clone(), classes: e.classes.clone() };
    Facts {
        kinds: e.kinds(),
        sources: e.source_count() as u32,
        touches: m.touches(),
        market_wide: m.market_wide(),
        price: e.kind == "price",
        follow_up: e.opinion.as_ref().is_some_and(|o| o.novelty == "follow-up"),
        age_min: ((now - e.first_ts).max(0) / 60) as u32,
    }
}

fn merge(into: &mut Vec<String>, more: &[String]) {
    for m in more {
        if !into.contains(m) {
            into.push(m.clone());
        }
    }
}

/// Add what `text` says to the event: matched assets, tags, classes and types.
pub fn absorb(e: &mut Event, text: &str, assets: &[Asset], table: &std::collections::HashMap<String, Vec<String>>) {
    let m = matching::match_text(text, assets, table);
    merge(&mut e.assets, &m.assets);
    merge(&mut e.tags, &m.tags);
    for c in m.classes {
        if !e.classes.contains(&c) {
            e.classes.push(c);
        }
    }
    merge(&mut e.types, &matching::type_hints(text));
}

/// The urgency of an event by the owner's table; the numbers and the reason are kept on the event.
pub fn rate(e: &mut Event, rules: &[super::urgency::UrgencyRule], now: i64) {
    let d = decide(rules, &facts(e, now));
    e.urgency = d.urgency;
    e.rule = d.rule;
    e.why = d.why;
}

impl Markets {
    /// Items of one feed. Returns the events made or changed (ids), in the order they were touched.
    pub fn ingest(&self, feed_id: &str, feed_name: &str, items: &[FeedItem], now: i64) -> Vec<String> {
        let cfg = self.config();
        let watch = self.watchlist();
        let table = super::watchlist::shipped_aliases();
        let mut recent: Vec<Event> = self.store.events_since(now - WINDOW - TOO_OLD, 500);
        let mut entries: Vec<Entry> = recent.iter().map(|e| Entry { id: e.id.clone(), tokens: cluster::tokens(&e.title), ts: e.first_ts }).collect();
        let mut changed: Vec<String> = Vec::new();
        for item in items {
            let key = format!("{feed_id}|{}", item.key);
            if !self.store.first_sight(&key, now).unwrap_or(false) {
                continue;
            }
            let ts = item.published.filter(|p| *p <= now + 3600).unwrap_or(now);
            if now - ts > TOO_OLD {
                continue;
            }
            let text = format!("{} {}", item.title, item.summary.chars().take(200).collect::<String>());
            let source = Source { feed: feed_id.into(), feed_name: feed_name.into(), link: item.link.clone(), title: item.title.clone(), ts };
            let tokens: BTreeSet<String> = cluster::tokens(&item.title);
            let at = cluster::find(&entries, &tokens, ts);
            let event = match at {
                Some(i) => {
                    let e = &mut recent[i];
                    if !e.sources.iter().any(|s| s.feed == source.feed && s.link == source.link) {
                        e.sources.push(source);
                    }
                    e.last_ts = e.last_ts.max(ts);
                    absorb(e, &text, &watch.assets, &table);
                    e
                }
                None => {
                    let mut e = Event {
                        id: cluster::event_id(&tokens, ts),
                        title: item.title.clone(),
                        first_ts: ts,
                        last_ts: ts,
                        sources: vec![source],
                        assets: vec![],
                        tags: vec![],
                        classes: vec![],
                        types: vec![],
                        opinion: None,
                        urgency: Urgency::Digest,
                        rule: String::new(),
                        why: String::new(),
                        numbers: vec![],
                        kind: "news".into(),
                        alerted: None,
                        held: false,
                        told: if now - ts > BACKLOG { vec!["backlog".into()] } else { vec![] },
                    };
                    absorb(&mut e, &text, &watch.assets, &table);
                    entries.push(Entry { id: e.id.clone(), tokens, ts });
                    recent.push(e);
                    recent.last_mut().unwrap()
                }
            };
            rate(event, &cfg.rules, now);
            let _ = self.store.save_event(event);
            if !changed.contains(&event.id) {
                changed.push(event.id.clone());
            }
        }
        changed
    }
}
