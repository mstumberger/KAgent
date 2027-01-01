//! The one fetcher of the site checks against fake sites on this machine (security-checks.md section 17.1): one test per rule.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use super::site_fetch::{Limits, Net, Request, Session, Version, AGENT};
use super::tests_site_rig::{always, certs, env, http, https, ports, quick, reply, CertSpec, Got, Names, Reply, HOST};

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[test]
fn the_budget_of_the_daemon() {
    let l = Limits::default();
    assert_eq!((l.requests, l.parallel, l.body), (60, 2, 256 * 1024));
    assert_eq!((l.spacing, l.time), (Duration::from_millis(500), Duration::from_secs(10)));
    assert_eq!(Net::daemon().limits.requests, 60);
}

/// R1: the other host and the other path of a redirect are never asked.
#[tokio::test]
async fn a_redirect_is_a_fact_and_is_not_followed() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let other = https(&c, always(200, &[], b"")).await;
    let location = format!("location: https://other.example:{}/next?token=abc", other.port);
    let s = https(&c, Arc::new(move |_| reply(302, &[&location], b""))).await;
    let names = Arc::new(Names::default());
    let session = Session::open(&env(&names, s.port, other.port, &c, quick(), now()), HOST).await.unwrap();
    let page = session.send(Request::get("/")).await.unwrap();
    let to = page.redirect.unwrap();
    assert_eq!((page.status, to.https, to.host.as_str()), (302, true, "other.example"));
    assert_eq!((s.requests().len(), other.count(), names.asked.load(std::sync::atomic::Ordering::SeqCst)), (1, 0, 1));
    assert_eq!(s.requests()[0].path, "/");
}

/// R1: one address that is not public refuses the name, and nothing is sent.
#[tokio::test]
async fn an_address_that_is_not_public_is_refused() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(200, &[], b"")).await;
    for set in [vec!["10.0.0.5"], vec!["127.0.0.1", "192.168.1.1"], vec!["169.254.169.254"]] {
        let names = Arc::new(Names::default());
        *names.addresses.lock().unwrap() = set.iter().map(|a| a.to_string()).collect();
        let why = Session::open(&env(&names, s.port, s.port, &c, quick(), now()), HOST).await.err().unwrap();
        assert!(why.contains("not public") && !why.contains("10.0.0.5"), "{why}");
    }
    assert_eq!(s.count(), 0);
}

/// R2: what a site sees of KAgent.
#[tokio::test]
async fn only_get_and_head_with_nothing_of_the_owner() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(200, &["set-cookie: sid=abc; Path=/"], b"hello")).await;
    let plain = http(always(200, &[], b"")).await;
    let session = Session::open(&env(&Arc::default(), s.port, plain.port, &c, quick(), now()), HOST).await.unwrap();
    session.send(Request::get("/")).await.unwrap();
    session.send(Request { head: true, ..Request::get("/a") }).await.unwrap();
    session.send(Request { foreign_origin: true, ..Request::get("/") }).await.unwrap();
    session.send(Request { plain: true, ..Request::get("/") }).await.unwrap();
    let all: Vec<Got> = s.requests().into_iter().chain(plain.requests()).collect();
    assert_eq!(all.iter().map(|g| g.method.as_str()).collect::<Vec<_>>(), ["GET", "HEAD", "GET", "GET"]);
    for g in &all {
        let head = g.head.to_ascii_lowercase();
        assert!(head.contains(&format!("user-agent: {AGENT}")), "{head}");
        for never in ["cookie:", "authorization:", "content-length:", "transfer-encoding:", "referer:"] {
            assert!(!head.contains(never), "{never}: {head}");
        }
        assert!(head.ends_with("\r\n\r\n"), "no body: {head}");
    }
    assert_eq!(all.iter().filter(|g| g.head.to_ascii_lowercase().contains("origin: https://kagent-check.invalid")).count(), 1);
    // A path with a query or another host is not one a check may ask for: nothing is sent.
    for path in ["/?a=1", "//other.example/", "/a b", "x", "/%2e%2e"] {
        assert!(session.send(Request::get(path)).await.unwrap_err().limit, "{path}");
    }
    assert_eq!(s.requests().len() + plain.requests().len(), 4);
}

/// R3: request 61 is never sent.
#[tokio::test]
async fn the_sixty_first_request_is_never_sent() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(404, &[], b"")).await;
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, quick(), now()), HOST).await.unwrap();
    for _ in 0..59 {
        session.send(Request::get("/")).await.unwrap();
    }
    // A handshake counts as one.
    session.handshake(Version::V13).await.unwrap();
    let fail = session.send(Request::get("/")).await.unwrap_err();
    assert!(fail.limit && fail.why.contains("budget"), "{fail:?}");
    assert!(session.handshake(Version::V12).await.unwrap_err().limit);
    assert_eq!((s.requests().len(), s.count()), (59, 60));
}

