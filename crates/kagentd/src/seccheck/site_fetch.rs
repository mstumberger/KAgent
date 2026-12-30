//! The one way a site check reaches a site (security-checks.md section 17; security work). Every connection of `tls`, `headers` and
//! `public-files` is made here, so the rules hold in one place: the pinned and judged address (R1), GET and HEAD only with a fixed
//! User-Agent and nothing of the owner's (R2), the budget, the spacing and the stop on pushback (R3, T-15), no body and no cookie value
//! leaves (R4), and every string of the site is cleaned (R5).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use reqwest::{Method, Url};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::Instant;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

pub use super::site_answer::{Cert, Fail, Marker, Page, Redirect, Request, Shake, Version};
use super::site_answer::{cookie, limit};
use super::site_cert;
use crate::net::guard::clean;
use crate::web::guard::{address_blocked, Resolver};

pub const AGENT: &str = "kagent-security-check";
/// The one foreign origin that is ever sent.
pub const FOREIGN_ORIGIN: &str = "https://kagent-check.invalid";
/// The one reason that means nothing listens on the port.
pub const REFUSED: &str = "nothing listens on this port";
/// The header values that are read, and no others (section 17.2).
const READ: [&str; 10] = [
    "strict-transport-security", "content-security-policy", "x-frame-options", "x-content-type-options", "referrer-policy", "server",
    "x-powered-by", "access-control-allow-origin", "access-control-allow-credentials", "cf-mitigated",
];
const VALUE_MAX: usize = 2000;
/// A policy is long, and what stands at its end counts.
const POLICY_MAX: usize = 16_000;
const COOKIES_MAX: usize = 30;
const PUSH_SLOW: usize = 5;
const PUSH_STOP: usize = 20;

/// The budget of one run on one target (R3): in code, not settings.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub requests: usize,
    pub parallel: usize,
    pub spacing: Duration,
    pub time: Duration,
    pub body: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { requests: 60, parallel: 2, spacing: Duration::from_millis(500), time: Duration::from_secs(10), body: 256 * 1024 }
    }
}

/// How the daemon reaches sites. It lives as long as the daemon: the spacing of an address holds across runs.
pub struct Net {
    /// Whether an address is one no request may go to.
    blocked: fn(IpAddr) -> bool,
    https_port: u16,
    http_port: u16,
    /// A test's own root, instead of the web's.
    root: Option<Vec<u8>>,
    pub limits: Limits,
    next: Mutex<HashMap<String, Instant>>,
}

impl Net {
    pub fn daemon() -> Self {
        Self { blocked: address_blocked, https_port: 443, http_port: 80, root: None, limits: Limits::default(), next: Mutex::default() }
    }

    /// A test's: its judge, its ports on this machine, its root and its budget. A test build connects to loopback only.
    #[cfg(test)]
    pub fn test(blocked: fn(IpAddr) -> bool, https_port: u16, http_port: u16, root: Option<Vec<u8>>, limits: Limits) -> Self {
        Self { blocked, https_port, http_port, root, limits, next: Mutex::default() }
    }

    fn roots(&self) -> Result<RootCertStore, String> {
        let mut roots = RootCertStore::empty();
        match &self.root {
            Some(der) => roots.add(CertificateDer::from(der.clone())).map_err(|_| "a root certificate cannot be read")?,
            None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        }
        Ok(roots)
    }
}

/// What a site check of a run is given.
#[derive(Clone)]
pub struct Env {
    pub resolver: Arc<dyn Resolver>,
    pub net: Arc<Net>,
    pub now: i64,
}

/// What carries a request: the network, or the built answers of the self test.
#[async_trait]
pub trait Wire: Send + Sync {
    async fn http(&self, request: &Request<'_>) -> Result<Page, String>;
    async fn handshake(&self, version: Version) -> Result<Shake, String>;
}

/// The requests of one check run on one host.
pub struct Session {
    host: String,
    /// What the spacing is kept by: the first pinned address, so names of one machine share its rate.
    pace: String,
    net: Arc<Net>,
    wire: Box<dyn Wire>,
    used: AtomicUsize,
    slots: Semaphore,
    pushed: AtomicUsize,
}

impl Session {
    pub fn over(host: &str, net: Arc<Net>, wire: Box<dyn Wire>) -> Self {
        let slots = Semaphore::new(net.limits.parallel);
        Self { host: host.to_string(), pace: host.to_string(), net, wire, used: AtomicUsize::new(0), slots, pushed: AtomicUsize::new(0) }
    }

