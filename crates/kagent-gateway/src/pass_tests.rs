//! Pass-through (remote.md section 8.2) on a connection without its TLS, against a stand-in daemon that keeps what it gets.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::remote::wire::ToDaemon;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::apk::Offer;
use crate::control::GatewayKey;
use crate::line::{IDLE, SLOW};
use crate::pass::{converse, Daemon};
use crate::sessions::{Seat, Sessions, LINGER};
use crate::test_rig::{key_text, read_until, Backend};

const ID: &str = "d_1a2b3c4d";
const OK: &str = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";

pub struct Phone {
    pub io: DuplexStream,
    seat: Seat,
    _said: mpsc::UnboundedReceiver<ToDaemon>,
    pub task: JoinHandle<()>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn connect(port: u16) -> Phone {
    connect_offering(port, Arc::default())
}

/// With this app in the release.
pub fn connect_offering(port: u16, offer: Arc<Offer>) -> Phone {
    let (say, said) = mpsc::unbounded_channel();
    let seat = Sessions::new(say, LINGER).enter(ID).unwrap();
    let (io, ours) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(converse(ours, daemon(port), seat.presence(), offer, std::future::pending()));
    Phone { io, seat, _said: said, task }
}

impl Phone {
    pub fn seat(&self) -> &Seat {
        &self.seat
    }

    /// Send and read until the Gateway closes.
    pub async fn ask(mut self, request: &str) -> String {
        self.io.write_all(request.as_bytes()).await.unwrap();
        let mut out = String::new();
        tokio::time::timeout(Duration::from_secs(3600), self.io.read_to_string(&mut out)).await.expect("neither answers nor closes").unwrap();
        out
    }
}

pub fn daemon(port: u16) -> Daemon {
    Daemon { port, key: GatewayKey::parse(key_text().as_bytes()).unwrap() }
}

/// `request` on a connection of its own, which closes after the answer.
pub async fn once(port: u16, line: &str, headers: &str) -> String {
    connect(port).ask(&format!("{line} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}\r\n")).await
}

pub fn status(answer: &str) -> u16 {
    answer.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or_else(|| panic!("no answer: {answer:?}"))
}

/// The header lines of a request, in the order of their names.
pub fn lines(request: &str) -> Vec<String> {
    let mut lines: Vec<String> = request.split_once("\r\n\r\n").unwrap().0.lines().skip(1).map(str::to_string).collect();
    lines.sort();
    lines
}

#[tokio::test]
async fn the_daemon_gets_the_list_and_the_gateways_own_and_nothing_else() {
    let b = Backend::saying(OK).await;
    let sent = "Accept: application/json\r\nAccept-Language: sl\r\nContent-Type: text/plain\r\nContent-Length: 3\r\nRange: bytes=0-1\r\nIf-Range: \"e\"\r\nIf-None-Match: \"e\"\r\nIf-Modified-Since: x\r\n\
X-KAgent-Step-Up: su_1.a\r\nX-KAgent-Step-Up: su_2.b\r\nAuthorization: Bearer owner\r\nauthorization: Bearer gk_x\r\nX-KAgent-Device: d_ffffffff\r\nx-kagent-device: d_00000001\r\n\
X-KAgent-Remote-Session: rs_00000000\r\nCookie: a=b\r\nX-Forwarded-For: 127.0.0.1\r\nForwarded: for=x\r\nX-KAgent-Source: 10.0.0.1\r\nX-KAgent-App: 7\r\nUser-Agent: okhttp\r\nTE: trailers\r\n\
Upgrade: websocket\r\nExpect: x\r\nProxy-Authorization: x\r\nReferer: http://x\r\nAccept-Encoding: gzip\r\n";
    let phone = connect(b.port);
    let session = phone.seat.presence().session().to_string();
    let answer = phone.ask(&format!("PUT /api/x%2Fy?q=%0a&t=1 HTTP/1.1\r\nHost: evil.example\r\nConnection: close, x-kagent-step-up\r\n{sent}\r\nabc")).await;
    assert_eq!(status(&answer), 200, "{answer}");
    let seen = b.seen();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].starts_with("PUT /api/x%2Fy?q=%0a&t=1 HTTP/1.1\r\n") && seen[0].ends_with("\r\n\r\nabc"), "{}", seen[0]);
    let want = [
        "accept-language: sl".to_string(),
        "accept: application/json".into(),
        format!("authorization: Bearer {}", key_text()),
        "content-length: 3".into(),
        "content-type: text/plain".into(),
        format!("host: 127.0.0.1:{}", b.port),
        "if-modified-since: x".into(),
        "if-none-match: \"e\"".into(),
        "if-range: \"e\"".into(),
        "range: bytes=0-1".into(),
        format!("x-kagent-device: {ID}"),
        format!("x-kagent-remote-session: {session}"),
        "x-kagent-step-up: su_1.a".into(),
        "x-kagent-step-up: su_2.b".into(),
    ];
    assert_eq!(lines(&seen[0]), want);
}

