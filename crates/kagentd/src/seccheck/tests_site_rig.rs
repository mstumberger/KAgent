//! The fake sites of the site checks (security-checks.md section 17.7): servers on 127.0.0.1, ports 8881 to 8889, started by the test
//! and closed with it, with certificates made here. A test build's fetcher connects to loopback only.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Datelike;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::{version, ServerConfig, SupportedProtocolVersion};
use tokio_rustls::TlsAcceptor;

use super::site_fetch::{Env, Limits, Net};
use crate::web::guard::{address_blocked, Resolver};

pub const HOST: &str = "shop.example";

/// The test's judge: this machine passes, everything else as in the daemon.
pub fn loopback_too(ip: IpAddr) -> bool {
    !ip.is_loopback() && address_blocked(ip)
}

/// A budget that keeps the tests quick.
pub fn quick() -> Limits {
    Limits { spacing: Duration::ZERO, time: Duration::from_secs(3), ..Limits::default() }
}

/// One test at a time uses the ports.
static PORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn ports() -> tokio::sync::MutexGuard<'static, ()> {
    PORTS.lock().await
}

#[derive(Default)]
pub struct Names {
    pub addresses: Mutex<Vec<String>>,
    pub asked: AtomicUsize,
}

#[async_trait]
impl Resolver for Names {
    async fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let set = self.addresses.lock().unwrap().clone();
        let set = if set.is_empty() { vec!["127.0.0.1".to_string()] } else { set };
        Ok(set.iter().map(|a| SocketAddr::new(a.parse().unwrap(), port)).collect())
    }
}

/// What a test certificate is like.
#[derive(Clone)]
pub struct CertSpec {
    pub name: &'static str,
    /// Days from `now` to its end.
    pub ends_in: i64,
    pub now: i64,
    pub self_signed: bool,
    pub common_name: Option<String>,
}

impl Default for CertSpec {
    fn default() -> Self {
        Self { name: HOST, ends_in: 3650, now: chrono::Utc::now().timestamp(), self_signed: false, common_name: None }
    }
}

pub struct Certs {
    pub root: Vec<u8>,
    pub leaf: Vec<u8>,
    key: Vec<u8>,
}

fn day(at: i64) -> (i32, u8, u8) {
    let d = chrono::DateTime::from_timestamp(at, 0).unwrap();
    (d.year(), d.month() as u8, d.day() as u8)
}

/// Test only, made for this test: a root, and a certificate it (or itself) signed.
pub fn certs(spec: &CertSpec) -> Certs {
    let root_key = KeyPair::generate().unwrap();
    let mut root = CertificateParams::default();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.distinguished_name.push(DnType::CommonName, "kagent test root");
    let root_der = root.self_signed(&root_key).unwrap().der().to_vec();
    let key = KeyPair::generate().unwrap();
    let mut leaf = CertificateParams::new(vec![spec.name.to_string()]).unwrap();
    let (y, m, d) = day(spec.now - 400 * 86_400);
    leaf.not_before = rcgen::date_time_ymd(y, m, d);
    let (y, m, d) = day(spec.now + spec.ends_in * 86_400);
    leaf.not_after = rcgen::date_time_ymd(y, m, d);
    leaf.distinguished_name = rcgen::DistinguishedName::new();
    leaf.distinguished_name.push(DnType::CommonName, spec.common_name.clone().unwrap_or_else(|| spec.name.to_string()));
    let leaf_der = if spec.self_signed { leaf.self_signed(&key) } else { leaf.signed_by(&key, &Issuer::new(root, root_key)) }.unwrap().der().to_vec();
    Certs { root: root_der, leaf: leaf_der, key: key.serialize_der() }
}

pub struct Reply {
    pub bytes: Vec<u8>,
    pub after: Duration,
}