    /// Resolves the name once and judges every address (R1); nothing is sent when one is refused.
    pub async fn open(env: &Env, host: &str) -> Result<Self, String> {
        let asked = tokio::time::timeout(env.net.limits.time, env.resolver.resolve(host, env.net.https_port)).await;
        let at = asked.map_err(|_| "the name was not resolved in time")?.map_err(|_| "the name could not be resolved")?;
        if at.is_empty() {
            return Err("the name has no address".into());
        }
        if at.iter().any(|a| (env.net.blocked)(a.ip())) {
            return Err("the name resolves to an address that is not public: nothing was sent".into());
        }
        let pace = at[0].ip().to_string();
        let wire = Real { host: host.to_string(), at: at.iter().map(SocketAddr::ip).collect(), net: env.net.clone(), now: env.now };
        Ok(Self { pace, ..Self::over(host, env.net.clone(), Box::new(wire)) })
    }

    /// One request of the budget: counted, one of at most two, and spaced from the last one to this address.
    async fn turn(&self) -> Result<tokio::sync::SemaphorePermit<'_>, Fail> {
        let pushed = self.pushed.load(Ordering::SeqCst);
        if pushed >= PUSH_STOP {
            return Err(limit("the site pushed back 20 times in a row, so the check stopped"));
        }
        if self.used.fetch_add(1, Ordering::SeqCst) >= self.net.limits.requests {
            return Err(limit("the request budget of a check is used up"));
        }
        let slot = self.slots.acquire().await.map_err(|_| limit("the check was stopped"))?;
        let gap = self.net.limits.spacing * if pushed >= PUSH_SLOW { 2 } else { 1 };
        let at = {
            let mut next = self.net.next.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let at = next.get(&self.pace).map_or(now, |last| (*last + gap).max(now));
            next.insert(self.pace.clone(), at);
            at
        };
        tokio::time::sleep_until(at).await;
        Ok(slot)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub async fn send(&self, request: Request<'_>) -> Result<Page, Fail> {
        let plain_path = |b: u8| b.is_ascii_alphanumeric() || b"/._-".contains(&b);
        if !request.path.starts_with('/') || request.path.starts_with("//") || !request.path.bytes().all(plain_path) {
            return Err(limit("a path that no check may ask for"));
        }
        let _slot = self.turn().await?;
        let answer = tokio::time::timeout(self.net.limits.time, self.wire.http(&request)).await;
        let page = answer.map_err(|_| Fail { limit: false, why: "the site did not answer in time".into() })?.map_err(|why| Fail { limit: false, why })?;
        let pushing = matches!(page.status, 403 | 429) || page.challenged();
        if !pushing {
            self.pushed.store(0, Ordering::SeqCst);
        } else if self.pushed.fetch_add(1, Ordering::SeqCst) + 1 >= PUSH_STOP {
            return Err(limit("the site pushed back 20 times in a row, so the check stopped"));
        }
        Ok(page)
    }

