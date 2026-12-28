//! The whole path of a pairing without a phone (remote.md sections 5 to 7, scenario S-remote-04): the REAL daemon (the debug binary of this
//! build under a temporary `KAGENT_HOME`), the REAL Gateway (its library, in this process), and a phone played with software keys. All of
//! it on 127.0.0.1 and spare ports. The owner's daemon on 7878 is never touched.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::remote::pair::PairRequest;
use kagent_core::remote::{Around, Refusal};
use kagent_gateway::{apk, daemon, door, serve, start};
use reqwest::Method;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use ring::{digest, hmac};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;

mod common;
/// The app's APK, offered to a phone that is paired.
mod remote_apk;
/// What the phone does once it is paired: the same rig.
mod remote_pass;
/// The phone is revoked, and what it had open and running.
mod remote_revoke;
mod remote_step_up;

/// A port nobody listens on, and none this process gave out before: a test may wait for a port to stay silent. It is free until its program
/// takes it, so whoever starts one tries again when another program of this machine was quicker.
fn spare_port() -> u16 {
    static GIVEN: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());
    loop {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        if GIVEN.lock().unwrap().insert(port) {
            return port;
        }
    }
}

/// The commit the Gateway of these tests was built from.
const COMMIT: &str = "0123456789ab";

/// So often a program gets another port when its own was taken.
const PORTS: usize = 5;

pub struct Daemon {
    child: Child,
    home: tempfile::TempDir,
    port: u16,
    token: String,
    http: reqwest::Client,
}

/// Where every daemon of this process finds the live voice server: a fake one (`remote_step_up`), or nobody. Never the real one.
fn live_port() -> u16 {
    static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    *PORT.get_or_init(spare_port)
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Daemon {
    /// The daemon runs in a process group of its own: the group is stopped by its id. Never a process by its name.
    fn stop(&mut self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.child.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Daemon {
    async fn start() -> Self {
        for _ in 0..PORTS {
            let (home, port) = (tempfile::tempdir().unwrap(), spare_port());
            let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
            let mut d = Self { child: Self::program(home.path(), port), home, port, token: String::new(), http };
            if d.is_ready().await {
                return d;
            }
        }
        panic!("the daemon ended {PORTS} times before it answered");
    }

    /// `false`: it ended.
    async fn is_ready(&mut self) -> bool {
        for _ in 0..60 {
            if let Some(token) = common::ready_token(&self.http, self.port, &self.config("token"), Duration::from_secs(1)).await {
                self.token = token;
                return true;
            }
            if self.child.try_wait().unwrap().is_some() {
                return false;
            }
        }
        panic!("the daemon answered within a minute");
    }

    /// The same daemon after a restart: another process on the same home and port.
    async fn restart(&mut self) {
        self.stop();
        self.child = Self::program(self.home.path(), self.port);
        assert!(self.is_ready().await, "the daemon starts again");
    }

    fn program(home: &std::path::Path, port: u16) -> Child {
        Command::new(env!("CARGO_BIN_EXE_kagentd"))
            .arg("serve")
            .env("KAGENT_HOME", home)
            .env("KAGENT_PORT", port.to_string())
            .env("KAGENT_NO_TRAY", "1")
            .env("KAGENT_NO_NOTIFY", "1")
            .env("KAGENT_PRIV", "/nonexistent/kagent-priv")
            .env("KAGENT_FAKE_CODER_BIN", "/nonexistent/kagent-coder")
            .env("KAGENT_FAKE_OLLAMA", format!("http://127.0.0.1:{}", spare_port()))
            .env("KAGENT_GEMINI_WS", format!("ws://127.0.0.1:{}/ws", live_port()))
            // No audio program but the fakes a test puts there (`remote_step_up/voice.rs`), and a screen that is never locked.
            .env("KAGENT_AUDIO_BIN_DIR", home.join("audio-bin"))
            .env("KAGENT_FAKE_LOCKED", home.join("locked"))
            .env_remove("KAGENT_KEYRING")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .expect("the debug binary of this build starts")
    }

    fn config(&self, name: &str) -> PathBuf {
        self.home.path().join("config").join(name)
    }

    /// A click in the owner's window.
    async fn window(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
        let base = format!("http://127.0.0.1:{}", self.port);
        let res = self.http.request(method, format!("{base}{path}")).bearer_auth(&self.token).header("origin", &base).json(&body).send().await.unwrap();
        let status = res.status().as_u16();
        (status, serde_json::from_str(&res.text().await.unwrap()).unwrap_or(Value::Null))
    }

    async fn view(&self) -> Value {
        let (status, view) = self.window(Method::GET, "/api/remote", Value::Null).await;
        assert_eq!(status, 200);
        view
    }

    async fn until(&self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let view = self.view().await;
            if is(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never {what}: {}", self.view().await);
    }

    /// Everything the daemon and the Gateway wrote, but the secrets that are meant to be in a file.
    fn written(&self) -> String {
        fn walk(dir: &std::path::Path, out: &mut String) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                match e.file_type().unwrap() {
                    t if t.is_dir() => walk(&e.path(), out),
                    t if t.is_file() => out.push_str(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default())),
                    _ => {}
                }
            }
        }
        let mut out = String::new();
        walk(self.home.path(), &mut out);
        out
    }
}

/// Remote access turned on as the owner does it, and the Gateway running against it.
pub struct Stage {
    daemon: Daemon,
    port: u16,
    pairing: u16,
    gateway: JoinHandle<Refusal>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.gateway.abort();
    }
}

