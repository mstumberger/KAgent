use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::web::fake::{Fake, Reply};

const FED: &str = include_str!("../fixtures/fed-press.xml");

fn reader(fake: &Fake) -> Reader {
    Reader { transport: Transport { egress: fake.egress(), user_agent: "KAgent/test".into(), accept: "application/rss+xml".into(), timeout: Duration::from_secs(5) } }
}

fn state() -> FeedState {
    FeedState { id: "f".into(), ..FeedState::default() }
}

#[tokio::test]
async fn a_feed_is_read_through_the_egress_with_its_validators_kept() {
    let with_tags = Reply::with(200, vec![("content-type", "text/xml".into()), ("etag", "\"abc\"".into()), ("last-modified", "Wed, 25 Nov 2026 20:00:15 GMT".into())], FED.as_bytes());
    let fake = Fake::start(&[("/feed.xml", with_tags), ("/gone", Reply::with(304, vec![], b"")), ("/moved", Reply::redirect(301, "/feed.xml"))]).await;
    let r = reader(&fake);
    let Outcome::Feed { feed, etag, last_modified } = r.fetch(&fake.url("/feed.xml"), None, None).await.unwrap() else { panic!("a feed") };
    assert_eq!(feed.items.len(), 3);
    assert_eq!((etag.as_deref(), last_modified.as_deref()), (Some("\"abc\""), Some("Wed, 25 Nov 2026 20:00:15 GMT")));
    // The validators go out on the next request, and a 304 is "no change".
    assert!(matches!(r.fetch(&fake.url("/gone"), Some("\"abc\""), Some("Wed, 25 Nov 2026 20:00:15 GMT")).await.unwrap(), Outcome::NotModified));
    let seen = fake.seen("/gone");
    assert_eq!((seen[0].header("if-none-match"), seen[0].header("if-modified-since")), ("\"abc\"", "Wed, 25 Nov 2026 20:00:15 GMT"));
    // A redirect is followed by hand, and every hop went through the egress.
    assert!(matches!(r.fetch(&fake.url("/moved"), None, None).await.unwrap(), Outcome::Feed { .. }));
    assert!(fake.admitted().iter().any(|u| u.ends_with("/moved")) && fake.admitted().iter().filter(|u| u.ends_with("/feed.xml")).count() >= 2);
}

#[tokio::test]
async fn failures_say_why_and_a_redirect_to_a_local_address_is_stopped() {
    let page = Reply::ok("text/html", b"<html><body>hello</body></html>");
    let big = Reply::chunked("text/xml", vec![b'x'; MAX_BODY + 1000]);
    let fake = Fake::start(&[("/404", Reply::with(404, vec![], b"no")), ("/html", page), ("/big", big), ("/local", Reply::redirect(302, "http://127.0.0.1:1/x")), ("/loop", Reply::redirect(302, "/loop")), ("/never", Reply::NEVER)]).await;
    let r = reader(&fake);
    for (path, want) in [("/404", "answered 404"), ("/html", "not a feed"), ("/big", "larger than"), ("/local", "local or private address"), ("/loop", "too many redirects"), ("/nope", "answered 404")] {
        let e = r.fetch(&fake.url(path), None, None).await.map(|_| ()).unwrap_err();
        assert!(e.contains(want), "{path}: {e}");
    }
    assert!(r.fetch("file:///etc/passwd", None, None).await.is_err());
    assert!(r.fetch("http://localhost/feed", None, None).await.is_err());
    let _ = Arc::new(fake);
}

#[test]
fn one_fetch_per_five_minutes_and_a_backoff_that_doubles() {
    let mut s = state();
    assert!(due(&s, 1_000_000), "never fetched");
    s.last_fetch = 1_000_000;
    assert!(!due(&s, 1_000_000 + 299) && due(&s, 1_000_000 + 300));
    let mut waits = Vec::new();
    for n in 0..8 {
        let at = 2_000_000 + n * 100_000;
        s = failed(s, at, "boom");
        waits.push(s.next_try - at);
        assert!(!due(&s, at + 299));
    }
    assert_eq!(waits, [300, 600, 1200, 2400, 4800, 7200, 7200, 7200], "5, 10, 20, 40 minutes, at most 2 hours");
}