#[tokio::test]
async fn the_answer_comes_back_as_it_is() {
    let b = Backend::saying("HTTP/1.1 206 Partial Content\r\nX-Odd: 1\r\nx-odd: 2\r\ncontent-range: bytes 0-1/9\r\ndate: Sun, 27 Dec 2026 10:00:00 GMT\r\ncontent-length: 2\r\nkeep-alive: timeout=5\r\nconnection: keep-alive\r\n\r\nab").await;
    let answer = once(b.port, "GET /api/file", "").await;
    assert!(answer.starts_with("HTTP/1.1 206 ") && answer.ends_with("\r\n\r\nab"), "{answer}");
    assert_eq!(lines(&answer), ["connection: close", "content-length: 2", "content-range: bytes 0-1/9", "date: Sun, 27 Dec 2026 10:00:00 GMT", "x-odd: 1", "x-odd: 2"]);
    for (said, want) in [("HTTP/1.1 418 x\r\ncontent-length: 1\r\n\r\nx", 418), ("HTTP/1.1 204 x\r\n\r\n", 204), ("HTTP/1.1 401 x\r\ncontent-length: 35\r\n\r\n{\"error\":{\"code\":\"unauthorized\"}}  ", 401)] {
        let b = Backend::saying(said).await;
        let answer = once(b.port, "GET /api/x", "").await;
        assert_eq!(status(&answer), want);
        assert_eq!(answer.split_once("\r\n\r\n").unwrap().1, said.split_once("\r\n\r\n").unwrap().1);
    }
}

#[tokio::test]
async fn an_answer_streams_and_so_does_a_body() {
    let (step, steps) = mpsc::unbounded_channel::<&'static str>();
    let steps = Arc::new(tokio::sync::Mutex::new(steps));
    let b = Backend::new(move |_, mut tcp| {
        let steps = steps.clone();
        async move {
            while let Some(text) = steps.lock().await.recv().await {
                tcp.write_all(text.as_bytes()).await.unwrap();
            }
        }
    })
    .await;
    let mut phone = connect(b.port);
    phone.io.write_all(b"POST /api/x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n").await.unwrap();
    phone.io.write_all(b"2\r\nde\r\n0\r\nX-Trailer: x\r\n\r\n").await.unwrap();
    step.send("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfirst\r\n").unwrap();
    // The first piece is here while the daemon still holds the second.
    let got = read_until(&mut phone.io, |t| t.contains("first")).await;
    assert!(!got.contains("second") && got.to_lowercase().contains("transfer-encoding: chunked"), "{got}");
    step.send("6\r\nsecond\r\n0\r\n\r\n").unwrap();
    read_until(&mut phone.io, |t| t.ends_with("0\r\n\r\n") && t.contains("second")).await;
    let seen = b.seen().remove(0);
    let body = seen.split_once("\r\n\r\n").unwrap().1;
    assert!(body.contains("abc") && body.contains("de") && !seen.to_lowercase().contains("x-trailer"), "{seen}");
}