impl Stage {
    async fn up() -> Self {
        Self::up_with(|_| {}).await
    }

    /// `release` puts the app into the folder the Gateway looks in before it starts.
    async fn up_with(release: impl Fn(&std::path::Path)) -> Self {
        let daemon = Daemon::start().await;
        release(&daemon.home.path().join("release/apk"));
        assert_eq!(daemon.window(Method::POST, "/api/remote/key", json!({})).await.0, 200);
        let (port, pairing) = Self::listens(&daemon).await;
        let mut stage = Self { gateway: Self::gateway(&daemon), daemon, port, pairing };
        for _ in 0..PORTS {
            let view = stage.daemon.until("running, or ended", |v| v["gateway"]["state"] == "running" || stage.gateway.is_finished()).await;
            if view["gateway"]["state"] == "running" {
                return stage;
            }
            let refusal = (&mut stage.gateway).await.unwrap();
            assert_eq!(refusal.status(), 23, "only a port that was taken is tried again: {refusal}");
            (stage.port, stage.pairing) = Self::listens(&stage.daemon).await;
            stage.gateway = Self::gateway(&stage.daemon);
        }
        panic!("the ports of the Gateway were taken {PORTS} times");
    }

    /// Set where the Gateway listens: its port and the one of pairing.
    async fn listens(daemon: &Daemon) -> (u16, u16) {
        let (port, pairing) = (spare_port(), spare_port());
        let section = json!({"mode": "lan", "address": "127.0.0.1", "port": port, "pairingAddress": "127.0.0.1", "pairingPort": pairing});
        let (status, view) = daemon.window(Method::PUT, "/api/remote/settings", section).await;
        assert_eq!((status, &view["gateway"]["state"]), (200, &json!("lost")), "{view}");
        (port, pairing)
    }

    /// The Gateway of this daemon, as its unit would start it.
    fn gateway(daemon: &Daemon) -> JoinHandle<Refusal> {
        let around = Around { under_kagent_home: true, daemon_port: daemon.port };
        let place = start::Place { config: daemon.home.path().join("config"), around, uid: start::effective_uid() };
        let ready = start::prepare(&place, chrono::Utc::now()).unwrap();
        let door = Arc::new(door::Paired::new(&ready.authority.cert).unwrap());
        let timing = serve::Timing { retry: Duration::from_millis(50), give_up: Duration::from_secs(2) };
        let offer = apk::Offer::look(Some(&daemon.home.path().join("release/apk")), Some(COMMIT), place.uid);
        let g = serve::Gateway { ready, daemon_port: daemon.port, control: Arc::new(daemon::Daemon { port: daemon.port }), door, timing, counts: Arc::default(), offer };
        tokio::spawn(async move { g.run().await })
    }

    /// The content of the QR code of a new pairing code.
    async fn code(&self) -> Value {
        let (status, made) = self.daemon.window(Method::POST, "/api/remote/pairing-code", json!({})).await;
        assert_eq!((status, &made["ttlSec"]), (200, &json!(120)), "{made}");
        serde_json::from_str(made["payload"].as_str().unwrap()).unwrap()
    }

    fn open(&self, port: u16) -> bool {
        std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
    }

