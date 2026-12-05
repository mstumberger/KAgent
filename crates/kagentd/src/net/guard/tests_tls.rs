//! The certificate pin over real TLS (network-guard.md section 6.3): a self-signed fake router on loopback records what reached it.
//! Fails on the code before the review fixes, which checked the pin only after the request (with its Basic credential) was sent.
//! `testdata/fake-router-{a,b}.*.der`: throwaway P-256 certificates and keys made with openssl for these tests only; not a secret.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::net::mikrotik::{fingerprint, Router, RouterConfig};

const CERT_A: &[u8] = include_bytes!("testdata/fake-router-a.cert.der");
const KEY_A: &[u8] = include_bytes!("testdata/fake-router-a.key.der");
const CERT_B: &[u8] = include_bytes!("testdata/fake-router-b.cert.der");
const KEY_B: &[u8] = include_bytes!("testdata/fake-router-b.key.der");

/// What reached the fake: the request line and whether an Authorization header came with it.
type Seen = Arc<Mutex<Vec<(String, bool)>>>;

fn serve(cert: &'static [u8], key: &'static [u8]) -> (SocketAddr, Seen) {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(cert.to_vec())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())))
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Seen = Default::default();
    let record = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg.clone()).unwrap(), stream);
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            // A failed handshake (the client refused the certificate) ends here with nothing recorded.
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match tls.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let Some(line) = head.lines().next().filter(|l| !l.is_empty()) else { continue };
            let auth = head.lines().any(|l| l.to_ascii_lowercase().starts_with("authorization:"));
            record.lock().unwrap().push((line.to_string(), auth));
            let body = if line.starts_with("PUT") { r#"{".id":"*101"}"# } else { r#"[{"address":"192.0.2.1/24"}]"# };
            let _ = write!(tls, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    (addr, seen)
}

fn router(addr: SocketAddr, pin: &str) -> Router {
    Router::new(RouterConfig { host: addr.to_string(), user: "kagent-rw".into(), https: true, fingerprint: pin.into(), ..Default::default() }, "fake-pw-tls".into())
}

fn put() -> Value {
    json!({"list": "kagent-block", "address": "203.0.113.9", "timeout": "1h", "comment": "kagent: t"})
}

#[tokio::test]
async fn a_wrong_certificate_gets_no_request_and_no_credential() {
    let (addr, seen) = serve(CERT_B, KEY_B);
    let r = router(addr, &fingerprint(CERT_A));
    let e = r.get("/ip/address").await.unwrap_err().to_string();
    assert!(e.contains("certificate"), "{e}");
    assert!(r.write("PUT", "/ip/firewall/address-list", put()).await.is_err());
    assert!(seen.lock().unwrap().is_empty(), "nothing may reach a router with the wrong certificate: {:?}", seen.lock().unwrap());
}

#[tokio::test]
async fn the_pinned_certificate_gets_the_request() {
    let (addr, seen) = serve(CERT_A, KEY_A);
    let r = router(addr, &fingerprint(CERT_A));
    assert_eq!(r.get("/ip/address").await.unwrap(), json!([{"address": "192.0.2.1/24"}]));
    assert!(r.write("PUT", "/ip/firewall/address-list", put()).await.is_ok());
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|(_, auth)| *auth));
}

#[tokio::test]
async fn nothing_pinned_reads_pin_on_first_use_and_writes_wait_for_the_pin() {
    let (addr, seen) = serve(CERT_A, KEY_A);
    let r = router(addr, "");
    let e = r.write("PUT", "/ip/firewall/address-list", put()).await.unwrap_err().to_string();
    assert!(e.contains("not pinned"), "{e}");
    assert!(seen.lock().unwrap().is_empty(), "no write without a pin");
    r.get("/ip/address").await.unwrap();
    assert_eq!(r.cfg.lock().unwrap().fingerprint, fingerprint(CERT_A));
    assert!(r.write("PUT", "/ip/firewall/address-list", put()).await.is_ok());
    // The pin now holds against another certificate at the same address and port of a new router.
    let (addr_b, seen_b) = serve(CERT_B, KEY_B);
    let mut cfg = r.cfg.lock().unwrap().clone();
    cfg.host = addr_b.to_string();
    r.set(cfg, None);
    assert!(r.get("/ip/address").await.is_err());
    assert!(seen_b.lock().unwrap().is_empty());
}
