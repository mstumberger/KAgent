//! The proof of a site (security-checks.md section 5.2, T-04; security work): the file `/.well-known/kagent-check.txt` with the target's
//! token. The host is resolved once by the web tools' guard, which refuses every address that is not public, and the request goes to
//! exactly that address: no second lookup, no proxy of the environment, no redirect followed, 10 s in all, at most 4 KiB read.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use reqwest::Url;

use super::site_cert;
use crate::net::guard::clean;
use crate::web::guard::{address_blocked, Guard, Refusal as Egress, Resolver};

pub const PROOF_TIME: Duration = Duration::from_secs(10);
pub const BODY_MAX: usize = 4096;
pub const PATH: &str = "/.well-known/kagent-check.txt";
/// What a problem starts with when the certificate was the reason; the reason follows.
pub const BAD_CERTIFICATE: &str = "the certificate is not accepted: ";

/// The answer of one GET.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
    /// The body went past `BODY_MAX`: a failure, not a cut.
    pub too_long: bool,
}

/// One GET to the pinned addresses; a test gives a fake.
#[async_trait]
pub trait Fetcher: Send + Sync {
    async fn get(&self, url: &Url, pinned: &[SocketAddr]) -> Result<Answer, String>;
}

pub struct PinnedFetcher {
    /// The last word on an address before it is connected to: the web tools' guard.
    blocked: fn(IpAddr) -> bool,
    time: Duration,
    https_only: bool,
}

impl PinnedFetcher {
    pub fn new() -> Self {
        Self { blocked: address_blocked, time: PROOF_TIME, https_only: true }
    }

    /// A test's: its own judge and time, and plain http for a listener on this machine.
    #[cfg(test)]
    pub fn plain(blocked: fn(IpAddr) -> bool, time: Duration) -> Self {
        Self { blocked, time, https_only: false }
    }
}

#[async_trait]
impl Fetcher for PinnedFetcher {
    async fn get(&self, url: &Url, pinned: &[SocketAddr]) -> Result<Answer, String> {
        let host = url.host_str().ok_or("no host")?;
        if pinned.is_empty() {
            return Err("no address to connect to".into());
        }
        if pinned.iter().any(|a| (self.blocked)(a.ip())) {
            return Err("an address that is not public: nothing was sent".into());
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.time)
            .https_only(self.https_only)
            .user_agent("kagent-security-check")
            .resolve_to_addrs(host, pinned)
            .build()
            .map_err(|_| "the HTTP client could not be made")?;
        let response = client.get(url.clone()).send().await.map_err(|e| why_not(&e))?;
        let mut answer = Answer { status: response.status().as_u16(), location: response.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string), ..Default::default() };
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| "the answer broke off")?;
            if answer.body.len() + chunk.len() > BODY_MAX {
                answer.too_long = true;
                return Ok(answer);
            }
            answer.body.extend_from_slice(&chunk);
        }
        Ok(answer)
    }
}

/// Why the proof file got no answer. A certificate that is not accepted is said apart: the owner has to fix it.
fn why_not(error: &reqwest::Error) -> String {
    let certificate = site_cert::tls_error(error).and_then(site_cert::why_refused);
    match certificate {
        _ if error.is_timeout() => "the site did not answer in time".into(),
        Some(why) => format!("{BAD_CERTIFICATE}{why}"),
        None => "could not connect, or the certificate is not valid for this name".into(),
    }
}

/// What one look at a site found. `problem` is `None` when the token was there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub problem: Option<String>,
    /// The name resolved to an address that is not public: nothing was sent.
    pub address_refused: bool,
    /// What the name resolved to (assets, never checked).
    pub addresses: Vec<IpAddr>,
    /// The host a redirect named (cleaned; an asset, never followed).
    pub redirect: Option<String>,
}

pub async fn look(resolver: Arc<dyn Resolver>, fetcher: &dyn Fetcher, host: &str, token: &str) -> Look {
    let mut out = Look::default();
    let done = tokio::time::timeout(PROOF_TIME, ask(resolver, fetcher, host, token, &mut out)).await;
    out.problem = match done {
        Ok(Ok(())) => None,
        Ok(Err(why)) => Some(why),
        Err(_) => Some("the site did not answer in time".into()),
    };
    out
}

async fn ask(resolver: Arc<dyn Resolver>, fetcher: &dyn Fetcher, host: &str, token: &str, out: &mut Look) -> Result<(), String> {
    let address = format!("https://{host}{PATH}");
    let pinned = match Guard::new(resolver).check(&address).await {
        Ok(pinned) => pinned,
        Err(Egress::Address(ip)) => {
            out.address_refused = true;
            out.addresses.push(ip);
            return Err(format!("{host} resolves to {ip}, which is not a public address: nothing was sent"));
        }
        Err(_) => return Err(format!("{host} could not be resolved")),
    };
    for a in &pinned {
        if !out.addresses.contains(&a.ip()) {
            out.addresses.push(a.ip());
        }
    }
    let url = Url::parse(&address).map_err(|_| "not an address".to_string())?;
    let answer = fetcher.get(&url, &pinned).await?;
    if (300..400).contains(&answer.status) {
        let to = answer.location.as_deref().and_then(|l| url.join(l).ok()).and_then(|u| u.host_str().map(|h| clean::line(h, clean::DNS)));
        out.redirect = to.clone();
        return Err(format!("the site answered with a redirect to {}: it is not followed", to.unwrap_or_else(|| "an unknown host".into())));
    }
    if answer.status != 200 {
        return Err(format!("the file answered {} instead of 200", answer.status));
    }
    if answer.too_long || answer.body.len() > BODY_MAX {
        return Err("the file is longer than 4 KiB".into());
    }
    if token.is_empty() || String::from_utf8_lossy(&answer.body).trim() != format!("kagent-check={token}") {
        return Err("the file does not hold this target's line".into());
    }
    Ok(())
}