    /// What the Gateway answers a client with this certificate; `None`: nothing, the handshake failed.
    async fn health(&self, qr: &Value, phone: &Phone, cert: Option<&CertificateDer<'static>>) -> Option<String> {
        let port = qr["p"].as_u64().unwrap() as u16;
        assert_eq!(port, self.port);
        let answer = talk(port, qr["f"].as_str().unwrap(), cert.map(|c| (c, &phone.device_pkcs8)), "GET /gateway/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        (!answer.is_empty()).then_some(answer)
    }

    /// Send a pairing request as the app does: the status and the body.
    async fn pair(&self, qr: &Value, request: &Value) -> (u16, Value) {
        let body = request.to_string();
        let request = format!("POST /pair HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let answer = talk(self.pairing, qr["f"].as_str().unwrap(), None, &request).await;
        let (head, body) = answer.split_once("\r\n\r\n").expect("the pairing listener said nothing");
        (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
    }
}

/// The app's rule for a Gateway: the fingerprint of its public key, nothing else.
#[derive(Debug)]
struct Pin(String);

fn algorithms() -> rustls::crypto::WebPkiSupportedAlgorithms {
    rustls::crypto::ring::default_provider().signature_verification_algorithms
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
        let parsed = rustls::server::ParsedCertificate::try_from(cert)?;
        let print = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, parsed.subject_public_key_info().as_ref()));
        if print == self.0 { Ok(ServerCertVerified::assertion()) } else { Err(Error::General("another Gateway".into())) }
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, s: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(m, c, s, &algorithms())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        algorithms().supported_schemes()
    }
}

/// One request over TLS 1.3 and everything that came back, empty when nothing did.
async fn talk(port: u16, pin: &str, client: Option<(&CertificateDer<'static>, &Vec<u8>)>, request: &str) -> String {
    let builder = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_protocol_versions(&[&rustls::version::TLS13]).unwrap().dangerous().with_custom_certificate_verifier(Arc::new(Pin(pin.into())));
    let config = match client {
        Some((cert, key)) => builder.with_client_auth_cert(vec![cert.clone()], PrivatePkcs8KeyDer::from(key.clone()).into()).unwrap(),
        None => builder.with_no_client_auth(),
    };
    let talk = async {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from("gateway.test").unwrap(), tcp).await?;
        tls.write_all(request.as_bytes()).await?;
        let mut out = Vec::new();
        let _ = tls.read_to_end(&mut out).await;
        Ok::<_, std::io::Error>(String::from_utf8(out).unwrap())
    };
    tokio::time::timeout(Duration::from_secs(30), talk).await.expect("the Gateway neither answers nor closes").unwrap_or_default()
}

/// What the app keeps in the phone's keystore.
pub struct Phone {
    device_pkcs8: Vec<u8>,
    device: EcdsaKeyPair,
    step_up: EcdsaKeyPair,
}