    pub async fn handshake(&self, version: Version) -> Result<Shake, Fail> {
        let _slot = self.turn().await?;
        let answer = tokio::time::timeout(self.net.limits.time, self.wire.handshake(version)).await;
        answer.map_err(|_| Fail { limit: false, why: "the site did not answer in time".into() })?.map_err(|why| Fail { limit: false, why })
    }
}

/// The network: the judged addresses of this run, and nothing else.
struct Real {
    host: String,
    at: Vec<IpAddr>,
    net: Arc<Net>,
    now: i64,
}

impl Real {
    fn addresses(&self, port: u16) -> Result<Vec<SocketAddr>, String> {
        // Whatever a test does, its build sends nothing off this machine.
        #[cfg(test)]
        if self.at.iter().any(|a| !a.is_loopback()) {
            return Err("a test build connects to this machine only".into());
        }
        Ok(self.at.iter().map(|a| SocketAddr::new(*a, port)).collect())
    }
}

/// Why a request got no answer, in fixed words.
fn why_not(error: &reqwest::Error) -> &'static str {
    let causes = std::iter::successors(Some(error as &(dyn std::error::Error + 'static)), |e| e.source());
    // The HTTP library has its own limits on the headers: about 400 KiB and 100 of them. Its error type is not ours to name.
    if causes.clone().any(|e| e.to_string().contains("message head is too large")) {
        return "the answer's headers are too large";
    }
    let refused = causes.filter_map(|e| e.downcast_ref::<std::io::Error>()).any(|e| e.kind() == std::io::ErrorKind::ConnectionRefused);
    match () {
        _ if error.is_timeout() => "the site did not answer in time",
        _ if refused => REFUSED,
        _ => "could not connect, or the certificate is not valid for this name",
    }
}

#[async_trait]
impl Wire for Real {
    async fn http(&self, request: &Request<'_>) -> Result<Page, String> {
        const BROKE: &str = "the answer broke off";
        let (scheme, port) = if request.plain { ("http", self.net.http_port) } else { ("https", self.net.https_port) };
        let url = Url::parse(&format!("{scheme}://{}:{port}{}", self.host, request.path)).map_err(|_| "not an address")?;
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.net.limits.time)
            .user_agent(AGENT)
            .resolve_to_addrs(&self.host, &self.addresses(port)?);
        if let Some(der) = &self.net.root {
            let root = reqwest::Certificate::from_der(der).map_err(|_| "a root certificate cannot be read")?;
            builder = builder.tls_built_in_root_certs(false).add_root_certificate(root);
        }
        let client = builder.build().map_err(|_| "the HTTP client could not be made")?;
        let mut send = client.request(if request.head { Method::HEAD } else { Method::GET }, url.clone());
        if request.foreign_origin {
            send = send.header("origin", FOREIGN_ORIGIN);
        }
        let response = send.send().await.map_err(|e| why_not(&e))?;
        let headers = response.headers();
        let text = |bytes: &[u8], max: usize| clean::line(&String::from_utf8_lossy(bytes), max);
        let mut page = Page { status: response.status().as_u16(), ..Default::default() };
        for name in READ {
            let max = if name == "content-security-policy" { POLICY_MAX } else { VALUE_MAX };
            let all: Vec<String> = headers.get_all(name).iter().map(|v| text(v.as_bytes(), max)).collect();
            if !all.is_empty() {
                page.values.push((name, clean::line(&all.join(", "), max)));
            }
        }
        page.cookies = headers.get_all("set-cookie").iter().take(COOKIES_MAX).map(|v| cookie(v.as_bytes())).collect();
        if (300..400).contains(&page.status) {
            let to = headers.get("location").and_then(|v| v.to_str().ok()).and_then(|l| url.join(l).ok());
            page.redirect = to.and_then(|u| u.host_str().map(|h| Redirect { https: u.scheme() == "https", host: clean::line(h, clean::DNS) }));
        }
        page.length = headers.get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        page.content_type = headers.get("content-type").map(|v| text(v.as_bytes(), clean::OTHER)).unwrap_or_default();
        // The body is read only for a marker, to the budget's size, and dropped here.
        if !request.markers.is_empty() {
            let mut start = Vec::new();
            let mut stream = response.bytes_stream();
            while start.len() < self.net.limits.body {
                let Some(chunk) = stream.next().await else { break };
                let chunk = chunk.map_err(|_| BROKE)?;
                let room = self.net.limits.body - start.len();
                start.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            page.hits = request.markers.iter().map(|m| m(&start)).collect();
        }
        Ok(page)
    }

    async fn handshake(&self, version: Version) -> Result<Shake, String> {
        let provider = Arc::new(ring::default_provider());
        let versions: &[&rustls::SupportedProtocolVersion] = match version {
            Version::V12 => &[&rustls::version::TLS12],
            Version::V13 => &[&rustls::version::TLS13],
        };
        // This connection sends nothing: it only takes the chain, which `site_cert` then judges.
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(versions)
            .map_err(|_| "TLS could not be set up")?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(site_cert::Take(provider.clone())))
            .with_no_client_auth();
        let name = ServerName::try_from(self.host.clone()).map_err(|_| "not a name for TLS")?;
        let at = self.addresses(self.net.https_port)?;
        let socket = TcpStream::connect(at.as_slice()).await.map_err(|_| "could not connect")?;
        let tls = match TlsConnector::from(Arc::new(config)).connect(name.clone(), socket).await {
            Ok(tls) => tls,
            Err(e) if site_cert::tls_error(&e).is_some_and(site_cert::says_no) => return Ok(Shake::Refused),
            Err(_) => return Err("the TLS handshake did not complete".into()),
        };
        let chain = tls.get_ref().1.peer_certificates().unwrap_or_default();
        site_cert::read(chain, &name, self.net.roots()?, self.now, &provider).map(Shake::Accepted)
    }
}
