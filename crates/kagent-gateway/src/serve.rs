//! The network listener (remote.md sections 4.1, 5.1 and 6.3). It is open only while the control connection stands. Order for one
//! connection: its source address, the first bytes, the TLS handshake with the client certificate, and only then HTTP.

use std::io::Cursor;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::remote::wire::{DeviceList, Hello};
use kagent_core::remote::{Listen, Mode, Refusal, SourceRule};
use rustls::server::danger::ClientCertVerifier;
use rustls::server::NoServerSessionStorage;
use rustls::sign::SingleCertAndKey;
use rustls::ServerConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout, Instant};
use tokio_rustls::TlsAcceptor;

use crate::apk::Offer;
use crate::control::{hello, Control, ControlError, Link};
use crate::counts::Counts;
use crate::door::Door;
use crate::identity::Identity;
use crate::pairing::Desk;
use crate::pass::{converse, Daemon};
use crate::sessions::{Sessions, LINGER};
use crate::start::Ready;
use crate::waits::Shaking;

/// A connection that has not finished its handshake by then is closed.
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

/// What a connection of the main listener is judged by and counted in, for as long as one control connection stands.
pub struct Hall {
    pub tls: Arc<ServerConfig>,
    pub sources: SourceRule,
    pub counts: Arc<Counts>,
    pub door: Arc<dyn Door>,
    pub devices: watch::Receiver<DeviceList>,
    pub sessions: Arc<Sessions>,
    pub daemon: Daemon,
    pub offer: Arc<Offer>,
}

impl Hall {
    pub fn new(ready: &Ready, door: Arc<dyn Door>, counts: Arc<Counts>, devices: watch::Receiver<DeviceList>, sessions: Arc<Sessions>, daemon_port: u16, offer: Arc<Offer>) -> Arc<Self> {
        let tls = tls_config(&ready.identity, Some(door.verifier(devices.clone())));
        Arc::new(Self { tls, sources: ready.listen.sources, counts, door, devices, sessions, daemon: Daemon { port: daemon_port, key: ready.key.clone() }, offer })
    }
}

pub struct Gateway {
    pub ready: Ready,
    pub daemon_port: u16,
    pub control: Arc<dyn Control>,
    pub door: Arc<dyn Door>,
    pub timing: Timing,
    pub counts: Arc<Counts>,
    /// The app's APK of this release, if there is one.
    pub offer: Arc<Offer>,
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
            let sessions = Sessions::new(link.say.clone(), LINGER);
            let hall = Hall::new(&self.ready, self.door.clone(), self.counts.clone(), link.devices.clone(), sessions.clone(), self.daemon_port, self.offer.clone());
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
                say: link.say.clone(),
            });
            // Everything ends with the control connection, both listeners and every connection.
            tokio::select! {
                _ = serve(listener, hall, link.lost) => {}
                _ = desk.attend(link.orders, |device| sessions.drop_device(device)) => {}
                _ = sessions.tend() => {}
                _ = self.counts.report(&link.say) => {}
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
pub async fn serve(listener: TcpListener, hall: Arc<Hall>, mut lost: oneshot::Receiver<()>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut lost => break,
            Some(_) = open.join_next(), if !open.is_empty() => {}
            got = listener.accept() => match got {
                Ok((stream, from)) => arrive(stream, from.ip(), &hall, &mut open),
                // No descriptor left, or the caller went away: without a pause this would spin.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
        }
    }
    drop(listener);
    open.shutdown().await;
}

/// A connection from `from`: closed before TLS, or on its way.
pub(crate) fn arrive(stream: TcpStream, from: IpAddr, hall: &Arc<Hall>, open: &mut JoinSet<()>) {
    if !hall.sources.takes(from) {
        hall.counts.sources.fetch_add(1, Ordering::Relaxed);
        return hall.counts.closed(from);
    }
    match hall.counts.waits.knock(from, Instant::now()) {
        Some(shaking) => drop(open.spawn(one(stream, from, hall.clone(), shaking))),
        // Its source is shut out, or no place is free.
        None => hall.counts.closed(from),
    }
}

async fn one(stream: TcpStream, from: IpAddr, hall: Arc<Hall>, shaking: Shaking) {
    let Ok(Some(mut io)) = timeout(PATIENCE, handshake(stream, hall.tls.clone())).await else {
        return hall.counts.refused(from);
    };
    // The verifier already demanded a certificate of a Paired device. Asked again here, so that no verifier can make it optional.
    let cert = io.get_ref().1.peer_certificates().and_then(|c| c.first()).cloned();
    let who = |list: &DeviceList| cert.as_ref().and_then(|c| hall.door.who(c, list));
    let device = who(&hall.devices.borrow());
    let Some(device) = device else {
        hall.counts.refused(from);
        // The connection ends either way; a failed goodbye changes nothing.
        let _ = io.shutdown().await;
        return;
    };
    hall.counts.waits.let_in(from, Instant::now());
    drop(shaking);
    let Some(mut seat) = hall.sessions.enter(&device) else {
        let _ = io.shutdown().await;
        return;
    };
    let mut devices = hall.devices.clone();
    let presence = seat.presence();
    let leave = async {
        tokio::select! {
            // The daemon wants the device out, or its list no longer has it.
            _ = &mut seat.gone => {}
            _ = devices.wait_for(|list| who(list).as_ref() != Some(&device)) => {}
        }
    };
    converse(io, hall.daemon.clone(), presence, hall.offer.clone(), leave).await;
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