#[tokio::test]
async fn what_the_gateway_answers_itself_never_reaches_the_daemon() {
    let b = Backend::saying(OK).await;
    for path in ["/", "/index.html", "/api/agent/status", "/api/capture", "/api/gateway/control", "/api/gateway/pair", "/api/ticket/redeem", "/api/calendar/oauth/callback?code=x", "/gateway/version", "/gateway/apk", "/gateway/x", "/api/%61gent/status"] {
        // The version is answered, below.
        for method in ["GET", "POST"].into_iter().filter(|m| (*m, path) != ("GET", "/gateway/version")) {
            let answer = once(b.port, &format!("{method} {path}"), "").await;
            assert!(status(&answer) == 404 && answer.contains(r#""code":"not_found""#), "{method} {path}: {answer}");
        }
    }
    for target in ["/api/../x", "/api/%2e%2e/x", "//api", "/api\\x", "/api/%00", "/api/a%2f..%2fagent", "http://127.0.0.1/api/state", "HTTP://x/api/state", "*", "/api/x#y"] {
        let answer = once(b.port, &format!("GET {target}"), "").await;
        assert!(status(&answer) == 400 && answer.contains(r#""code":"invalid_input""#), "{target}: {answer}");
    }
    for twice in ["Content-Length: 1\r\nContent-Length: 1\r\n", "Content-Length: 1\r\nTransfer-Encoding: chunked\r\n"] {
        assert_eq!(status(&once(b.port, "POST /api/x", twice).await), 400);
    }
    for origin in ["http://127.0.0.1:7878", "null", ""] {
        let answer = once(b.port, "GET /api/state", &format!("Origin: {origin}\r\n")).await;
        assert!(status(&answer) == 403 && answer.contains(r#""code":"forbidden""#), "{answer}");
    }
    assert!(once(b.port, "GET /gateway/health", "").await.ends_with("\r\n\r\n{\"ok\":true}"));
    let version = once(b.port, "GET /gateway/version", "").await;
    assert!(status(&version) == 200 && version.contains(r#""apk":null"#), "{version}");
    assert_eq!(b.seen(), Vec::<String>::new());
}

#[tokio::test]
async fn a_daemon_that_does_not_answer_or_refuses_the_key() {
    let nobody = crate::test_rig::free_port();
    let answer = once(nobody, "GET /api/state", "").await;
    assert!(status(&answer) == 503 && answer.contains(r#""code":"daemon_unreachable""#), "{answer}");
    let gone = Backend::saying("").await;
    assert_eq!(status(&once(gone.port, "GET /api/state", "").await), 503);
    let b = Backend::saying("HTTP/1.1 401 Unauthorized\r\ncontent-length: 60\r\n\r\n{\"error\":{\"code\":\"gateway_key_refused\",\"message\":\"the key\"}} ").await;
    let answer = once(b.port, "GET /api/state", "").await;
    assert!(status(&answer) == 503 && answer.contains(r#""code":"gateway_key_refused""#) && !answer.contains("the key\""), "{answer}");
}

#[tokio::test(start_paused = true)]
async fn a_daemon_that_takes_too_long_is_504() {
    let b = Backend::new(|_, tcp| async move {
        std::future::pending::<()>().await;
        drop(tcp);
    })
    .await;
    let began = tokio::time::Instant::now();
    let answer = once(b.port, "GET /api/state", "").await;
    assert!(status(&answer) == 504 && answer.contains(r#""code":"timeout""#), "{answer}");
    assert!(began.elapsed() >= Duration::from_secs(900));
}

#[tokio::test]
async fn one_connection_carries_many_requests_one_after_the_other() {
    let b = Backend::saying(OK).await;
    let mut phone = connect(b.port);
    for n in 0..20 {
        phone.io.write_all(format!("POST /api/{n} HTTP/1.1\r\nContent-Length: 2\r\n\r\nab").as_bytes()).await.unwrap();
        read_until(&mut phone.io, |t| t.ends_with("{}")).await;
    }
    assert_eq!(b.seen().len(), 20);
    // Two at once: the second was not judged, so it goes nowhere.
    let both = "GET /api/a HTTP/1.1\r\n\r\nGET /api/agent/b HTTP/1.1\r\n\r\n";
    let answer = phone.ask(both).await;
    assert!(answer.starts_with("HTTP/1.1 200 ") && answer.contains("HTTP/1.1 400 "), "{answer}");
    assert_eq!(b.seen().len(), 21);
}

#[tokio::test]
async fn the_body_has_the_size_of_its_route() {
    let b = Backend::saying(OK).await;
    let most = crate::body::MOST_BODY as usize;
    let said = |n: usize| format!("Content-Length: {n}\r\n");
    let answer = once(b.port, "POST /api/x", &said(most + 1)).await;
    assert!(status(&answer) == 413 && answer.contains(r#""code":"too_large""#), "{answer}");
    assert!(b.seen().is_empty(), "refused by its head");
    for (n, want) in [(most, 200), (most + 1, 413)] {
        let body = "x".repeat(n);
        let whole = |length: String, body: String| format!("POST /api/x HTTP/1.1\r\nConnection: close\r\n{length}\r\n{body}");
        assert_eq!(status(&connect(b.port).ask(&whole("Transfer-Encoding: chunked\r\n".into(), format!("{n:x}\r\n{body}\r\n0\r\n\r\n"))).await), want, "chunked, {n}");
        if want == 200 {
            assert_eq!(status(&connect(b.port).ask(&whole(said(n), body)).await), 200);
        }
    }
    let whole = b.seen().iter().filter(|r| r.contains("content-length") || r.ends_with("0\r\n\r\n")).count();
    assert_eq!(whole, 2, "the daemon never got the one that was too large as a whole request");
}

#[tokio::test(start_paused = true)]
async fn a_slow_head_a_slow_body_and_an_idle_connection() {
    let b = Backend::saying(OK).await;
    let began = tokio::time::Instant::now();
    assert_eq!(connect(b.port).ask("").await, "", "nothing was asked, nothing is answered");
    let idle = began.elapsed();
    assert!(idle >= IDLE && idle < IDLE + Duration::from_secs(5), "{idle:?}");

    let began = tokio::time::Instant::now();
    let answer = connect(b.port).ask("GET /gateway/health HTTP/1.1\r\nHost:").await;
    assert!(status(&answer) == 408 && answer.contains(r#""code":"timeout""#), "{answer}");
    assert!(began.elapsed() >= SLOW && began.elapsed() < SLOW + Duration::from_secs(5));

    // Dripping in does not help: the time counts from the first byte.
    let mut phone = connect(b.port);
    let began = tokio::time::Instant::now();
    for byte in b"GET /gateway/health HTTP/1.1\r\n".iter().cycle() {
        if phone.io.write_all(&[*byte]).await.is_err() || began.elapsed() > SLOW * 3 {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(began.elapsed() < SLOW * 2, "{:?}", began.elapsed());

    // One step under each: still served.
    let mut phone = connect(b.port);
    for _ in 0..2 {
        tokio::time::sleep(IDLE - Duration::from_secs(1)).await;
        phone.io.write_all(b"GET /gateway/health HTTP/1.1\r\n").await.unwrap();
        tokio::time::sleep(SLOW - Duration::from_secs(1)).await;
        phone.io.write_all(b"\r\n").await.unwrap();
        read_until(&mut phone.io, |t| t.ends_with(r#"{"ok":true}"#)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_body_that_stops_arriving_is_given_up() {
    let b = Backend::saying(OK).await;
    let answer = connect(b.port).ask("POST /api/x HTTP/1.1\r\nContent-Length: 5\r\n\r\nab").await;
    assert!(status(&answer) == 408, "{answer}");
    assert!(b.seen().iter().all(|r| !r.ends_with("abcde")));
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_takes_nothing_is_closed() {
    let b = Backend::new(|_, mut tcp| async move {
        let piece = vec![b'x'; 64 * 1024];
        // Ends when the Gateway lets go.
        let _ = tcp.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
        while tcp.write_all(&piece).await.is_ok() {}
    })
    .await;
    let mut phone = connect(b.port);
    phone.io.write_all(b"GET /api/x HTTP/1.1\r\n\r\n").await.unwrap();
    let ended = tokio::time::timeout(IDLE * 3, &mut phone.task).await;
    assert!(ended.is_ok(), "it waits for ever");
}

#[tokio::test]
async fn a_phone_that_goes_away_ends_its_request_at_the_daemon() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let b = Backend::new(move |_, mut tcp| {
        let tell = tell.clone();
        async move {
            tell.send("asked").unwrap();
            let end = tcp.read(&mut [0u8; 8]).await;
            assert!(matches!(end, Ok(0) | Err(_)));
            tell.send("ended").unwrap();
        }
    })
    .await;
    let mut phone = connect(b.port);
    phone.io.write_all(b"GET /api/x HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(told.recv().await, Some("asked"));
    drop(phone);
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), told.recv()).await.unwrap(), Some("ended"));
}
