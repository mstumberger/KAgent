use axum::extract::Query;
use axum::routing::any;
use axum::Router;
use futures::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use super::*;

fn other(a: &str) -> String {
    let mut wrong = a.to_string();
    wrong.replace_range(0..1, if a.starts_with('0') { "1" } else { "0" });
    wrong
}

#[test]
fn a_ticket_works_once_and_every_ticket_is_new() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let a = t.issue(Purpose::Events, t0);
    assert!(a.len() == 64 && a.bytes().all(|b| b.is_ascii_hexdigit()), "{a}");
    assert_ne!(a, t.issue(Purpose::Events, t0));
    assert!(t.redeem(&a, &Purpose::Events, t0 + Duration::from_secs(1)));
    assert!(!t.redeem(&a, &Purpose::Events, t0 + Duration::from_secs(2)), "a replayed ticket is refused");
}

#[test]
fn a_ticket_expires_after_thirty_seconds() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let (a, b) = (t.issue(Purpose::Events, t0), t.issue(Purpose::Events, t0));
    assert!(t.redeem(&a, &Purpose::Events, t0 + TTL - Duration::from_millis(1)), "just inside");
    assert!(!t.redeem(&b, &Purpose::Events, t0 + TTL), "expired at 30 s");
    assert_eq!(t.len(t0 + TTL), 0, "an expired ticket is dropped");
}

#[test]
fn a_ticket_is_bound_to_its_socket_and_session_and_is_used_up_elsewhere() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let ev = t.issue(Purpose::Events, t0);
    assert!(!t.redeem(&ev, &Purpose::Live(None), t0), "an events ticket does not open voice");
    assert!(!t.redeem(&ev, &Purpose::Events, t0), "and it is used up by the try");
    let live = t.issue(Purpose::Live(Some("s1".into())), t0);
    assert!(!t.redeem(&live, &Purpose::Live(Some("s2".into())), t0), "another session");
    assert!(!t.redeem(&live, &Purpose::Live(Some("s1".into())), t0), "used up");
    let new = t.issue(Purpose::Live(None), t0);
    assert!(!t.redeem(&new, &Purpose::Live(Some("s1".into())), t0), "a ticket for a new session does not open an old one");
    let new = t.issue(Purpose::Live(None), t0);
    assert!(!t.redeem(&new, &Purpose::Events, t0));
    let ok = t.issue(Purpose::Live(Some("s1".into())), t0);
    assert!(t.redeem(&ok, &Purpose::Live(Some("s1".into())), t0));
}

#[test]
fn a_guessed_or_malformed_ticket_uses_up_nothing() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let a = t.issue(Purpose::Events, t0);
    let wrong = other(&a);
    for bad in [wrong.as_str(), "", "abc", &"z".repeat(64), &a[..63], &format!("{a}0"), &a.to_uppercase().replace(|c: char| c.is_ascii_digit(), "g")] {
        assert!(!t.redeem(bad, &Purpose::Events, t0), "{bad:?}");
    }
    assert!(t.redeem(&a, &Purpose::Events, t0), "the right one still works");
}

#[test]
fn at_most_thirty_two_tickets_are_kept() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let first = t.issue(Purpose::Events, t0);
    for _ in 0..MAX {
        t.issue(Purpose::Events, t0);
    }
    assert_eq!(t.len(t0), MAX);
    assert!(!t.redeem(&first, &Purpose::Events, t0), "the oldest was dropped");
}

#[test]
fn the_route_checks_its_body() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let v = issue_for(&t, json!({"socket": "events"}), t0).unwrap();
    assert_eq!(v["expiresInSecs"], 30);
    assert!(t.redeem(v["ticket"].as_str().unwrap(), &Purpose::Events, t0));
    let v = issue_for(&t, json!({"socket": "live", "session": "s9"}), t0).unwrap();
    assert!(t.redeem(v["ticket"].as_str().unwrap(), &Purpose::Live(Some("s9".into())), t0));
    let v = issue_for(&t, json!({"socket": "live", "session": ""}), t0).unwrap();
    assert!(t.redeem(v["ticket"].as_str().unwrap(), &Purpose::Live(None), t0), "an empty session is a new one");
    for bad in [json!({}), json!({"socket": "other"}), json!({"socket": "events", "session": "s1"}), json!({"socket": "events", "token": "x"}), json!("events")] {
        assert!(issue_for(&t, bad.clone(), t0).is_err(), "{bad}");
    }
}

#[test]
fn only_no_origin_or_the_daemons_own_may_open_a_socket() {
    for ok in [None, Some("http://127.0.0.1:7878"), Some("http://localhost:7878")] {
        assert!(origin_allowed(ok, 7878), "{ok:?}");
    }
    for bad in ["https://evil.example", "http://127.0.0.1:5173", "http://127.0.0.1:7879", "null", "chrome-extension://abc", "http://127.0.0.1:7878.evil.example", "https://127.0.0.1:7878", ""] {
        assert!(!origin_allowed(Some(bad), 7878), "{bad}");
    }
}

fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn with_origin(o: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(axum::http::header::ORIGIN, o.parse().unwrap());
    h
}

