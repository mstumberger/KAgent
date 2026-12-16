use std::io::Write;

use super::*;

#[test]
fn a_ticket_works_once() {
    let t = Tickets::default();
    let t0 = Instant::now();
    let a = t.issue(t0);
    assert_eq!(a.len(), 64);
    assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(a, t.issue(t0), "every ticket is new");
    assert!(t.redeem(&a, t0 + Duration::from_secs(1)));
    assert!(!t.redeem(&a, t0 + Duration::from_secs(2)), "used once");
}

#[test]
fn a_ticket_is_good_for_thirty_seconds() {
    let t = Tickets::default();
    let t0 = Instant::now();
    let a = t.issue(t0);
    let b = t.issue(t0);
    assert!(t.redeem(&a, t0 + TTL - Duration::from_millis(1)), "just inside");
    assert!(!t.redeem(&b, t0 + TTL), "expired at 30 s");
    assert_eq!(t.len(t0 + TTL), 0, "an expired ticket is dropped");
}

#[test]
fn a_wrong_ticket_uses_up_nothing() {
    let t = Tickets::default();
    let t0 = Instant::now();
    let a = t.issue(t0);
    let mut wrong = a.clone();
    wrong.replace_range(0..1, if a.starts_with('0') { "1" } else { "0" });
    for bad in [wrong.as_str(), "", "abc", &"z".repeat(64), &a[..63], &format!("{a}0")] {
        assert!(!t.redeem(bad, t0), "{bad:?}");
    }
    assert!(t.redeem(&a, t0), "the right one still works");
}

#[test]
fn at_most_eight_tickets_are_kept() {
    let t = Tickets::default();
    let t0 = Instant::now();
    let first = t.issue(t0);
    let rest: Vec<String> = (0..MAX).map(|_| t.issue(t0)).collect();
    assert_eq!(t.len(t0), MAX);
    assert!(!t.redeem(&first, t0), "the ninth dropped the oldest");
    assert!(rest.iter().all(|r| t.redeem(r, t0)));
}

#[test]
fn only_a_loopback_peer_with_its_own_origin_may_exchange() {
    let lo: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    let lo6: SocketAddr = "[::1]:40000".parse().unwrap();
    let lan: SocketAddr = "192.168.1.20:40000".parse().unwrap();
    assert!(allowed(&lo, None, 7878) && allowed(&lo6, None, 7878));
    assert!(allowed(&lo, Some("http://127.0.0.1:7878"), 7878) && allowed(&lo, Some("http://localhost:7878"), 7878));
    assert!(!allowed(&lan, None, 7878), "another machine");
    assert!(!allowed(&lo, Some("https://evil.example"), 7878), "a page of another site in the owner's browser");
    assert!(!allowed(&lo, Some("http://127.0.0.1:9999"), 7878), "another local server");
    assert!(!allowed(&lo, Some("null"), 7878), "an opaque origin");
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Log;
    fn make_writer(&'a self) -> Log {
        self.clone()
    }
}

const TOKEN: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

/// The exchange over a real listener (the current-thread runtime, so the captured log sees the handler): one
/// use, a foreign origin refused, and neither the ticket nor the token in any log line.
#[tokio::test]
async fn the_exchange_over_http_gives_the_token_once_and_logs_neither() {
    let log = Log::default();
    let _guard = tracing::subscriber::set_default(tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(log.clone()).finish());
    // With one subscriber alive another thread can switch a log line off for all (see net/guard/tests_actions.rs).
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    tracing::info!("marker of the ticket test");
    let tickets = Arc::new(Tickets::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let door = Door { tickets: tickets.clone(), token: Arc::new(TOKEN.to_string()), port: addr.port() };
    let app: Router = routes(door);
    tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
    let url = format!("http://{addr}/api/ticket/redeem");
    let http = reqwest::Client::new();
    let ticket = tickets.issue(Instant::now());

    // Another site's page in the owner's browser: refused, and the ticket is not used up.
    let r = http.post(&url).header("Origin", "https://evil.example").json(&json!({"ticket": ticket})).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert!(!r.text().await.unwrap().contains(TOKEN));

    let r = http.post(&url).header("Origin", format!("http://127.0.0.1:{}", addr.port())).json(&json!({"ticket": ticket})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v["token"], TOKEN);

    let r = http.post(&url).json(&json!({"ticket": ticket})).send().await.unwrap();
    assert_eq!(r.status(), 401, "used once");
    let body = r.text().await.unwrap();
    assert!(body.contains("ticket_refused") && body.contains(REFUSED) && !body.contains(TOKEN), "{body}");
    let r = http.post(&url).body("not json").header("Content-Type", "application/json").send().await.unwrap();
    assert!(r.status().is_client_error());

    let all = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(all.contains("marker of the ticket test") && all.contains("window ticket accepted"), "the log was captured: {all}");
    assert!(!all.contains(&ticket) && !all.contains(TOKEN), "a ticket or the token in a log line: {all}");
}
