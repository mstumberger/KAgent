//! The rate per address, the one look at a name, and what an answer of unbounded size does (security-checks.md section 17.1).

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

use super::checks::{Outcome, HEADERS, PUBLIC_FILES};
use super::site;
use super::site_fetch::{Env, Limits, Net, Request, Session};
use super::tests_site_rig::{always, certs, env, http, https, ports, quick, raw, reply, Answer, CertSpec, Names, HOST};

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[tokio::test]
async fn two_targets_one_address_share_the_rate() {
    let _ports = ports().await;
    let plain = http(always(200, &[], b"")).await;
    let c = certs(&CertSpec::default());
    let e = env(&Arc::default(), 1, plain.port, &c, Limits { spacing: Duration::from_millis(400), ..quick() }, now());
    let (one, two) = (Session::open(&e, HOST).await.unwrap(), Session::open(&e, "other.example").await.unwrap());
    let get = || Request { plain: true, ..Request::get("/") };
    let began = Instant::now();
    let (a, b) = tokio::join!(one.send(get()), two.send(get()));
    assert!(a.is_ok() && b.is_ok());
    assert!(began.elapsed() >= Duration::from_millis(400), "{:?}", began.elapsed());
}

/// R1: the name is asked once; what it leads to later changes nothing in this run.
#[tokio::test]
async fn dns_flip_after_open() {
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    let s = https(&c, always(200, &[], b"")).await;
    let names = Arc::new(Names::default());
    let session = Session::open(&env(&names, s.port, s.port, &c, quick(), now()), HOST).await.unwrap();
    *names.addresses.lock().unwrap() = vec!["10.0.0.1".into()];
    session.send(Request::get("/")).await.unwrap();
    session.send(Request::get("/")).await.unwrap();
    assert_eq!((s.requests().len(), names.asked.load(Ordering::SeqCst)), (2, 1));
}

#[tokio::test]
async fn daemon_net_refuses_loopback() {
    for address in ["127.0.0.1", "::1", "::ffff:10.0.0.1"] {
        let names = Arc::new(Names::default());
        *names.addresses.lock().unwrap() = vec![address.into()];
        let env = Env { resolver: names, net: Arc::new(Net::daemon()), now: now() };
        let why = Session::open(&env, HOST).await.err().unwrap();
        assert!(why.contains("not public"), "{address}: {why}");
    }
}

#[tokio::test]
async fn huge_headers() {
    let _ports = ports().await;
    let many: Answer = Arc::new(|_| {
        let all: Vec<String> = (0..101).map(|i| format!("x-{i}: 1")).collect();
        reply(200, &all.iter().map(String::as_str).collect::<Vec<_>>(), b"")
    });
    let long: Answer = Arc::new(|_| reply(200, &[&format!("x-long: {}", "a".repeat(1024 * 1024))], b""));
    for answer in [many, long] {
        let c = certs(&CertSpec::default());
        let s = https(&c, answer).await;
        let e = env(&Arc::default(), s.port, 1, &c, quick(), now());
        for check in [HEADERS, PUBLIC_FILES] {
            let r = site::run(check, HOST, &e).await;
            assert_eq!((r.outcome, r.found.len()), (Outcome::Failed("the answer's headers are too large".into()), 0), "{check}");
        }
    }
}

fn marker(start: &[u8]) -> bool {
    start.len() == 256 * 1024
}

/// A body that never ends costs no more than the read limit, and one that trickles no more than the time limit.
#[tokio::test]
async fn slow_drip_and_endless_chunks() {
    const HEAD: &[u8] = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
    let _ports = ports().await;
    let c = certs(&CertSpec::default());
    for (chunk, gap, ends) in [(1, Duration::from_millis(100), false), (8192, Duration::ZERO, true)] {
        let s = raw(move |mut socket| async move {
            let _ = socket.read(&mut [0; 4096]).await;
            let one = format!("{chunk:x}\r\n{}\r\n", "a".repeat(chunk));
            let mut sent = socket.write_all(HEAD).await;
            while sent.is_ok() {
                sent = socket.write_all(one.as_bytes()).await;
                tokio::time::sleep(gap).await;
            }
        })
        .await;
        let limits = Limits { time: Duration::from_secs(1), ..quick() };
        let session = Session::open(&env(&Arc::default(), 1, s.port, &c, limits, now()), HOST).await.unwrap();
        let began = Instant::now();
        let got = session.send(Request { plain: true, markers: &[marker], ..Request::get("/") }).await;
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        assert_eq!(got.map(|p| p.hits).ok(), ends.then(|| vec![true]), "{chunk}");
    }
}
