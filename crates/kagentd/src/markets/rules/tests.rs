use super::*;

fn tickers() -> Vec<String> {
    vec!["BTC".into(), "ETH".into()]
}

fn ok(text: &str) -> Rule {
    let mut r = Rule::parse_text(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    r.check(&tickers()).unwrap_or_else(|e| panic!("{text}: {e}"));
    r.name = "n".into();
    r
}

#[test]
fn the_text_form_round_trips_and_the_words_come_from_the_fields() {
    for text in ["ETH drawdown 20% 90d", "BTC price_below 50000", "BTC fall 15% 7d cooldown 48h", "ETH volatility_ratio 2x 30d", "ETH below_average 0% 200d"] {
        let r = ok(text);
        assert_eq!(r.text(), text, "{r:?}");
    }
    assert_eq!(ok("eth drawdown 20 90d").words(), "ETH is at least 20 % below its highest close of the last 90 days");
    assert_eq!(ok("$btc price_below 49,500").words(), "BTC is at or under 49,500");
    assert_eq!(ok("BTC below_average 90d").value, 0.0, "a margin may be left out");
    assert_eq!(ok("BTC drawdown 10% cooldown 6h 30d").cooldown_hours, 6, "any order");
}

#[test]
fn every_refusal_names_the_field() {
    let bad = |text: &str| Rule::parse_text(text).and_then(|r| r.check(&tickers())).unwrap_err();
    assert!(bad("ETH").contains("read it as: TICKER condition value"));
    assert!(bad("ETH sparkle 3% 4d").contains("condition: one of drawdown"));
    assert!(bad("ETH drawdown 20%").contains("needs a window"));
    assert!(bad("ETH drawdown 90d").contains("needs a value"));
    assert!(bad("ETH drawdown lots 90d").contains("read it as"));
    assert!(bad("DOGE drawdown 20% 90d").contains("DOGE is not on the watchlist"));
    assert!(bad("ETH drawdown 0.1% 90d").contains("value for drawdown is 0.5 to 95 (percent)"));
    assert!(bad("ETH drawdown 99% 90d").contains("0.5 to 95"));
    assert!(bad("ETH drawdown 20% 1d").contains("days for drawdown is 2 to 400"));
    assert!(bad("ETH drawdown 20% 900d").contains("2 to 400"));
    assert!(bad("ETH price_below 0").contains("value for price_below is a price above 0"));
    assert!(bad("ETH volatility_ratio 1x 30d").contains("1.1 to 20 (times)"));
    assert!(bad("ETH drawdown 20% 90d cooldown 0h").contains("cooldown is 1 to 720 hours"));
    assert!(bad("ETH drawdown 20% 90d cooldown 9000h").contains("1 to 720"));
    let mut p = Rule::parse_text("ETH price_below 5").unwrap();
    p.days = 3;
    assert!(p.check(&tickers()).unwrap_err().contains("price_below has no window: leave days out"));
    p.days = 0;
    p.value = f64::NAN;
    assert!(p.check(&tickers()).is_err());
    p.value = 5.0;
    p.name = "  ".into();
    assert!(p.check(&tickers()).unwrap_err().contains("name of 1 to 60"));
    p.name = "x".repeat(61);
    assert!(p.check(&tickers()).is_err());
    p.name = "a\nb".into();
    assert!(p.check(&tickers()).unwrap_err().contains("control character"));
}

#[test]
fn the_file_round_trips_ids_count_up_and_a_typo_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load(dir.path()).rules.is_empty());
    let a = Rule { id: "r1".into(), ..ok("ETH drawdown 20% 90d") };
    let b = Rule { id: next_id(std::slice::from_ref(&a)), ..ok("BTC price_below 5") };
    assert_eq!(b.id, "r2");
    save(dir.path(), &RulesFile { schema_version: 1, rules: vec![a.clone(), b] }).unwrap();
    assert_eq!(load(dir.path()).rules.len(), 2);
    assert!(!load(dir.path()).rules[0].enabled, "a rule is off until the owner switches it on");
    std::fs::write(path(dir.path()), r#"{"schemaVersion":1,"rules":[{"id":"r1","name":"n","ticker":"A","condition":"drawdown","enabeld":true}]}"#).unwrap();
    assert!(load(dir.path()).rules.is_empty(), "deny_unknown_fields: a typo means no rules, never a rule that is on by accident");
    assert_eq!(next_id(&[]), "r1");
}

#[test]
fn the_list_has_room_for_100_rules_and_10_for_an_asset() {
    let mut all: Vec<Rule> = (0..10).map(|i| Rule { id: format!("r{i}"), ..ok("ETH drawdown 20% 90d") }).collect();
    let more = ok("ETH drawdown 30% 90d");
    assert!(room(&all, &more, None).unwrap_err().contains("at most 10 rules for one asset"));
    assert!(room(&all, &more, Some("r3")).is_ok(), "an edit replaces one");
    assert!(room(&all, &ok("BTC drawdown 30% 90d"), None).is_ok());
    all = (0..100).map(|i| Rule { id: format!("r{i}"), ticker: format!("T{i}"), ..ok("ETH drawdown 20% 90d") }).collect();
    assert!(room(&all, &ok("BTC drawdown 30% 90d"), None).unwrap_err().contains("at most 100 rules"));
}
