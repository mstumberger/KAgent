//! Where a server at an address may be reached (mcp-client.md section 8.3). The classification is `web/guard.rs`; this adds the
//! owner's "this server is on my network" and the step that matters: the host is looked up ONCE per request and the request is made
//! to that answer, so a name cannot be public for the check and loopback for the connection.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::Url;

use super::http_wire::Admit;
use crate::web::guard::{address_blocked, check_host, host_of, Resolver};

pub struct Guarded {
    resolver: Arc<dyn Resolver>,
}

impl Guarded {
    pub fn new(resolver: Arc<dyn Resolver>) -> Self {
        Self { resolver }
    }
}

fn needs_tick(what: &str) -> String {
    format!("{what}: tick \"this server is on my network\" if that is where it is")
}

#[async_trait]
impl Admit for Guarded {
    /// The addresses to connect to (pinned into the client of the request); empty for an address written in the URL.
    async fn admit(&self, url: &Url, local: bool) -> Result<Vec<SocketAddr>, String> {
        let host = host_of(url).ok_or("the address has no host")?;
        if let Ok(ip) = host.parse::<IpAddr>() {
            if !local && address_blocked(ip) {
                return Err(needs_tick(&format!("{ip} is a local or private address")));
            }
            return Ok(Vec::new());
        }
        if !local && check_host(&host).is_err() {
            return Err(needs_tick(&format!("{host} is a name of this machine or a local network")));
        }
        let port = url.port_or_known_default().unwrap_or(443);
        let found = self.resolver.resolve(&host, port).await.map_err(|e| format!("{host} could not be looked up ({})", e.kind()))?;
        if found.is_empty() {
            return Err(format!("{host} has no address"));
        }
        if !local {
            if let Some(bad) = found.iter().find(|a| address_blocked(a.ip())) {
                return Err(needs_tick(&format!("{host} resolves to {}, a local or private address", bad.ip())));
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Answers from a table, in turn when a name has several answers, and counts the lookups.
    pub(crate) struct Fake {
        pub answers: Vec<Vec<&'static str>>,
        pub calls: AtomicUsize,
    }

    #[async_trait]
    impl Resolver for Fake {
        async fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst).min(self.answers.len() - 1);
            Ok(self.answers[n].iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), port)).collect())
        }
    }

    pub(crate) fn guard(answers: Vec<Vec<&'static str>>) -> (Guarded, Arc<Fake>) {
        let fake = Arc::new(Fake { answers, calls: AtomicUsize::new(0) });
        (Guarded::new(fake.clone()), fake)
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[tokio::test]
    async fn a_public_name_that_resolves_to_a_local_address_is_refused_unless_the_owner_ticked() {
        for local_answer in ["127.0.0.1", "10.0.0.7", "192.168.1.9", "169.254.169.254", "::1", "fd00::1", "100.64.0.1"] {
            let (g, _) = guard(vec![vec![local_answer]]);
            let err = g.admit(&url("https://mcp.example.net/mcp"), false).await.unwrap_err();
            assert!(err.contains("resolves to") && err.contains("on my network"), "{local_answer}: {err}");
            let ok = g.admit(&url("https://mcp.example.net:8443/mcp"), true).await.unwrap();
            assert_eq!((ok.len(), ok[0].ip().to_string(), ok[0].port()), (1, local_answer.to_string(), 8443), "allowed with the tick");
        }
        let (g, _) = guard(vec![vec!["93.184.216.34", "127.0.0.1"]]);
        assert!(g.admit(&url("https://mcp.example.net/"), false).await.is_err(), "one local answer among public ones refuses the name");
        let (g, _) = guard(vec![vec!["93.184.216.34"]]);
        assert_eq!(g.admit(&url("https://mcp.example.net/"), false).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_literal_local_address_and_a_local_name_need_the_tick_and_are_not_looked_up() {
        let (g, fake) = guard(vec![vec!["8.8.8.8"]]);
        for u in ["https://10.1.2.3/mcp", "http://127.0.0.1:9/mcp", "http://[::1]:9/mcp", "http://localhost:9/mcp", "https://nas.local/mcp", "https://x.internal/m"] {
            assert!(g.admit(&url(u), false).await.is_err(), "{u}");
        }
        assert_eq!(g.admit(&url("http://127.0.0.1:9/mcp"), true).await.unwrap(), Vec::new(), "as the URL says");
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0, "no lookup for a literal address or a refused name");
    }

    #[tokio::test]
    async fn the_name_is_looked_up_once_per_request_and_the_answer_is_what_is_returned() {
        let (g, fake) = guard(vec![vec!["93.184.216.34"], vec!["127.0.0.1"]]);
        let first = g.admit(&url("https://mcp.example.net/mcp"), false).await.unwrap();
        assert_eq!((fake.calls.load(Ordering::SeqCst), first[0].ip().to_string()), (1, "93.184.216.34".to_string()));
        assert!(g.admit(&url("https://mcp.example.net/mcp"), false).await.is_err(), "a rebinding name is refused at its next request");
    }
}
