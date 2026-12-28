//! What the tests share: a throwaway config folder, a stand-in for the daemon, a door that lets one certificate in, and a TLS client.
//! Everything is on 127.0.0.1; no key of these tests exists anywhere else.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hyper::body::Bytes;
use hyper::StatusCode;
use kagent_core::remote::wire::{DeviceList, Hello, ToDaemon, ToGateway};
use kagent_core::remote::{Around, Refusal};
use rcgen::{CertificateParams, KeyPair};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme, SupportedProtocolVersion};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};

use crate::control::{Control, ControlError, GatewayKey, Link};
use crate::door::Door;
use crate::identity::fingerprint_of;
use crate::start::{prepare, Place, Ready};

pub const DAEMON_PORT: u16 = 17878;

pub fn key_text() -> String {
    format!("gk_{}", "0a".repeat(32))
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

/// A config folder with a Gateway key, as the daemon leaves it.
pub struct Rig {
    pub dir: tempfile::TempDir,
    pub place: Place,
}

impl Rig {
    pub fn new(remote: serde_json::Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let around = Around { under_kagent_home: true, daemon_port: DAEMON_PORT };
        let rig = Self { place: Place { config: dir.path().to_path_buf(), around, uid: crate::start::effective_uid() }, dir };
        rig.settings(remote);
        std::fs::DirBuilder::new().mode(0o700).create(rig.gateway()).unwrap();
        rig.private("gateway-key.secret", &key_text());
        rig
    }
    pub fn settings(&self, remote: serde_json::Value) {
        std::fs::write(self.dir.path().join("settings.json"), serde_json::json!({ "remote": remote }).to_string()).unwrap();
    }
    pub fn gateway(&self) -> std::path::PathBuf {
        self.dir.path().join("gateway")
    }
    pub fn private(&self, name: &str, text: &str) {
        write_mode(&self.gateway().join(name), text, 0o600);
    }
    pub fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.gateway().join(name)).unwrap()
    }
    pub fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(self.gateway()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }
    pub fn prepare(&self) -> Result<Ready, Refusal> {
        self.prepare_at(Utc::now())
    }
    pub fn prepare_at(&self, now: DateTime<Utc>) -> Result<Ready, Refusal> {
        prepare(&self.place, now)
    }
}

pub fn write_mode(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    set_mode(path, mode);
}

pub fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap(); // not a program
}

/// The daemon's end of the connection that stands: it is lost when this is dropped.
pub struct Standing {
    pub devices: watch::Sender<DeviceList>,
    pub orders: mpsc::UnboundedSender<ToGateway>,
    pub said: mpsc::UnboundedReceiver<ToDaemon>,
    _lost: oneshot::Sender<()>,
}

/// A stand-in for the daemon. `refuse`: the key is not taken; `up` false: no answer.
#[derive(Default)]
pub struct Daemon {
    pub up: std::sync::atomic::AtomicBool,
    pub refuse: std::sync::atomic::AtomicBool,
    pub asked: AtomicUsize,
    pub hellos: Mutex<Vec<Hello>>,
    /// What a pairing request is answered with, and what came.
    pub pairs: Mutex<Option<(u16, serde_json::Value)>>,
    pub paired: Mutex<Vec<(Bytes, IpAddr)>>,
    link: Mutex<Option<Standing>>,
}