impl Phone {
    fn new() -> Self {
        let make = || EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new()).unwrap().as_ref().to_vec();
        let read = |pkcs8: &[u8]| EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &SystemRandom::new()).unwrap();
        let device_pkcs8 = make();
        Self { device: read(&device_pkcs8), step_up: read(&make()), device_pkcs8 }
    }

    /// The pairing request, proved with `code`.
    fn request(&self, qr: &Value, code: &str) -> Value {
        let info = |key: &EcdsaKeyPair| {
            let head = [0x30, 0x59, 0x30, 0x13, 6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 8, 0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7, 3, 0x42, 0];
            URL_SAFE_NO_PAD.encode([&head[..], key.public_key().as_ref()].concat())
        };
        let mut r = PairRequest { v: 1, name: "Pixel 9".into(), device_key: info(&self.device), step_up_key: info(&self.step_up), proof: String::new(), device_sig: String::new(), step_up_sig: String::new() };
        let statement = r.statement(qr["m"].as_str().unwrap(), qr["f"].as_str().unwrap());
        let sign = |key: &EcdsaKeyPair| URL_SAFE_NO_PAD.encode(key.sign(&SystemRandom::new(), statement.as_bytes()).unwrap());
        r.proof = URL_SAFE_NO_PAD.encode(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes()), statement.as_bytes()));
        (r.device_sig, r.step_up_sig) = (sign(&self.device), sign(&self.step_up));
        serde_json::to_value(r).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn from_a_code_to_the_health_answer() {
    let s = Stage::up().await;
    assert!(s.open(s.port) && !s.open(s.pairing), "no code, no pairing listener");
    let qr = s.code().await;
    let secret = qr["c"].as_str().unwrap().to_string();
    assert!(s.open(s.pairing));
    let phone = Phone::new();
    assert_eq!(s.health(&qr, &phone, None).await, None, "not before it is paired");

    let (status, paired) = s.pair(&qr, &phone.request(&qr, &secret)).await;
    assert_eq!((status, &paired["machine"], &paired["port"], &paired["advertise"]), (200, &qr["m"], &json!(s.port), &json!("127.0.0.1")), "{paired}");
    let cert = CertificateDer::from_pem_slice(paired["certificate"].as_str().unwrap().as_bytes()).unwrap();
    let answer = s.health(&qr, &phone, Some(&cert)).await.expect("a Paired device gets in");
    assert!(answer.starts_with("HTTP/1.1 200 ") && answer.ends_with(r#"{"ok":true}"#), "{answer}");
    let view = s.daemon.until("connected", |v| v["devices"][0]["connected"] == true).await;
    assert_eq!((&view["devices"][0]["id"], &view["devices"][0]["name"], &view["pairing"]), (&paired["deviceId"], &json!("Pixel 9"), &Value::Null));
    assert!(view["devices"][0]["lastSeen"].is_string());
    for _ in 0..500 {
        if !s.open(s.pairing) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!s.open(s.pairing), "the listener closes when the code is used");

    // A second identity that was never paired: no certificate, and one it made itself for the id of the phone.
    let stranger = Phone::new();
    assert_eq!(s.health(&qr, &stranger, None).await, None);
    let own_key = rcgen::KeyPair::try_from(stranger.device_pkcs8.as_slice()).unwrap();
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(rcgen::DnType::CommonName, paired["deviceId"].as_str().unwrap());
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
    let own = params.self_signed(&own_key).unwrap().der().clone();
    assert_eq!(s.health(&qr, &stranger, Some(&own)).await, None);

    // Five wrong codes stop pairing; the right one is then of no use, and the phone that is paired still gets in.
    let second = s.code().await;
    let guess = stranger.request(&second, &"A".repeat(32));
    for n in 1..=5 {
        let (status, refused) = s.pair(&second, &guess).await;
        assert_eq!((status, &refused["error"]["code"]), (403, &json!(if n < 5 { "wrong_code" } else { "locked" })));
    }
    let view = s.daemon.until("stopped", |v| v["pairingStopped"] == true).await;
    assert_eq!((view["devices"].as_array().unwrap().len(), &view["pairing"]), (1, &Value::Null));
    assert!(s.health(&second, &phone, Some(&cert)).await.is_some());
    let third = s.code().await;
    assert_eq!(s.daemon.window(Method::DELETE, "/api/remote/pairing-code", json!({})).await.0, 204);
    s.daemon.until("over", |v| v["pairing"].is_null()).await;

    let written = s.daemon.written();
    assert!(written.contains("pairingCode") && written.contains("sessionOpened"), "the audit log was read");
    for code in [&qr["c"], &second["c"], &third["c"]] {
        assert!(!written.contains(code.as_str().unwrap()), "a pairing code was written to a file");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_key_ends_the_gateway_with_24() {
    let mut s = Stage::up().await;
    assert_eq!(s.daemon.window(Method::DELETE, "/api/remote/key", json!({})).await.0, 200);
    let refusal = tokio::time::timeout(Duration::from_secs(20), &mut s.gateway).await.unwrap().unwrap();
    assert_eq!((refusal.status(), s.open(s.port)), (24, false), "{refusal}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_that_is_gone_ends_the_gateway_with_26() {
    let mut s = Stage::up().await;
    s.code().await;
    s.daemon.child.kill().unwrap();
    let refusal = tokio::time::timeout(Duration::from_secs(20), &mut s.gateway).await.unwrap().unwrap();
    assert_eq!((refusal.status(), s.open(s.port), s.open(s.pairing)), (26, false, false), "{refusal}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_it_off_closes_everything() {
    let mut s = Stage::up().await;
    s.code().await;
    let (status, view) = s.daemon.window(Method::PUT, "/api/remote/settings", json!({"mode": "off"})).await;
    assert_eq!((status, &view["gateway"]["state"], &view["pairing"]), (200, &json!("off"), &Value::Null));
    let refusal = tokio::time::timeout(Duration::from_secs(20), &mut s.gateway).await.unwrap().unwrap();
    assert_eq!((refusal.status(), s.open(s.port), s.open(s.pairing)), (26, false, false), "{refusal}");
}