pub fn reply(status: u16, headers: &[&str], body: &[u8]) -> Reply {
    let mut head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n", body.len());
    for h in headers {
        head.push_str(h);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    Reply { bytes, after: Duration::ZERO }
}

/// The request as received: its method, path and whole head (and anything sent after it).
#[derive(Debug, Clone)]
pub struct Got {
    pub method: String,
    pub path: String,
    pub head: String,
    pub at: Instant,
}

pub type Answer = Arc<dyn Fn(&Got) -> Reply + Send + Sync>;

pub struct Server {
    pub port: u16,
    pub connections: Arc<AtomicUsize>,
    pub log: Arc<Mutex<Vec<Got>>>,
    /// The most requests that were open at once.
    pub most: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    pub fn count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<Got> {
        self.log.lock().unwrap().clone()
    }
}

async fn listener() -> TcpListener {
    for port in 8881..=8889 {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", port)).await {
            return l;
        }
    }
    panic!("no free test port from 8881 to 8889");
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut socket: S, answer: Answer, log: Arc<Mutex<Vec<Got>>>, open: Arc<AtomicUsize>, most: Arc<AtomicUsize>) {
    let mut head = Vec::new();
    let mut chunk = [0; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match socket.read(&mut chunk).await {
            Ok(n) if n > 0 => head.extend_from_slice(&chunk[..n]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut first = head.split_whitespace();
    let got = Got { method: first.next().unwrap_or("").into(), path: first.next().unwrap_or("").into(), head: head.clone(), at: Instant::now() };
    log.lock().unwrap().push(got.clone());
    most.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
    let reply = answer(&got);
    tokio::time::sleep(reply.after).await;
    open.fetch_sub(1, Ordering::SeqCst);
    let _ = socket.write_all(&reply.bytes).await;
    let _ = socket.shutdown().await;
}

async fn start(tls: Option<TlsAcceptor>, answer: Answer) -> Server {
    let listener = listener().await;
    let port = listener.local_addr().unwrap().port();
    let (connections, log, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
    let (count, kept, high, open) = (connections.clone(), log.clone(), most.clone(), Arc::new(AtomicUsize::new(0)));
    let task = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let (tls, answer, kept, open, high) = (tls.clone(), answer.clone(), kept.clone(), open.clone(), high.clone());
            tokio::spawn(async move {
                match tls {
                    Some(acceptor) => {
                        let Ok(socket) = acceptor.accept(socket).await else { return };
                        serve(socket, answer, kept, open, high).await;
                    }
                    None => serve(socket, answer, kept, open, high).await,
                }
            });
        }
    });
    Server { port, connections, log, most, task }
}

/// A server that hands each connection to `each`.
pub async fn raw<F, Fut>(each: F) -> Server
where
    F: Fn(TcpStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = listener().await;
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let count = connections.clone();
    let task = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(each(socket));
        }
    });
    Server { port, connections, log: Arc::default(), most: Arc::default(), task }
}

/// Accepts and closes at once: a port that speaks nothing.
pub async fn deaf() -> Server {
    raw(|socket| async move { drop(socket) }).await
}

pub async fn tls_server(certs: &Certs, versions: &[&'static SupportedProtocolVersion], answer: Answer) -> Server {
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(certs.leaf.clone())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certs.key.clone())))
        .unwrap();
    start(Some(TlsAcceptor::from(Arc::new(config))), answer).await
}

pub async fn https(certs: &Certs, answer: Answer) -> Server {
    tls_server(certs, &[&version::TLS13, &version::TLS12], answer).await
}

pub async fn http(answer: Answer) -> Server {
    start(None, answer).await
}

pub fn always(status: u16, headers: &'static [&'static str], body: &'static [u8]) -> Answer {
    Arc::new(move |_| reply(status, headers, body))
}

/// What a site check is given to reach the fake site.
pub fn env(names: &Arc<Names>, https_port: u16, http_port: u16, certs: &Certs, limits: Limits, now: i64) -> Env {
    Env { resolver: names.clone(), net: Arc::new(Net::test(loopback_too, https_port, http_port, Some(certs.root.clone()), limits)), now }
}
