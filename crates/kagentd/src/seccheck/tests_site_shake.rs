//! What a handshake that does not complete says, and what a bad certificate does to the certificate check and to the proof
//! (security-checks.md sections 17.3 and 17.8).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::RootCertStore;

use super::checks::{Outcome, HEADERS, TLS};
use super::proof::{Answer, Fetcher, PinnedFetcher};
use super::settings::Kind;
use super::site_fetch::{Limits, Session, Shake, Version};
use super::test_rig::{deps, rig, DAY};
use super::tests_site_rig::{always, certs, env, https, loopback_too, ports, quick, raw, CertSpec, Server, HOST};
use super::{site, site_cert, SecCheck};

async fn shake(server: &Server, limits: Limits) -> Result<Shake, String> {
    let c = certs(&CertSpec::default());
    let env = env(&Arc::default(), server.port, server.port, &c, limits, chrono::Utc::now().timestamp());
    Session::open(&env, HOST).await.unwrap().handshake(Version::V13).await.map_err(|f| f.why)
}

/// A connection that drops says nothing about the versions of the site.
#[tokio::test]
async fn reset_is_not_refused() {
    let _ports = ports().await;
    // Closing with what was sent still unread resets the connection.
    let s = raw(|mut socket| async move {
        let _ = socket.read_exact(&mut [0; 1]).await;
    })
    .await;
    let got = shake(&s, quick()).await;
    assert_eq!(got, Err("the TLS handshake did not complete".into()));
    let c = certs(&CertSpec::default());
    let r = site::run(TLS, HOST, &env(&Arc::default(), s.port, s.port, &c, quick(), chrono::Utc::now().timestamp())).await;
    assert_eq!((r.outcome, r.found.len()), (Outcome::Failed("the TLS handshake did not complete".into()), 0));
}

#[tokio::test]
async fn an_alert_about_the_version_is_refused() {
    let _ports = ports().await;
    for alert in [40_u8, 70] {
        let s = raw(move |mut socket| async move {
            let _ = socket.read(&mut [0; 4096]).await;
            let _ = socket.write_all(&[21, 3, 3, 0, 2, 2, alert]).await;
            let _ = socket.shutdown().await;
        })
        .await;
        assert_eq!(shake(&s, quick()).await, Ok(Shake::Refused), "{alert}");
    }
}

#[tokio::test]
async fn stalled_handshake() {
    let _ports = ports().await;
    let s = raw(|socket| async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(socket);
    })
    .await;
    let began = Instant::now();
    let got = shake(&s, Limits { time: Duration::from_millis(400), ..quick() }).await;
    assert_eq!(got, Err("the site did not answer in time".into()));
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

#[test]
fn garbage_certificate() {
    let provider = ring::default_provider();
    let name = ServerName::try_from(HOST).unwrap();
    let leaf = certs(&CertSpec::default()).leaf;
    let random: Vec<u8> = (0..64).flat_map(|_| uuid::Uuid::new_v4().into_bytes()).collect();
    let cut = [0, 1, 4, leaf.len() / 2, leaf.len() - 1].map(|n| leaf[..n].to_vec());
    for der in cut.into_iter().chain([random, vec![0x30, 0x84, 0xff, 0xff, 0xff, 0xff]]) {
        let got = site_cert::read(&[CertificateDer::from(der)], &name, RootCertStore::empty(), 1_800_000_000, &provider);
        assert!(got.is_err(), "{got:?}");
    }
    assert!(site_cert::read(&[], &name, RootCertStore::empty(), 1_800_000_000, &provider).is_err());
}

/// A wildcard names one label, not none and not two. One directly over a top level name is not taken, as by a browser.
#[tokio::test]
async fn wildcard_certificate() {
    let _ports = ports().await;
    for (name, host, found) in [("*.shop.example", "a.shop.example", 0), ("*.shop.example", HOST, 1), ("*.shop.example", "b.a.shop.example", 1), ("*.example", HOST, 1)] {
        let c = certs(&CertSpec { name, ..CertSpec::default() });
        let s = https(&c, always(200, &[], b"")).await;
        let r = site::run(TLS, host, &env(&Arc::default(), s.port, s.port, &c, quick(), chrono::Utc::now().timestamp())).await;
        assert_eq!((r.outcome.clone(), r.found.len()), (Outcome::Ran, found), "{name} {host}: {:?}", r.found);
    }
}

/// The rig's fetcher until a port is set; then the daemon's own, to the fake site.
struct Switch {
    rig: Arc<super::test_rig::Net>,
    port: AtomicU16,
}

#[async_trait]
impl Fetcher for Switch {
    async fn get(&self, url: &Url, pinned: &[SocketAddr]) -> Result<Answer, String> {
        let port = self.port.load(Ordering::SeqCst);
        if port == 0 {
            return self.rig.get(url, pinned).await;
        }
        let mut url = url.clone();
        url.set_port(Some(port)).map_err(|()| "no port")?;
        PinnedFetcher::plain(loopback_too, Duration::from_secs(3)).get(&url, &[SocketAddr::from(([127, 0, 0, 1], port))]).await
    }
}

#[tokio::test]
async fn proof_refusal_names_the_certificate() {
    let _ports = ports().await;
    let r = rig();
    // Its root is not one the daemon trusts.
    let site = https(&certs(&CertSpec::default()), always(200, &[], b"")).await;
    let switch = Arc::new(Switch { rig: r.net.clone(), port: AtomicU16::new(0) });
    let mut deps = deps(r.dir.path(), &r.net, &r.clock, &r.settings, &r.records);
    deps.fetcher = switch.clone();
    let sec = SecCheck::new(deps).unwrap();
    let target = sec.add_target(Kind::Site, HOST, None).unwrap();
    let token = sec.store.proof(&target).unwrap().token;
    r.net.answer(200, &format!("kagent-check={token}"));
    sec.verify(&target.id, "owner").await.unwrap();
    r.pass(2 * DAY);
    switch.port.store(site.port, Ordering::SeqCst);
    for check in [TLS, HEADERS] {
        let refusal = sec.start(&target.id, check, "owner").await.err().unwrap();
        assert_eq!(refusal.code, "not_proven");
        assert_eq!(
            refusal.message,
            "The proof could not be read again because the certificate is not accepted: its issuer is not trusted. Fix the certificate or renew the proof."
        );
    }
    assert!(site.requests().is_empty());
}
