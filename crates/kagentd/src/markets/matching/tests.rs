use super::*;
use crate::markets::watchlist::shipped_aliases;

fn asset(t: &str, name: &str, aliases: &[&str], class: AssetClass) -> Asset {
    Asset { ticker: t.into(), name: name.into(), aliases: aliases.iter().map(|s| s.to_string()).collect(), class }
}

fn list() -> Vec<Asset> {
    vec![asset("BTC", "Bitcoin", &[], AssetClass::Crypto), asset("NVDA", "Nvidia", &["jensen huang's company"], AssetClass::Stock), asset("F", "Ford", &[], AssetClass::Stock), asset("SOL", "", &[], AssetClass::Crypto)]
}

fn assets_of(text: &str) -> Vec<String> {
    match_text(text, &list(), &shipped_aliases()).assets
}

#[test]
fn assets_match_by_ticker_name_alias_and_cashtag() {
    let table: Vec<(&str, Vec<&str>)> = vec![
        ("BTC drops 5% in an hour", vec!["BTC"]),
        ("Bitcoin drops 5% in an hour", vec!["BTC"]),
        ("The cryptocurrency xbt slides", vec!["BTC"]),
        ("Nvidia results top estimates", vec!["NVDA"]),
        ("NVIDIA and Bitcoin both fall", vec!["BTC", "NVDA"]),
        ("Jensen Huang's company announces a chip", vec!["NVDA"]),
        ("$F rallies on trucks", vec!["F"]),
        ("F is a letter and Ford is a company", vec!["F"]),
        ("A letter F in a headline", vec![]),
        ("Solana outage hits validators", vec!["SOL"]),
        ("Bitcoiner convention in Prague", vec![]),
        ("Nvidiaesque styling", vec![]),
        ("Ethereum upgrade is delayed", vec![]),
    ];
    for (text, want) in table {
        assert_eq!(assets_of(text), want, "{text}");
    }
}

#[test]
fn the_owners_own_alias_works_without_the_shipped_table() {
    let a = vec![asset("XYZ", "Xyz Corp", &["the xyz maker"], AssetClass::Stock)];
    let none = HashMap::new();
    assert_eq!(match_text("The XYZ maker reports", &a, &none).assets, vec!["XYZ"]);
    assert_eq!(match_text("Xyz Corp raises guidance", &a, &none).assets, vec!["XYZ"]);
    assert!(match_text("xyzzy", &a, &none).assets.is_empty());
}

#[test]
fn macro_tags_touch_classes_the_watchlist_holds() {
    let m = match_text("Fed raises interest rates by 50 basis points", &list(), &shipped_aliases());
    assert_eq!(m.tags, vec!["rates"]);
    assert_eq!(m.classes, vec![AssetClass::Crypto, AssetClass::Stock]);
    assert!(m.touches() && m.market_wide());
    // Crypto-only tags touch crypto, and nothing when the list holds none.
    let h = match_text("Exchange hack drains $200 million", &list(), &shipped_aliases());
    assert_eq!(h.tags, vec!["hack"]);
    assert_eq!(h.classes, vec![AssetClass::Crypto]);
    assert!(h.touches() && !h.market_wide());
    let stocks_only = vec![asset("NVDA", "Nvidia", &[], AssetClass::Stock)];
    let none = match_text("Exchange hack drains $200 million", &stocks_only, &shipped_aliases());
    assert!(!none.touches(), "a crypto hack does not touch a stocks-only list");
    for (text, tag) in [("Inflation cools: CPI up 2.1%", "inflation"), ("New sanctions on exporters", "sanctions"), ("Regulators open a crackdown", "regulation"), ("Troops advance as the war escalates", "war"), ("Exchange halts withdrawals", "exchange_failure")] {
        assert!(match_text(text, &list(), &shipped_aliases()).tags.contains(&tag.to_string()), "{text}");
    }
    assert!(match_text("Warsaw hosts a forum; the software update ships", &list(), &shipped_aliases()).tags.is_empty());
}

#[test]
fn types_from_the_words_of_a_headline() {
    let table: Vec<(&str, &str)> = vec![
        ("Exchange XYZ halts withdrawals after hack", "exchange_failure"),
        ("Hackers drained $200 million from a bridge", "hack"),
        ("Fed holds an emergency meeting on rates", "emergency_rate"),
        ("NYSE trading halted after glitch", "trading_halt"),
        ("Lender files for Chapter 11 bankruptcy", "bankruptcy"),
        ("ECB announces a rate decision", "rates"),
        ("Nvidia earnings beat", "earnings"),
        ("Opinion: why bitcoin is doomed", "opinion"),
        ("Bitcoin price prediction: could hit $200k", "prediction"),
        ("Sponsored: ten coins to watch", "sponsored"),
    ];
    for (text, want) in table {
        assert!(type_hints(text).contains(&want.to_string()), "{text}: {:?}", type_hints(text));
    }
    assert!(type_hints("Markets close mixed on Tuesday").is_empty());
    assert!(!type_hints("Cryptography conference opens").contains(&"hack".to_string()));
}