#[test]
fn the_gate_checks_the_origin_before_the_ticket_and_never_compares_an_old_token() {
    let t = SocketTickets::default();
    let t0 = Instant::now();
    let a = t.issue(Purpose::Events, t0);
    let foreign = with_origin("https://evil.example");
    assert_eq!(gate(&t, &foreign, &q(&[("ticket", &a)]), &Purpose::Events, 7878, t0), Gate::Forbidden);
    assert_eq!(gate(&t, &foreign, &q(&[("token", "x")]), &Purpose::Events, 7878, t0), Gate::Forbidden, "an old page of another origin too");
    assert_eq!(t.len(t0), 1, "a foreign origin uses no ticket up");
    assert_eq!(gate(&t, &HeaderMap::new(), &q(&[]), &Purpose::Events, 7878, t0), Gate::Refused);
    assert_eq!(gate(&t, &HeaderMap::new(), &q(&[("token", "anything")]), &Purpose::Events, 7878, t0), Gate::OldPage);
    assert_eq!(gate(&t, &HeaderMap::new(), &q(&[("ticket", "nope"), ("token", "x")]), &Purpose::Events, 7878, t0), Gate::Refused, "a ticket is judged as a ticket");
    let own = with_origin("http://127.0.0.1:7878");
    assert_eq!(gate(&t, &own, &q(&[("ticket", &a)]), &Purpose::Events, 7878, t0), Gate::Open);
    assert_eq!(gate(&t, &own, &q(&[("ticket", &a)]), &Purpose::Events, 7878, t0), Gate::Refused, "replayed");
    assert_eq!(refusal(&Gate::Forbidden).unwrap().status(), 403);
    assert_eq!(refusal(&Gate::Refused).unwrap().status(), 401);
    assert!(refusal(&Gate::Open).is_none() && refusal(&Gate::OldPage).is_none());
}

/// A loopback server whose two sockets go through the same gate, refusal and old-page answer as `ws.rs` and `live/mod.rs` (the real
/// handlers need the daemon's whole state); an opened socket says "hello".
async fn serve(tickets: Arc<SocketTickets>) -> (String, u16) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = move |kind: &'static str| {
        let tickets = tickets.clone();
        move |headers: HeaderMap, Query(p): Query<HashMap<String, String>>, ws: WebSocketUpgrade| {
            let tickets = tickets.clone();
            async move {
                let purpose = if kind == "events" { Purpose::Events } else { Purpose::Live(p.get("session").cloned().filter(|s| !s.is_empty())) };
                let g = gate(&tickets, &headers, &p, &purpose, port, Instant::now());
                if let Some(r) = refusal(&g) {
                    return r;
                }
                if g == Gate::OldPage {
                    return tell_old_page(ws, json!({"type": "status", "status": "error", "detail": OLD_PAGE}));
                }
                ws.on_upgrade(|mut s: WebSocket| async move {
                    let _ = s.send(Message::Text("hello".into())).await;
                })
            }
        }
    };
    let app = Router::new().route("/ws", any(handler("events"))).route("/live", any(handler("live")));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("ws://127.0.0.1:{port}"), port)
}

async fn open(url: &str, origin: Option<&str>) -> Result<String, u16> {
    let mut req = url.into_client_request().unwrap();
    if let Some(o) = origin {
        req.headers_mut().insert("origin", o.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((mut s, _)) => match s.next().await {
            Some(Ok(WsMessage::Text(t))) => {
                let close = s.next().await;
                Ok(match close {
                    Some(Ok(WsMessage::Close(Some(f)))) => format!("{t} | close {}", u16::from(f.code)),
                    _ => t.to_string(),
                })
            }
            other => Ok(format!("{other:?}")),
        },
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => Err(res.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

#[tokio::test]
async fn both_sockets_open_once_with_their_ticket_and_refuse_a_foreign_origin_a_replay_and_the_old_token() {
    let tickets = Arc::new(SocketTickets::default());
    let (base, port) = serve(tickets.clone()).await;
    let own = format!("http://127.0.0.1:{port}");
    let now = Instant::now;

    let a = tickets.issue(Purpose::Events, now());
    assert_eq!(open(&format!("{base}/ws?ticket={a}"), Some(&own)).await, Ok("hello".into()));
    assert_eq!(open(&format!("{base}/ws?ticket={a}"), Some(&own)).await, Err(401), "replayed");
    let v = tickets.issue(Purpose::Live(Some("s1".into())), now());
    assert_eq!(open(&format!("{base}/live?ticket={v}&session=s2"), None).await, Err(401), "another session");
    let v = tickets.issue(Purpose::Live(Some("s1".into())), now());
    assert_eq!(open(&format!("{base}/live?ticket={v}&session=s1"), None).await, Ok("hello".into()), "no Origin: a program");
    let e = tickets.issue(Purpose::Events, now());
    assert_eq!(open(&format!("{base}/live?ticket={e}"), None).await, Err(401), "an events ticket does not open voice");

    for path in ["ws", "live"] {
        let t = tickets.issue(if path == "ws" { Purpose::Events } else { Purpose::Live(None) }, now());
        for o in ["https://evil.example", "http://127.0.0.1:1", "null"] {
            assert_eq!(open(&format!("{base}/{path}?ticket={t}"), Some(o)).await, Err(403), "{path} from {o}");
        }
        assert_eq!(open(&format!("{base}/{path}?ticket={t}"), Some(&own)).await, Ok("hello".into()), "{path}: the foreign tries used nothing up");
        assert_eq!(open(&format!("{base}/{path}"), None).await, Err(401), "{path} without a ticket");
        let guessed = other(&t);
        assert_eq!(open(&format!("{base}/{path}?ticket={guessed}"), None).await, Err(401), "{path} guessed");
        let told = open(&format!("{base}/{path}?token=0123"), Some(&own)).await.unwrap();
        assert!(told.contains("Reload it") && told.ends_with("close 4001"), "{path}: {told}");
    }
}