/// R3: two quick requests are spaced, also across two sessions of one host.
#[tokio::test]
async fn requests_to_one_host_are_spaced() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(200, &[], b"")).await;
    let e = env(&Arc::default(), s.port, s.port, &c, Limits { spacing: Duration::from_millis(300), ..quick() }, now());
    let (one, two) = (Session::open(&e, HOST).await.unwrap(), Session::open(&e, HOST).await.unwrap());
    let began = Instant::now();
    let (a, b, d) = tokio::join!(one.send(Request::get("/")), one.send(Request::get("/")), two.send(Request::get("/")));
    assert!(a.is_ok() && b.is_ok() && d.is_ok());
    assert!(began.elapsed() >= Duration::from_millis(600), "{:?}", began.elapsed());
    let mut at: Vec<Instant> = s.requests().iter().map(|g| g.at).collect();
    at.sort();
    // The server sees them after the handshake, so a little is given.
    assert!(at.windows(2).all(|w| w[1] - w[0] >= Duration::from_millis(200)), "{at:?}");
}

/// R3: never more than two at a time.
#[tokio::test]
async fn at_most_two_requests_are_open() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, Arc::new(|_| Reply { after: Duration::from_millis(200), ..reply(200, &[], b"") })).await;
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, quick(), now()), HOST).await.unwrap();
    let get = || session.send(Request::get("/"));
    let all = tokio::join!(get(), get(), get(), get(), get());
    assert!(all.0.is_ok() && all.4.is_ok());
    assert_eq!(s.most.load(std::sync::atomic::Ordering::SeqCst), 2);
}

/// R3: a slow site is a failure within the limit.
#[tokio::test]
async fn a_slow_site_fails() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, Arc::new(|_| Reply { after: Duration::from_secs(20), ..reply(200, &[], b"") })).await;
    let limits = Limits { time: Duration::from_millis(400), ..quick() };
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, limits, now()), HOST).await.unwrap();
    let began = Instant::now();
    assert!(session.send(Request::get("/")).await.is_err());
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

static SEEN: Mutex<usize> = Mutex::new(0);

fn measure(start: &[u8]) -> bool {
    *SEEN.lock().unwrap() = start.len();
    true
}

/// R3: of a body of 10 MiB the marker sees 256 KiB, and the rest is dropped.
#[tokio::test]
async fn a_large_body_is_cut() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, Arc::new(|_| reply(200, &[], &vec![b'a'; 10 * 1024 * 1024]))).await;
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, quick(), now()), HOST).await.unwrap();
    let page = session.send(Request { markers: &[measure], ..Request::get("/") }).await.unwrap();
    assert_eq!((page.hits, page.length, *SEEN.lock().unwrap()), (vec![true], Some(10 * 1024 * 1024), 256 * 1024));
}

/// R4 and R5: a cookie's value is nowhere in the answer, and every value of the site is one clean line.
#[tokio::test]
async fn what_is_kept_is_clean_and_holds_no_cookie_value() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let value = format!("{}{}", "planted", "-cookie-value-91");
    let cookies = [format!("set-cookie: sid={value}; Secure; HttpOnly; SameSite=Lax"), format!("set-cookie: {value}; path=/")];
    let server = "server: a\tb\u{202e}c\u{200b}\u{85}d".to_string();
    let s = https(&c, Arc::new(move |_| reply(200, &[&cookies[0], &cookies[1], &server, "x-secret-header: nothing"], b"body-text-here"))).await;
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, quick(), now()), HOST).await.unwrap();
    let page = session.send(Request::get("/")).await.unwrap();
    let said = format!("{page:?}");
    assert!(!said.contains(&value) && !said.contains("body-text-here") && !said.contains("x-secret-header"), "{said}");
    assert_eq!(page.cookies.iter().map(|k| (k.name.as_str(), k.secure, k.http_only, k.same_site)).collect::<Vec<_>>(), [("sid", true, true, true), ("(unnamed)", false, false, false)]);
    let banner = page.header("server").unwrap();
    assert!(banner.starts_with("a b") && !banner.chars().any(|c| c.is_control() || kagent_core::safety::hidden_char(c)), "{banner:?}");
}

/// T-15: 20 refusals in a row end the check.
#[tokio::test]
async fn a_site_that_pushes_back_is_left_alone() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(429, &[], b"")).await;
    let limits = Limits { spacing: Duration::from_millis(20), ..quick() };
    let session = Session::open(&env(&Arc::default(), s.port, s.port, &c, limits, now()), HOST).await.unwrap();
    for _ in 0..19 {
        session.send(Request::get("/")).await.unwrap();
    }
    assert!(session.send(Request::get("/")).await.unwrap_err().why.contains("pushed back"));
    assert!(session.send(Request::get("/")).await.unwrap_err().limit);
    let at: Vec<Instant> = s.requests().iter().map(|g| g.at).collect();
    assert_eq!(at.len(), 20);
    // After five the gap doubles: 14 gaps of 40 ms at the end.
    assert!(at[19] - at[5] >= Duration::from_millis(500), "{:?}", at[19] - at[5]);
}
