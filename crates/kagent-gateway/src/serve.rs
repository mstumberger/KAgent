//! The network listener (remote.md sections 4.1, 5.1 and 6.3). It is open only while the control connection stands. Order for one
//! connection: its source address, the first bytes, the TLS handshake with the client certificate, and only then HTTP.

use std::convert::Infallible;
use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use kagent_core::remote::wire::Hello;
use kagent_core::remote::{Listen, Mode, Refusal, SourceRule};
use rustls::server::danger::ClientCertVerifier;
use rustls::server::NoServerSessionStorage;
use rustls::sign::SingleCertAndKey;
use rustls::ServerConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout, Instant};
use tokio_rustls::TlsAcceptor;

use crate::control::{hello, Control, ControlError, Link};
use crate::door::Door;
use crate::health;
use crate::identity::Identity;
use crate::pairing::Desk;
use crate::start::Ready;

/// A connection that has not finished its handshake by then is closed; so is one that takes longer to send a request's headers.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);

/// How long the daemon is asked before the Gateway gives up.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub retry: Duration,
    pub give_up: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { retry: Duration::from_secs(2), give_up: Duration::from_secs(60) }
    }
}

/// Connections that got nothing.
#[derive(Debug, Default)]
pub struct Counts {
    /// Closed before TLS: a source the mode does not take.
    pub sources: AtomicU64,
    /// No TLS hello, a refused or an unfinished handshake.
    pub handshakes: AtomicU64,
}

pub struct Gateway {
    pub ready: Ready,
    pub daemon_port: u16,
    pub control: Arc<dyn Control>,
    pub door: Arc<dyn Door>,
    pub timing: Timing,
    pub counts: Arc<Counts>,
}

/// The warning of section 4.5.
pub fn public_warning(l: &Listen) -> String {
    format!(
        "WARNING: remote access is PUBLIC. Anyone on the internet can reach this Gateway at {}. A single bug in it, in its TLS library or in \
KAgent is enough to hand this machine to a stranger. The address of your home is exposed to everyone who looks. Use mode vpn unless you have no other way.",
        SocketAddr::new(l.address, l.port)
    )
}

impl Gateway {
    /// Serve for as long as the daemon stands behind it; the refusal that ended it.
    pub async fn run(&self) -> Refusal {
        let listen = &self.ready.listen;
        if listen.mode == Mode::Public {
            tracing::warn!("{}", public_warning(listen));
        }
        let hello = hello(listen, &self.ready.identity.fingerprint);
        loop {
            let link = match self.connect(&hello).await {
                Ok(l) => l,
                Err(refusal) => return refusal,
            };
            let tls = tls_config(&self.ready.identity, Some(self.door.verifier(link.devices.clone())));
            let listener = match bind(SocketAddr::new(listen.address, listen.port)) {
                Ok(l) => l,
                Err(e) => return Refusal::CannotListen(listen.address, listen.port, e.kind().to_string()),
            };
            tracing::info!("listening on {} (mode {})", SocketAddr::new(listen.address, listen.port), listen.mode);
            let desk = Arc::new(Desk {
                listen: listen.clone(),
                tls: tls_config(&self.ready.identity, None),
                authority: self.ready.authority.clone(),
                control: self.control.clone(),
                key: self.ready.key.clone(),
                devices: link.devices,
                say: link.say,
            });
            // Both listeners end with the control connection. No connection belongs to a device yet, so none is dropped for one.
            tokio::select! {
                _ = serve(listener, tls, listen.sources, self.counts.clone(), link.lost) => {}
                _ = desk.attend(link.orders, |_| 0) => {}
            }
            tracing::warn!("KAgent is gone: every connection and the listener are closed");
            sleep(self.timing.retry).await;
        }
    }

    /// The control connection, tried again until `give_up`. No listener is open meanwhile.
    async fn connect(&self, hello: &Hello) -> Result<Link, Refusal> {
        let end = Instant::now() + self.timing.give_up;
        loop {
            match timeout(end.saturating_duration_since(Instant::now()), self.control.connect(&self.ready.key, hello)).await {
                Ok(Ok(link)) => return Ok(link),
                Ok(Err(ControlError::KeyRefused)) => return Err(Refusal::KeyRefused),
                Ok(Err(ControlError::Unreachable)) if Instant::now() + self.timing.retry < end => sleep(self.timing.retry).await,
                Ok(Err(ControlError::Unreachable)) => {
                    tokio::time::sleep_until(end).await;
                    return Err(Refusal::NoDaemon(self.daemon_port));
                }
                Err(_) => return Err(Refusal::NoDaemon(self.daemon_port)),
            }
        }
    }
}

