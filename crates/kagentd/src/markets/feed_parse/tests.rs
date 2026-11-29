use super::*;

const FED: &str = include_str!("../fixtures/fed-press.xml");
const SEC: &str = include_str!("../fixtures/sec-press.xml");
const BBC: &str = include_str!("../fixtures/bbc-business.xml");

#[test]
fn the_recorded_fed_feed_reads_cdata_links_and_dates() {
    let feed = parse(FED, "https://www.federalreserve.gov/feeds/press_all.xml");
    assert_eq!(feed.title, "FRB: Press Release - All Releases");
    assert_eq!(feed.items.len(), 3);
    let first = &feed.items[0];
    assert!(first.title.starts_with("Agencies announce dollar thresholds for applicability"));
    assert_eq!(first.link, "https://www.federalreserve.gov/newsevents/pressreleases/bcreg20261125b.htm");
    assert_eq!(first.key, first.link, "the guid is the link here");
    assert_eq!(first.published, parse_date("Wed, 25 Nov 2026 20:00:00 GMT"));
    assert_eq!(first.published, Some(1_795_636_800));
}

#[test]
fn the_recorded_sec_and_bbc_feeds_read() {
    let sec = parse(SEC, "https://www.sec.gov/news/pressreleases.rss");
    assert!(!sec.items.is_empty() && sec.items.iter().all(|i| i.link.starts_with("https://www.sec.gov/") && i.published.is_some()), "{sec:?}");
    let bbc = parse(BBC, "https://feeds.bbci.co.uk/news/business/rss.xml");
    assert_eq!(bbc.items.len(), 3);
    assert!(bbc.items.iter().all(|i| i.link.starts_with("https://www.bbc.") && !i.title.contains('<')));
}

#[test]
fn atom_with_href_links_a_base_and_relative_links() {
    let atom = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom" xml:base="https://news.example/"><title>Atom News</title>
      <entry><title type="html">Bitcoin &amp;amp; ether slide</title><link rel="self" href="/self"/><link rel="alternate" href="a/1"/><id>tag:x,1</id>
      <updated>2026-11-28T10:00:00+01:00</updated><summary>Short &lt;b&gt;text&lt;/b&gt;</summary></entry>
      <entry><title>No date</title><link href="https://other.example/2"/><id>2</id></entry></feed>"#;
    let feed = parse(atom, "https://news.example/feed");
    assert_eq!(feed.title, "Atom News");
    assert_eq!(feed.items.len(), 2);
    assert_eq!(feed.items[0].title, "Bitcoin & ether slide");
    assert_eq!(feed.items[0].link, "https://news.example/a/1");
    assert_eq!(feed.items[0].published, Some(1_795_856_400));
    assert_eq!(feed.items[0].summary, "Short text");
    assert_eq!(feed.items[1].published, None);
    assert_eq!(feed.items[1].key, "2");
}

#[test]
fn relative_links_resolve_against_the_feed_and_unsafe_ones_are_dropped() {
    let rss = "<rss><channel><item><title>A</title><link>/story/1</link></item><item><title>B</title><link>javascript:alert(1)</link></item><item><title>C</title><link>ftp://x/y</link></item></channel></rss>";
    let feed = parse(rss, "https://feeds.example/rss.xml");
    assert_eq!(feed.items[0].link, "https://feeds.example/story/1");
    assert_eq!(feed.items[1].link, "");
    assert_eq!(feed.items[2].link, "");
}

#[test]
fn malformed_feeds_give_what_can_be_read() {
    // Unclosed tags, a mismatched close, a stray ampersand, no channel, no date.
    let rss = "<rss><item><title>Fed holds rates & waits<link>https://a.example/1</item><item><title>Second</titl><guid>g2</guid></item><item><link>https://a.example/3</link></item>";
    let feed = parse(rss, "https://a.example/rss");
    assert_eq!(feed.items.len(), 2, "an item without a title is dropped: {feed:?}");
    assert!(feed.items[0].title.starts_with("Fed holds rates & waits"));
    assert_eq!(feed.items[1].key, "g2");
    assert!(parse("", "https://a.example/").items.is_empty());
    assert!(parse("<html><body>not a feed</body></html>", "https://a.example/").items.is_empty());
    assert!(parse("\u{0}\u{1}<<<>>>&&&", "https://a.example/").items.is_empty());
}

#[test]
fn a_huge_item_and_too_many_items_are_cut() {
    let big = "x".repeat(3_000_000);
    let rss = format!("<rss><channel><item><title>Big</title><description>{big}</description></item></channel></rss>");
    let feed = parse(&rss, "https://a.example/rss");
    assert_eq!(feed.items.len(), 1);
    assert!(feed.items[0].summary.chars().count() <= SUMMARY_MAX + 3);
    let many: String = (0..500).map(|n| format!("<item><title>Story {n}</title></item>")).collect();
    assert_eq!(parse(&format!("<rss><channel>{many}</channel></rss>"), "https://a.example/").items.len(), MAX_ITEMS);
    let long_title = "w ".repeat(1000);
    let t = parse(&format!("<rss><item><title>{long_title}</title></item></rss>"), "https://a.example/");
    assert!(t.items[0].title.chars().count() <= TITLE_MAX + 3);
}

#[test]
fn dates_in_the_forms_feeds_use() {
    for (raw, want) in [
        ("Thu, 26 Nov 2026 15:00:00 Z", Some(1_795_705_200)),
        ("Sat, 28 Nov 2026 09:00:00 +0100", Some(1_795_852_800)),
        ("Fri, 27 Nov 2026 17:13 GMT", Some(1_795_799_580)),
        ("2026-11-28T10:00:00Z", Some(1_795_860_000)),
        ("2026-11-28 10:00:00", Some(1_795_860_000)),
        ("yesterday", None),
        ("", None),
    ] {
        if let Some(want) = want {
            assert_eq!(parse_date(raw), Some(want), "{raw}");
        } else {
            assert_eq!(parse_date(raw), None, "{raw}");
        }
    }
}
