//! Which hosts the model library may reach (local-models.md section 10): `huggingface.co` and `hf.co`
//! with their subdomains, over https. The Hub redirects a file to one of its file hosts (the Xet bridge
//! `cas-bridge.xethub.hf.co`, or the older `cdn-lfs*.huggingface.co` and `cdn-lfs*.hf.co`); a redirect
//! to any other host is refused. This is checked before the web guard's own rules (public addresses
//! only), which every request still passes.

use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;

use crate::web::{Egress, EgressRefusal};

/// The domains of the Hub, and of GitHub's release files (the OCR helper and the language data of ocr.md section 10.3).
pub const HUB_DOMAINS: &[&str] = &["huggingface.co", "hf.co"];
pub const GITHUB_DOMAINS: &[&str] = &["github.com", "githubusercontent.com"];
/// The one file of the Hub the OCR client may fetch besides GitHub's release files: the licence of the model (ocr.md section 11.5). The
/// host and this exact path, no query, nothing else of `huggingface.co`.
pub const LICENCE_HOST: &str = "huggingface.co";
pub const LICENCE_PATH: &str = "/llamaindex/OCRia-nano-1/resolve/main/LICENSE";

/// Whether `host` is one of `domains` or a subdomain of one.
pub fn host_in(host: &str, domains: &[&str]) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    domains.iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// Whether `host` is the Hub or one of its file hosts.
#[cfg(test)]
pub fn host_allowed(host: &str) -> bool {
    host_in(host, HUB_DOMAINS)
}

/// The egress of the library: the allow-list first, then `inner` (the web guard).
pub struct HubEgress {
    inner: Arc<dyn Egress>,
    domains: &'static [&'static str],
    /// A test: plain http to 127.0.0.1 is allowed too (the fake Hub).
    loopback: bool,
}

impl HubEgress {
    pub fn new(inner: Arc<dyn Egress>) -> Self {
        Self { inner, domains: HUB_DOMAINS, loopback: false }
    }

    /// The same rule for the release files of GitHub.
    pub fn github(inner: Arc<dyn Egress>) -> Self {
        Self { inner, domains: GITHUB_DOMAINS, loopback: false }
    }

    #[cfg(test)]
    pub fn loopback(inner: Arc<dyn Egress>) -> Self {
        Self { inner, domains: HUB_DOMAINS, loopback: true }
    }
}

#[async_trait]
impl Egress for HubEgress {
    async fn admit(&self, url: &str) -> Result<Vec<SocketAddr>, EgressRefusal> {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|_| EgressRefusal::Scheme(url.chars().take(80).collect()))?;
        let host = parsed.host_str().unwrap_or_default().to_string();
        let local = self.loopback && host == "127.0.0.1" && parsed.scheme() == "http";
        let licence = self.domains == GITHUB_DOMAINS && parsed.scheme() == "https" && host.eq_ignore_ascii_case(LICENCE_HOST) && parsed.path() == LICENCE_PATH && parsed.query().is_none() && parsed.port().is_none() && parsed.username().is_empty();
        if !local && !licence {
            if !host_in(&host, self.domains) {
                let reach = if self.domains == GITHUB_DOMAINS { "OCR files come from github.com and githubusercontent.com (and their subdomains) only, and the licence of the model from its one address on huggingface.co" } else { "the model library reaches huggingface.co and hf.co (and their subdomains) only" };
                let kind = if self.domains == GITHUB_DOMAINS { "a GitHub" } else { "a Hugging Face" };
                return Err(EgressRefusal::NotAllowed(format!("\"{host}\" is not {kind} host: {reach}")));
            }
            if parsed.scheme() != "https" {
                return Err(EgressRefusal::NotAllowed(format!("downloads use https only, not {}", parsed.scheme())));
            }
        }
        self.inner.admit(url).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::Unchecked;

    #[test]
    fn the_hub_and_its_file_hosts_pass_and_look_alikes_do_not() {
        for ok in ["huggingface.co", "HuggingFace.co", "cdn-lfs.huggingface.co", "cdn-lfs-us-1.hf.co", "cas-bridge.xethub.hf.co", "hf.co", "huggingface.co."] {
            assert!(host_allowed(ok), "{ok}");
        }
        for bad in ["huggingface.co.evil.example", "evilhuggingface.co", "nothf.co", "hf.co.example.com", "huggingface.com", "example.com", "127.0.0.1", "localhost", "", "hf.co@evil.com"] {
            assert!(!host_allowed(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_ocr_client_may_fetch_one_file_of_the_hub_and_nothing_else_of_it() {
        let e = HubEgress::github(Arc::new(Unchecked));
        let url = format!("https://{LICENCE_HOST}{LICENCE_PATH}");
        assert!(e.admit(&url).await.is_ok());
        assert!(e.admit("https://github.com/run-llama/liteparse/releases/download/x/lit.tar.gz").await.is_ok());
        for bad in [
            "https://huggingface.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE?download=true",
            "https://huggingface.co/llamaindex/OCRia-nano-1/resolve/main/det.onnx",
            "https://huggingface.co/llamaindex/OCRia-nano-1",
            "https://huggingface.co/api/models",
            "https://huggingface.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE/../det.onnx",
            "http://huggingface.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE",
            "https://hf.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE",
            "https://cdn-lfs.huggingface.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE",
            "https://huggingface.co:8443/llamaindex/OCRia-nano-1/resolve/main/LICENSE",
            "https://evil.example/llamaindex/OCRia-nano-1/resolve/main/LICENSE",
        ] {
            assert!(e.admit(bad).await.is_err(), "{bad}");
        }
        // The model library's own client does not get the extra rule: it already reaches the Hub as a whole.
        assert!(HubEgress::new(Arc::new(Unchecked)).admit(&url).await.is_ok());
    }

    #[tokio::test]
    async fn only_https_to_those_hosts_is_admitted_before_the_guard_is_asked() {
        let e = HubEgress::new(Arc::new(Unchecked));
        assert!(e.admit("https://huggingface.co/api/models").await.is_ok());
        assert!(e.admit("https://cas-bridge.xethub.hf.co/x?sig=1").await.is_ok());
        for bad in ["http://huggingface.co/x", "https://evil.example/x", "https://huggingface.co.evil.example/x", "https://127.0.0.1/x", "ftp://huggingface.co/x", "not a url"] {
            assert!(e.admit(bad).await.is_err(), "{bad}");
        }
        let why = e.admit("https://evil.example/x").await.unwrap_err().to_string();
        assert!(why.contains("evil.example") && why.contains("huggingface.co and hf.co"), "{why}");
        // The web guard still applies to an allowed host: a name that resolves to a private address is refused.
        let private = HubEgress::new(Arc::new(crate::web::Guard::new(Arc::new(PrivateResolver))));
        assert!(private.admit("https://cdn-lfs.hf.co/x").await.is_err());
    }

    struct PrivateResolver;

    #[async_trait]
    impl crate::web::Resolver for PrivateResolver {
        async fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
            Ok(vec![SocketAddr::from(([10, 0, 0, 5], port))])
        }
    }
}
