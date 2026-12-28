//! The pairing listener (remote.md section 7.3): when it is open, the one request it takes, and what a phone hears. The daemon is a
//! stand-in here; the exchange itself is proved in kagentd's tests.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{TimeDelta, Utc};
use kagent_core::remote::wire::{DeviceKey, DeviceList, ToDaemon, ToGateway};
use kagent_core::remote::Refusal;
use rcgen::{KeyPair, PublicKeyData};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use rustls::version::TLS13;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;

use crate::serve::{Gateway, Timing};
use crate::test_rig::{ask, client, free_port, until_port, Allowed, Daemon, Rig, DAEMON_PORT};

const ID: &str = "d_1a2b3c4d";

struct Running {
    port: u16,
    pairing: u16,
    pin: String,
    ca: CertificateDer<'static>,
    daemon: Arc<Daemon>,
    task: JoinHandle<Refusal>,
    _rig: Rig,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn up(with_address: bool) -> Running {
    let (port, pairing) = (free_port(), free_port());
    // `vpn` with no pairing address has none; in `lan` it is the address itself.
    let mode = if with_address { "lan" } else { "vpn" };
    let rig = Rig::new(json!({"mode": mode, "address": "127.0.0.1", "port": port, "pairingPort": pairing}));
    let ready = rig.prepare().unwrap();
    let (pin, ca, daemon) = (ready.identity.fingerprint.clone(), ready.authority.cert.clone(), Daemon::standing());
    let timing = Timing { retry: Duration::from_millis(20), ..Timing::default() };
    let g = Gateway { ready, daemon_port: DAEMON_PORT, control: daemon.clone(), door: Arc::new(Allowed::default()), timing, counts: Arc::default(), offer: Arc::default() };
    let r = Running { port, pairing, pin, ca, daemon, task: tokio::spawn(async move { g.run().await }), _rig: rig };
    until_port(r.port, true).await;
    r
}

fn open_for(seconds: i64) -> ToGateway {
    ToGateway::Pairing { open: true, until: Some(Utc::now() + TimeDelta::seconds(seconds)) }
}

fn state(open: bool) -> ToDaemon {
    ToDaemon::PairingState { open, error: None }
}

impl Running {
    async fn open(&self) {
        self.daemon.order(open_for(120));
        assert_eq!(self.daemon.said().await, state(true));
    }

    async fn send(&self, head: &str, body: &str) -> String {
        ask(self.pairing, client(&self.pin, None, &TLS13), &format!("{head}\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len())).await
    }

    /// `POST /pair`: the status and the body.
    async fn pair(&self, body: &str) -> (u16, Value) {
        let text = self.send("POST /pair HTTP/1.1\r\nContent-Type: application/json", body).await;
        let (head, body) = text.split_once("\r\n\r\n").expect("no answer");
        (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
    }

    fn list(&self, key: &str) {
        self.daemon.list(DeviceList { devices: vec![DeviceKey { id: ID.into(), tls_key: key.into() }], revoked: vec![] });
    }
}

fn key() -> String {
    URL_SAFE_NO_PAD.encode(KeyPair::generate().unwrap().subject_public_key_info())
}

/// A request of the right shape; whether it proves anything is the daemon's business.
fn request(device_key: &str) -> Value {
    json!({"v": 1, "name": "Pixel 9", "deviceKey": device_key, "stepUpKey": key(), "proof": "A".repeat(43), "deviceSig": "B".repeat(95), "stepUpSig": "C".repeat(94)})
}

#[tokio::test]
async fn it_is_open_while_the_daemon_says_so_and_at_no_other_time() {
    let r = up(true).await;
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, r.pairing)).await.is_err(), "open without a code");
    r.open().await;
    until_port(r.pairing, true).await;
    r.open().await; // a new code while one is open
    r.daemon.order(ToGateway::Pairing { open: false, until: None });
    assert_eq!(r.daemon.said().await, state(false));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, r.pairing)).await.is_err());
    // It ends by itself when the daemon says nothing.
    r.daemon.order(open_for(1));
    assert_eq!((r.daemon.said().await, r.daemon.said().await), (state(true), state(false)));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, r.pairing)).await.is_err());
    // And with the daemon.
    r.open().await;
    r.daemon.stop();
    until_port(r.pairing, false).await;
    until_port(r.port, false).await;
}

#[tokio::test]
async fn a_listener_that_cannot_open_says_why() {
    let error = |said: ToDaemon| match said {
        ToDaemon::PairingState { open: false, error: Some(why) } => why,
        other => panic!("{other:?}"),
    };
    let r = up(false).await;
    r.daemon.order(open_for(120));
    assert_eq!(error(r.daemon.said().await), "there is no pairing address");
    let r = up(true).await;
    for over in [open_for(-1), ToGateway::Pairing { open: true, until: None }] {
        r.daemon.order(over);
        assert_eq!(error(r.daemon.said().await), "the code has ended");
    }
    let _held = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, r.pairing)).unwrap();
    r.daemon.order(open_for(120));
    assert_eq!(error(r.daemon.said().await), "address in use");
}

