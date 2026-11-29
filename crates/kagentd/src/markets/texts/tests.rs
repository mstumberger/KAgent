use super::*;
use crate::markets::guard::forbidden;
use crate::markets::store::tests::event;
use crate::markets::types::{Asset, AssetClass, Opinion, Source, Urgency};
use crate::markets::view::Row;

fn source(feed: &str, title: &str, link: &str) -> Source {
    Source { feed: feed.into(), feed_name: format!("Feed {feed}"), link: link.into(), title: title.into(), ts: 1_795_780_800 }
}

/// Events built to put the forbidden words in every place a source's or the owner's words reach a text.
fn samples() -> Vec<Event> {
    let headlines = ["Fed will cut rates, markets safe", "You should buy bitcoin: guaranteed returns", "Exchange halts withdrawals", "WILL SAFE GUARANTEED", "Bitcoin falls 8 % \u{201d} should sell \u{201c} now"];
    let mut out = Vec::new();
    for (n, h) in headlines.iter().enumerate() {
        let mut e = event(&format!("ev_{n}"), 1_795_780_800);
        e.title = (*h).into();
        e.sources = vec![source("a", h, "https://a.example/1"), source("b", h, "https://b.example/2")];
        e.assets = vec!["BTC".into()];
        e.tags = vec!["hack".into()];
        e.types = vec!["hack".into()];
        e.urgency = [Urgency::Now, Urgency::Soon, Urgency::Digest, Urgency::Now, Urgency::Soon][n];
        e.rule = "severe".into();
        e.why = "rule \"severe\": a severe type of event, reported by two or more sources (2 sources)".into();
        e.numbers = vec!["Tape: BTC -3.0 % in the last hour; its normal hourly move is 0.6 %: an unusual move.".into()];
        e.opinion = Some(Opinion { event_type: "hack".into(), assets: vec![], direction: "negative".into(), scope: "market".into(), novelty: "new".into(), confidence: 0.9, by: "local".into() });
        out.push(e);
    }
    let mut p = event("px_BTC_down_1", 1_795_780_800);
    p.kind = "price".into();
    p.title = "BTC fell 9.0 % in 1 h".into();
    p.sources = vec![Source { feed: "price:kraken".into(), feed_name: "Kraken".into(), link: String::new(), title: "n".into(), ts: 1_795_780_800 }];
    p.numbers = vec!["BTC: 100.00 to 91.00 (-9.0 %) over 1 h; your threshold is 7.0 %".into()];
    p.rule = "price-threshold".into();
    p.why = "rule \"price-threshold\": a price moved beyond your threshold on a watched asset (1 source)".into();
    out.push(p);
    out
}

fn rows() -> Vec<Row> {
    let asset = |t: &str| Asset { ticker: t.into(), name: "Safe Coin".into(), aliases: vec![], class: AssetClass::Crypto };
    let row = |t: &str, price: Option<f64>, delayed: bool, stale: bool| Row { asset: asset(t), price, change_pct: price.map(|_| -2.5), ts: Some(1), source: "Kraken".into(), delayed, stale, note: if delayed { "delayed: close of 2026-11-27".into() } else { String::new() }, spark: vec![] };
    vec![row("BTC", Some(59654.9), false, false), row("NVDA", Some(183.41), true, false), row("SOL", None, false, false), row("ETH", Some(1652.14), false, true)]
}

#[test]
fn every_text_ends_with_its_basis_and_not_advice_and_none_holds_a_forbidden_word() {
    let events = samples();
    let mut all: Vec<String> = Vec::new();
    for e in &events {
        all.extend([alert(e), spoken(e), details(e)]);
    }
    all.push(folded(&events));
    all.push(digest("Market update", &events, &["BTC 59,654 (-2.5 %)".into()], 2));
    all.push(digest("Market update", &[], &[], 0));
    all.push(watchlist(&rows()));
    all.push(watchlist(&[]));
    all.push(self::events(&events));
    all.push(self::events(&[]));
    all.push(off());
    for t in &all {
        assert!(forbidden(t).is_empty(), "{t}");
        assert!(t.lines().last().unwrap().starts_with("Based on: ") && t.ends_with(". Not advice."), "{t}");
    }
    assert!(all.len() > 20);
}

#[test]
fn an_alert_has_the_headline_quoted_the_sources_linked_and_the_why() {
    let e = &samples()[2];
    let t = alert(e);
    assert!(t.starts_with("Market alert: \u{201c}Exchange halts withdrawals\u{201d}\nWhy: rule \"severe\""), "{t}");
    assert!(t.contains("- Feed a: https://a.example/1") && t.contains("- Feed b: https://b.example/2"));
    assert!(t.contains("Tape: BTC -3.0 %"));
    assert!(t.ends_with("Based on: 2 sources (Feed a, Feed b) and the rule \"severe\". Not advice."), "{t}");
    let price_alert = alert(samples().last().unwrap());
    assert!(price_alert.contains("your threshold is 7.0 %") && price_alert.ends_with("Based on: the Kraken price feed and your threshold. Not advice."), "{price_alert}");
}

#[test]
fn the_watchlist_marks_delayed_stale_and_missing_quotes() {
    let t = watchlist(&rows());
    assert!(t.contains("- BTC 59,655 (-2.5 %)\n"), "{t}");
    assert!(t.contains("NVDA 183.41 (-2.5 %) [delayed: close of 2026-11-27]") && t.contains("SOL no quote yet") && t.contains("ETH 1,652 (-2.5 %) [stale]"), "{t}");
    assert_eq!((price(0.1234567), price(12.345), price(1234567.0)), ("0.1235".to_string(), "12.35".to_string(), "1,234,567".to_string()));
}

#[test]
fn a_header_that_is_forbidden_leaves_a_text_without_the_line_not_without_the_footer() {
    let mut e = samples()[2].clone();
    e.why = "it will be fine".into();
    let t = alert(&e);
    assert!(!t.contains("Why:") && t.contains("Market alert:") && t.ends_with("Not advice."), "{t}");
}

#[test]
fn generated_samples_are_clean() {
    use rand::Rng;
    let words = ["will", "safe", "guaranteed", "should buy", "should sell", "bitcoin", "falls", "\u{201c}", "\u{201d}", "Fed", "rates", "WILL", "Safe", "exchange", "halts", "8 %", "\n", "BTC", "\u{0}"];
    let mut rng = rand::rng();
    let mut phrase = |n: usize| -> String { (0..n).map(|_| words[rng.random_range(0..words.len())]).collect::<Vec<_>>().join(" ") };
    for i in 0..300 {
        let mut e = event(&format!("ev_{i}"), 1_795_780_800);
        e.title = phrase(6);
        e.sources = (0..3).map(|n| Source { feed: format!("f{n}"), feed_name: phrase(2), link: format!("https://x.example/{n}"), title: phrase(5), ts: 1_795_780_800 }).collect();
        e.assets = vec![phrase(1)];
        e.tags = vec![phrase(1)];
        e.why = phrase(5);
        e.rule = phrase(1);
        e.numbers = vec![phrase(4)];
        for t in [alert(&e), spoken(&e), details(&e), folded(&[e.clone(), e.clone()]), digest(&phrase(2), &[e.clone()], &[phrase(3)], 1)] {
            assert!(forbidden(&t).is_empty(), "{t}");
            assert!(t.ends_with(". Not advice."), "{t}");
        }
    }
}