/// TLS 1.3 only, nothing to resume and no early data (section 5.1). `verifier`: a client certificate is always asked for and judged by it;
/// `None` is the pairing listener alone, whose phones have none yet.
pub fn tls_config(identity: &Identity, verifier: Option<Arc<dyn ClientCertVerifier>>) -> Arc<ServerConfig> {
    let builder = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_protocol_versions(&[&rustls::version::TLS13]).expect("ring has the TLS 1.3 suites");
    let mut c = match verifier {
        Some(verifier) => builder.with_client_cert_verifier(verifier),
        None => builder.with_no_client_auth(),
    }
    .with_cert_resolver(Arc::new(SingleCertAndKey::from(identity.certified.clone())));
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    c.session_storage = Arc::new(NoServerSessionStorage {});
    c.send_tls13_tickets = 0;
    c.max_early_data_size = 0;
    Arc::new(c)
}

/// Exactly this address and port; an IPv6 socket takes no IPv4 connection.
pub fn bind(at: SocketAddr) -> std::io::Result<TcpListener> {
    let s = socket2::Socket::new(socket2::Domain::for_address(at), socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    if at.is_ipv6() {
        s.set_only_v6(true)?;
    }
    s.set_reuse_address(true)?;
    s.set_nonblocking(true)?;
    s.bind(&at.into())?;
    s.listen(128)?;
    TcpListener::from_std(s.into())
}

/// Accept until `lost` ends; then the listener and every connection are closed before this returns.
pub async fn serve(listener: TcpListener, tls: Arc<ServerConfig>, sources: SourceRule, counts: Arc<Counts>, mut lost: oneshot::Receiver<()>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut lost => break,
            Some(_) = open.join_next(), if !open.is_empty() => {}
            got = listener.accept() => match got {
                Ok((_, from)) if !sources.takes(from.ip()) => {
                    counts.sources.fetch_add(1, Ordering::Relaxed);
                }
                Ok((stream, _)) => {
                    open.spawn(one(stream, tls.clone(), counts.clone()));
                }
                // No descriptor left, or the caller went away: without a pause this would spin.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
        }
    }
    drop(listener);
    open.shutdown().await;
}

async fn one(stream: TcpStream, tls: Arc<ServerConfig>, counts: Arc<Counts>) {
    let Ok(Some(mut io)) = timeout(PATIENCE, handshake(stream, tls)).await else {
        counts.handshakes.fetch_add(1, Ordering::Relaxed);
        return;
    };
    // The verifier already demanded it. Checked again here, so that no verifier can make a certificate optional.
    if io.get_ref().1.peer_certificates().is_none_or(|c| c.is_empty()) {
        counts.handshakes.fetch_add(1, Ordering::Relaxed);
        // The connection ends either way; a failed goodbye changes nothing.
        let _ = io.shutdown().await;
        return;
    }
    let service = service_fn(|req| async move { Ok::<_, Infallible>(health::answer(&req)) });
    let served = hyper::server::conn::http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(PATIENCE).max_buf_size(24 * 1024).serve_connection(TokioIo::new(io), service).await;
    if let Err(e) = served {
        tracing::debug!("a connection ended: {e}");
    }
}

pub(crate) type Tls = tokio_rustls::server::TlsStream<tokio::io::Join<tokio::io::Chain<Cursor<[u8; 6]>, tokio::net::tcp::OwnedReadHalf>, tokio::net::tcp::OwnedWriteHalf>>;

/// Bytes that are no TLS hello get no reply at all, not even an alert: the first six are read before the TLS library sees any.
pub(crate) async fn handshake(stream: TcpStream, tls: Arc<ServerConfig>) -> Option<Tls> {
    stream.set_nodelay(true).ok()?;
    let (mut read, write) = stream.into_split();
    let mut head = [0u8; 6];
    read.read_exact(&mut head).await.ok()?;
    // A handshake record (22) of SSL 3 or later (major 3) that holds a client hello (1).
    if head[0] != 22 || head[1] != 3 || head[5] != 1 {
        return None;
    }
    let io = tokio::io::join(AsyncReadExt::chain(Cursor::new(head), read), write);
    TlsAcceptor::from(tls).accept(io).await.ok()
}