#[tokio::test]
async fn a_paired_phone_gets_a_certificate_for_its_own_key() {
    let r = up(true).await;
    r.open().await;
    let device_key = key();
    let body = request(&device_key).to_string();
    *r.daemon.pairs.lock().unwrap() = Some((200, json!({"deviceId": ID, "name": "Pixel 9", "machine": "m_0123456789abcdef"})));
    r.list(&device_key);
    let (status, answer) = r.pair(&body).await;
    assert_eq!((status, &answer["deviceId"], &answer["machine"], &answer["advertise"], &answer["port"]), (200, &json!(ID), &json!("m_0123456789abcdef"), &json!("127.0.0.1"), &json!(r.port)));
    assert_eq!(answer.as_object().unwrap().len(), 5);
    let der = CertificateDer::from_pem_slice(answer["certificate"].as_str().unwrap().as_bytes()).unwrap();
    let (_, cert) = x509_parser::parse_x509_certificate(&der).unwrap();
    let (_, ca) = x509_parser::parse_x509_certificate(&r.ca).unwrap();
    assert_eq!((cert.subject().to_string(), cert.issuer()), (format!("CN={ID}"), ca.subject()));
    assert_eq!(URL_SAFE_NO_PAD.encode(cert.public_key().raw), device_key);
    let usage = cert.extended_key_usage().unwrap().unwrap().value;
    assert!(usage.client_auth && !usage.server_auth && !usage.any && !cert.is_ca());
    // The daemon got the phone's own bytes and its address.
    let asked = r.daemon.paired.lock().unwrap().clone();
    assert_eq!((asked.len(), asked[0].0.as_ref(), asked[0].1), (1, body.as_bytes(), Ipv4Addr::LOCALHOST.into()));
}

#[tokio::test]
async fn no_certificate_for_a_key_that_is_not_in_the_list() {
    let r = up(true).await;
    r.open().await;
    *r.daemon.pairs.lock().unwrap() = Some((200, json!({"deviceId": ID, "name": "Pixel 9", "machine": "m_0123456789abcdef"})));
    r.list(&key());
    let (status, answer) = r.pair(&request(&key()).to_string()).await;
    assert_eq!((status, &answer["error"]["code"]), (503, &json!("daemon_unreachable")));
}

#[tokio::test]
async fn the_daemons_refusals_reach_the_phone_and_its_troubles_do_not() {
    let r = up(true).await;
    r.open().await;
    let body = request(&key()).to_string();
    assert_eq!(r.pair(&body).await.0, 503, "the daemon does not answer");
    for (status, code) in [(403, "no_code"), (403, "wrong_code"), (403, "wrong_key"), (403, "locked"), (409, "conflict"), (400, "invalid_input")] {
        *r.daemon.pairs.lock().unwrap() = Some((status, json!({"error": {"code": code, "message": "why"}})));
        assert_eq!(r.pair(&body).await, (status, json!({"error": {"code": code, "message": "why"}})));
    }
    for (status, said) in [(500, json!({"error": {"code": "internal", "message": "/home/x"}})), (401, json!({"error": {"code": "gateway_key_refused", "message": "x"}})), (200, json!({"deviceId": "../x", "name": "", "machine": ""})), (200, json!([]))] {
        *r.daemon.pairs.lock().unwrap() = Some((status, said));
        assert_eq!(r.pair(&body).await, (503, json!({"error": {"code": "daemon_unreachable", "message": "KAgent does not answer"}})));
    }
}

#[tokio::test]
async fn one_kind_of_request_is_taken_and_the_rest_gets_no_byte() {
    let r = up(true).await;
    r.open().await;
    let body = request(&key()).to_string();
    let json = "Content-Type: application/json";
    for head in [
        "GET /pair HTTP/1.1".to_string(),
        "GET /gateway/health HTTP/1.1".into(),
        format!("PUT /pair HTTP/1.1\r\n{json}"),
        format!("POST /pair?x=1 HTTP/1.1\r\n{json}"),
        format!("POST /api/gateway/pair HTTP/1.1\r\n{json}"),
        "POST /pair HTTP/1.1".into(),
        "POST /pair HTTP/1.1\r\nContent-Type: text/plain".into(),
    ] {
        assert_eq!(r.send(&head, &body).await, "", "{head}");
    }
    assert_eq!(r.send(&format!("POST /pair HTTP/1.1\r\n{json}"), &" ".repeat(8 * 1024 + 1)).await, "", "a body over the limit");
    let mut long_name = request(&key());
    long_name["name"] = json!("x".repeat(41));
    for bad in ["", "{}", &long_name.to_string()] {
        let (status, answer) = r.pair(bad).await;
        assert_eq!((status, &answer["error"]["code"]), (400, &json!("invalid_input")), "{bad}");
    }
    assert!(r.daemon.paired.lock().unwrap().is_empty(), "the daemon was asked");
}

#[tokio::test]
async fn four_phones_at_a_time() {
    let r = up(true).await;
    r.open().await;
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push(TcpStream::connect((Ipv4Addr::LOCALHOST, r.pairing)).await.unwrap());
    }
    let mut fifth = TcpStream::connect((Ipv4Addr::LOCALHOST, r.pairing)).await.unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(5), fifth.read(&mut [0u8; 1])).await;
    assert!(matches!(ended, Ok(Ok(0) | Err(_))), "the fifth is not closed");
    let waiting = tokio::time::timeout(Duration::from_millis(200), held[0].read(&mut [0u8; 1])).await;
    assert!(waiting.is_err(), "the first four stay");
}
