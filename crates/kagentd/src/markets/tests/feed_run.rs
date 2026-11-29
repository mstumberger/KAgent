use super::*;
use crate::markets::types::{Asset, AssetClass, Urgency};

fn rss(items: &[(&str, &str, i64)]) -> String {
    let body: String = items
        .iter()
        .map(|(title, link, ts)| format!("<item><title>{title}</title><link>{link}</link><pubDate>{}</pubDate></item>", chrono::DateTime::from_timestamp(*ts, 0).unwrap().to_rfc2822()))
        .collect();
    format!("<rss><channel><title>T</title>{body}</channel></rss>")
}

fn watch(rig: &Rig) {
    watchlist::save(
        rig.dir.path(),
        watchlist::Watchlist {
            assets: vec![
                Asset { ticker: "BTC".into(), name: "Bitcoin".into(), aliases: vec![], class: AssetClass::Crypto },
                Asset { ticker: "NVDA".into(), name: "Nvidia".into(), aliases: vec![], class: AssetClass::Stock },
            ],
            ..Default::default()
        },
    )
    .unwrap();
}

#[tokio::test]
async fn the_same_story_from_five_feeds_is_one_event_with_its_sources_counted_and_linked() {
    let titles = [
        "Exchange XYZ halts withdrawals after hack",
        "XYZ exchange halts withdrawals after hack, users report",
        "Hack at exchange XYZ: withdrawals halted",
        "Exchange XYZ halts withdrawals after a hack",
        "Crypto exchange XYZ halts withdrawals after hack",
    ];
    let bodies: Vec<String> = titles.iter().enumerate().map(|(n, t)| rss(&[(t, &format!("https://n{n}.example/story"), T0 - 600 + n as i64 * 60)])).collect();
    let paths = ["/a", "/b", "/c", "/d", "/e"];
    let routes: Vec<(&str, Reply)> = paths.iter().zip(&bodies).map(|(p, b)| (*p, Reply::ok("text/xml", b.as_bytes()))).collect();
    let rig = rig(&routes).await;
    watch(&rig);
    for (n, p) in paths.iter().enumerate() {
        rig.markets.read_feed(&rig.def(&format!("f{n}"), p), true).await;
    }
    let events = rig.markets.store.events_since(0, 10);
    assert_eq!(events.len(), 1, "{events:?}");
    let e = &events[0];
    assert_eq!(e.source_count(), 5);
    assert!(e.sources.iter().all(|s| s.link.starts_with("https://n")));
    assert!(e.types.contains(&"exchange_failure".to_string()) && e.types.contains(&"hack".to_string()));
    assert_eq!(e.urgency, Urgency::Now, "two sources or more, a severe type, a hack touches the crypto the list holds: {}", e.why);
    assert_eq!(e.rule, "severe");
}

#[tokio::test]
async fn items_are_new_once_old_ones_are_dropped_and_backlog_is_never_told() {
    let body = rss(&[("Bitcoin slips on profit taking", "https://a.example/1", T0 - 600), ("Old news about bitcoin", "https://a.example/2", T0 - 3 * 86_400), ("Nvidia unveils a chip", "https://a.example/3", T0 - 8 * 3600)]);
    let rig = rig(&[("/f", Reply::ok("text/xml", body.as_bytes()))]).await;
    watch(&rig);
    let def = rig.def("f", "/f");
    let changed = rig.markets.read_feed(&def, true).await;
    assert_eq!(changed.len(), 2, "the three-day-old item is dropped");
    let events = rig.markets.store.events_since(0, 10);
    let nvda = events.iter().find(|e| e.assets == vec!["NVDA"]).unwrap();
    assert!(nvda.told.contains(&"backlog".to_string()) && nvda.urgency == Urgency::Soon, "{nvda:?}");
    // The same body later: nothing is new.
    rig.advance(400);
    assert!(rig.markets.read_feed(&def, false).await.is_empty());
    assert_eq!(rig.markets.store.events_since(0, 10).len(), 2);
}

#[tokio::test]
async fn one_fetch_per_feed_per_five_minutes_and_a_failure_backs_off() {
    let body = rss(&[("Bitcoin up", "https://a.example/1", T0 - 60)]);
    let rig = rig(&[("/f", Reply::ok("text/xml", body.as_bytes())), ("/bad", Reply::with(500, vec![], b"x"))]).await;
    let (good, bad) = (rig.def("g", "/f"), rig.def("b", "/bad"));
    rig.markets.read_feed(&good, false).await;
    rig.advance(120);
    rig.markets.read_feed(&good, false).await;
    rig.markets.read_feed(&good, true).await;
    assert_eq!(rig.fake.seen("/f").len(), 1, "a forced read keeps the 5 minute rule too");
    rig.advance(200);
    rig.markets.read_feed(&good, false).await;
    assert_eq!(rig.fake.seen("/f").len(), 2);
    rig.markets.read_feed(&bad, false).await;
    let s = rig.markets.store.feed_state("b");
    assert_eq!((s.failures, s.error.contains("500")), (1, true));
    rig.advance(301);
    rig.markets.read_feed(&bad, false).await;
    assert_eq!(rig.markets.store.feed_state("b").failures, 2, "tried again after 5 minutes");
    rig.advance(500);
    rig.markets.read_feed(&bad, false).await;
    assert_eq!(rig.fake.seen("/bad").len(), 2, "the second failure waits 10 minutes");
    rig.advance(101);
    rig.markets.read_feed(&bad, false).await;
    assert_eq!(rig.fake.seen("/bad").len(), 3);
}

#[tokio::test]
async fn off_fetches_nothing() {
    let rig = rig(&[("/f", Reply::ok("text/xml", rss(&[("Bitcoin up", "https://a.example/1", T0)]).as_bytes()))]).await;
    assert!(!rig.markets.config().enabled);
    assert!(rig.markets.tick().await.is_empty());
    assert!(rig.fake.requests().is_empty() && rig.fake.admitted().is_empty(), "nothing was asked of the network");
}