impl Daemon {
    pub fn standing() -> Arc<Self> {
        let d = Self::default();
        d.up.store(true, Ordering::SeqCst);
        Arc::new(d)
    }
    /// Say something to the Gateway.
    pub fn order(&self, order: ToGateway) {
        self.link.lock().unwrap().as_ref().unwrap().orders.send(order).unwrap();
    }
    pub fn list(&self, list: DeviceList) {
        self.link.lock().unwrap().as_ref().unwrap().devices.send_replace(list);
    }
    /// The next thing the Gateway says.
    pub async fn said(&self) -> ToDaemon {
        for _ in 0..1000 {
            if let Ok(message) = self.link.lock().unwrap().as_mut().unwrap().said.try_recv() {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the Gateway said nothing");
    }
    /// The daemon goes away: its connection is lost.
    pub fn stop(&self) {
        self.up.store(false, Ordering::SeqCst);
        self.link.lock().unwrap().take();
    }
}

#[async_trait]
impl Control for Daemon {
    async fn connect(&self, key: &GatewayKey, hello: &Hello) -> Result<Link, ControlError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.refuse.load(Ordering::SeqCst) {
            return Err(ControlError::KeyRefused);
        }
        if !self.up.load(Ordering::SeqCst) {
            return Err(ControlError::Unreachable);
        }
        assert_eq!(key.expose(), key_text());
        self.hellos.lock().unwrap().push(hello.clone());
        let (_lost, lost) = oneshot::channel();
        let (devices, list) = watch::channel(DeviceList::default());
        let ((orders, ordered), (say, said)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        *self.link.lock().unwrap() = Some(Standing { devices, orders, said, _lost });
        Ok(Link { devices: list, orders: ordered, say, lost })
    }

    async fn pair(&self, key: &GatewayKey, body: Bytes, source: IpAddr) -> Result<(StatusCode, Bytes), ControlError> {
        assert_eq!(key.expose(), key_text());
        self.paired.lock().unwrap().push((body, source));
        let (status, body) = self.pairs.lock().unwrap().clone().ok_or(ControlError::Unreachable)?;
        Ok((StatusCode::from_u16(status).unwrap(), body.to_string().into()))
    }
}

/// Lets in exactly the certificates it holds. `optional` breaks the rule on purpose: it does not demand one.
#[derive(Debug, Clone, Default)]
pub struct Allowed {
    pub certs: Vec<CertificateDer<'static>>,
    pub optional: bool,
}

impl Door for Allowed {
    fn verifier(&self, _: watch::Receiver<DeviceList>) -> Arc<dyn ClientCertVerifier> {
        Arc::new(self.clone())
    }
    fn who(&self, cert: &CertificateDer<'_>, _: &DeviceList) -> Option<String> {
        self.certs.iter().any(|c| c == cert).then(|| "d_0000000a".to_string())
    }
}

fn provider() -> CryptoProvider {
    ring::default_provider()
}

impl ClientCertVerifier for Allowed {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn client_auth_mandatory(&self) -> bool {
        !self.optional
    }
    fn verify_client_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> Result<ClientCertVerified, Error> {
        match self.certs.iter().any(|c| c == cert) {
            true => Ok(ClientCertVerified::assertion()),
            false => Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)),
        }
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, s: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, s, &provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

/// The app's rule: the fingerprint of the public key, nothing else.
#[derive(Debug)]
struct Pin(String);

impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
        let (_, c) = x509_parser::parse_x509_certificate(cert).unwrap();
        match fingerprint_of(c.public_key().raw) == self.0 {
            true => Ok(ServerCertVerified::assertion()),
            false => Err(Error::General("another Gateway".into())),
        }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, s: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(m, c, s, &provider().signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, s: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, s, &provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

/// A phone: its key and a certificate for it.
pub struct Phone {
    key: KeyPair,
    pub cert: CertificateDer<'static>,
}

impl Phone {
    /// A phone with a certificate somebody else makes for its key.
    pub fn with(make: impl FnOnce(&KeyPair) -> CertificateDer<'static>) -> Self {
        let key = KeyPair::generate().unwrap();
        let cert = make(&key);
        Self { key, cert }
    }
    pub fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::default().self_signed(&key).unwrap().der().clone();
        Self { key, cert }
    }
}

pub fn client(pin: &str, phone: Option<&Phone>, version: &'static SupportedProtocolVersion) -> ClientConfig {
    let b = ClientConfig::builder_with_provider(Arc::new(provider())).with_protocol_versions(&[version]).unwrap().dangerous().with_custom_certificate_verifier(Arc::new(Pin(pin.into())));
    match phone {
        Some(p) => b.with_client_auth_cert(vec![p.cert.clone()], PrivatePkcs8KeyDer::from(p.key.serialize_der()).into()).unwrap(),
        None => b.with_no_client_auth(),
    }
}

/// Send `request` over TLS and read to the end. What came back, empty when nothing did (a refused handshake included).
pub async fn ask(port: u16, config: ClientConfig, request: &str) -> String {
    let talk = async {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from("gateway.test").unwrap(), tcp).await?;
        tls.write_all(request.as_bytes()).await?;
        let mut out = Vec::new();
        // With TLS 1.3 the refusal of the client's certificate arrives at the first read.
        let end = tls.read_to_end(&mut out).await;
        assert!(end.is_ok() || out.is_empty(), "an answer that was cut off: {end:?}");
        Ok::<_, std::io::Error>(String::from_utf8(out).unwrap())
    };
    tokio::time::timeout(Duration::from_secs(20), talk).await.expect("the Gateway neither answers nor closes").unwrap_or_default()
}

/// Send raw bytes and read to the end.
pub async fn raw(port: u16, bytes: &[u8]) -> Vec<u8> {
    let mut tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    let mut out = Vec::new();
    let talk = async {
        tcp.write_all(bytes).await?;
        tcp.read_to_end(&mut out).await
    };
    // Closed with bytes of ours unread, a socket ends with a reset: no answer either way.
    let _ = tokio::time::timeout(Duration::from_secs(20), talk).await.expect("the Gateway neither answers nor closes");
    out
}

/// Wait until something listens on `port` (`open`), or until nothing does.
pub async fn until_port(port: u16, open: bool) {
    let at: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
    for _ in 0..1000 {
        if TcpStream::connect(at).await.is_ok() == open {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("port {port}: open={open} never came");
}

/// A stand-in for the daemon's API: one request on each connection, whose bytes are kept as they came.
pub struct Backend {
    pub port: u16,
    seen: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Whether these bytes are a request with its whole body.
fn is_whole(text: &str) -> bool {
    let Some((head, body)) = text.split_once("\r\n\r\n") else { return false };
    let head = head.to_lowercase();
    match head.lines().find_map(|l| l.strip_prefix("content-length: ")) {
        Some(n) => body.len() >= n.parse().unwrap(),
        None => !head.contains("transfer-encoding: chunked") || body.ends_with("0\r\n\r\n"),
    }
}

impl Backend {
    /// `answer` gets the connection when the request is whole, or when it ended before that.
    pub async fn new<F: std::future::Future<Output = ()> + Send + 'static>(answer: impl Fn(String, TcpStream) -> F + Send + Sync + 'static) -> Self {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::<Mutex<Vec<String>>>::default();
        let (kept, answer) = (seen.clone(), Arc::new(answer));
        let task = tokio::spawn(async move {
            let mut open = tokio::task::JoinSet::new();
            loop {
                let (mut tcp, _) = listener.accept().await.unwrap();
                let (kept, answer) = (kept.clone(), answer.clone());
                open.spawn(async move {
                    let (mut all, mut buf) = (Vec::new(), vec![0u8; 64 * 1024]);
                    while !is_whole(&String::from_utf8_lossy(&all)) {
                        match tcp.read(&mut buf).await {
                            Ok(n) if n > 0 => all.extend_from_slice(&buf[..n]),
                            _ => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&all).into_owned();
                    kept.lock().unwrap().push(text.clone());
                    answer(text, tcp).await;
                });
            }
        });
        Self { port, seen, task }
    }

    /// Answers every request with these bytes and closes.
    pub async fn saying(answer: &'static str) -> Self {
        Self::new(move |_, mut tcp| async move {
            // A Gateway that went away meanwhile needs no answer.
            let _ = tcp.write_all(answer.as_bytes()).await;
        })
        .await
    }

    pub fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// Read from `io` until `is` holds of all that came; what came.
pub async fn read_until(io: &mut (impl AsyncReadExt + Unpin), is: impl Fn(&str) -> bool) -> String {
    let mut all = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&all).into_owned();
        if is(&text) {
            return text;
        }
        match io.read(&mut buf).await {
            Ok(n) if n > 0 => all.extend_from_slice(&buf[..n]),
            _ => panic!("closed after {text:?}"),
        }
    }
}
