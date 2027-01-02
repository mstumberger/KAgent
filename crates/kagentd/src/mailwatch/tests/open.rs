//! The connection for real: TLS on this machine with a certificate made here, the login, and what is kept of a refused one.

use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use tokio::net::TcpListener;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

use super::rig::{rig, serve, Shared};
use super::{all_text, bench, watch, HOST, PASSWORD};
use crate::mailwatch::imap::Error;
use crate::mailwatch::run::{open, Passwords, NO_PASSWORD, REFUSALS};
use crate::mailwatch::wire::Dial;

pub struct Given(pub Option<&'static str>);

#[async_trait]
impl Passwords for Given {
    async fn get(&self, _watch: &crate::mailwatch::Watch) -> Option<String> {
        self.0.map(str::to_string)
    }
}

/// A TLS server on this machine whose certificate is for `name`; the root that signed it and where it listens.
pub async fn server(name: &str, rig: &Shared) -> (Vec<u8>, SocketAddr) {
    let root_key = KeyPair::generate().unwrap();
    let mut root = CertificateParams::default();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.distinguished_name.push(DnType::CommonName, "kagent test root");
    let root_der = root.self_signed(&root_key).unwrap().der().to_vec();
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec![name.to_string()]).unwrap().signed_by(&key, &Issuer::new(root, root_key)).unwrap().der().to_vec();
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![CertificateDer::from(leaf)], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()))).unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let rig = rig.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (acceptor, rig) = (acceptor.clone(), rig.clone());
            tokio::spawn(async move {
                if let Ok(tls) = acceptor.accept(socket).await {
                    serve(tls, rig).await;
                }
            });
        }
    });
    (root_der, at)
}

#[tokio::test]
async fn a_login_over_tls_opens_the_mailbox_read_only() {
    let (b, rig) = (bench(), rig());
    let (root, at) = server(HOST, &rig).await;
    let opened = open(&watch(), &Dial::test(root, at), &Given(Some(PASSWORD)), &b.shelf.states).await.unwrap();
    assert_eq!((opened.mailbox.uidvalidity, opened.mailbox.uidnext, opened.idle), (7, 10, true));
    let sent = rig.lock().unwrap().commands.join("\n");
    assert!(sent.contains("EXAMINE \"INBOX\"") && !sent.contains("SELECT"));
    // The password went as a counted block of its own, never inside a command line.
    assert!(!sent.contains(PASSWORD) && sent.contains(&format!("{{{}}}", PASSWORD.len())));
}

#[tokio::test]
async fn a_certificate_for_another_name_or_of_an_unknown_root_ends_it_before_the_login() {
    let (b, rig) = (bench(), rig());
    let (root, at) = server("other.example.com", &rig).await;
    let wrong_name = open(&watch(), &Dial::test(root, at), &Given(Some(PASSWORD)), &b.shelf.states).await;
    assert!(matches!(wrong_name, Err(Error::Failed(why)) if why.starts_with("the encrypted connection failed")));
    let (_, at) = server(HOST, &rig).await;
    let (other_root, _) = server(HOST, &rig).await;
    let unknown_root = open(&watch(), &Dial::test(other_root, at), &Given(Some(PASSWORD)), &b.shelf.states).await;
    assert!(matches!(unknown_root, Err(Error::Failed(why)) if why.starts_with("the encrypted connection failed")));
    assert_eq!(rig.lock().unwrap().logins, 0);
}

#[tokio::test]
async fn refused_logins_are_counted_and_a_good_one_ends_the_count() {
    let (b, rig) = (bench(), rig());
    let (root, at) = server(HOST, &rig).await;
    let dial = Dial::test(root, at);
    let wrong = "a wrong password 4471";
    for n in 1..=REFUSALS {
        assert!(matches!(open(&watch(), &dial, &Given(Some(wrong)), &b.shelf.states).await, Err(Error::Refused)));
        assert_eq!(b.shelf.states.get("mw_0000abcd").unwrap().refused, n);
    }
    open(&watch(), &dial, &Given(Some(PASSWORD)), &b.shelf.states).await.unwrap();
    assert_eq!(b.shelf.states.get("mw_0000abcd").unwrap().refused, 0);
    // No file holds a password, the right one or a wrong one.
    let kept = all_text(b.dir.path());
    assert!(!kept.contains(PASSWORD) && !kept.contains(wrong));
}

#[tokio::test]
async fn no_password_means_no_connection() {
    let (b, rig) = (bench(), rig());
    let (root, at) = server(HOST, &rig).await;
    let none = open(&watch(), &Dial::test(root, at), &Given(None), &b.shelf.states).await;
    assert!(matches!(none, Err(Error::Failed(why)) if why == NO_PASSWORD));
    assert!(rig.lock().unwrap().commands.is_empty());
}

#[tokio::test]
async fn a_server_that_accepts_and_says_nothing_ends_at_the_limit() {
    let b = bench();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    // It takes the connection and never answers the TLS hello.
    let held = tokio::spawn(async move {
        let mut kept = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            kept.push(stream);
        }
    });
    let (root, _) = server(HOST, &rig()).await;
    let dial = Dial::test(root, at).within(std::time::Duration::from_millis(200));
    let began = std::time::Instant::now();
    let silent = open(&watch(), &dial, &Given(Some(PASSWORD)), &b.shelf.states).await;
    assert!(matches!(silent, Err(Error::Failed(why)) if why == crate::mailwatch::wire::CONNECT_SLOW));
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
    held.abort();
}

#[tokio::test]
async fn the_third_refusal_stops_the_watch_at_once_and_tells_the_open_pages() {
    let (b, rig) = (bench(), rig());
    let (root, at) = server(HOST, &rig).await;
    let mut events = b.events.subscribe();
    let mut seen = crate::mailwatch::run::seen_or_new(&b.shelf.states, &watch());
    seen.refused = REFUSALS - 1;
    b.shelf.states.save("mw_0000abcd", &seen).unwrap();
    let shelf = Arc::new(b.shelf);
    // It returns by itself: no wait of minutes comes after the third refusal.
    let followed = crate::mailwatch::run::follow(watch(), Dial::test(root, at), Arc::new(Given(Some("a wrong password 4471"))), shelf.clone());
    tokio::time::timeout(std::time::Duration::from_secs(10), followed).await.unwrap();
    assert_eq!((shelf.states.get("mw_0000abcd").unwrap().refused, rig.lock().unwrap().logins), (REFUSALS, 1));
    assert!(matches!(events.try_recv(), Ok(kagent_core::protocol::AgentEvent::MailWatchChanged)));
}
