//! Where a local speech download may go (local-speech.md section 5, security work): the first request is exactly one address of the
//! catalog (https, huggingface.co, that path, no query, no port, no user); a redirect hop, followed by hand in `hub/client.rs`, only to a
//! file host of the Hub that local-models.md section 10 documents, over https. Anything else is refused before the web guard, which
//! every request still passes (public addresses only).

use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;

use super::engines::Catalog;
use crate::web::{Egress, EgressRefusal};

pub struct SpeechEgress {
    inner: Arc<dyn Egress>,
    urls: Vec<String>,
    catalog: Catalog,
    /// A test or the debug seam: the catalog's addresses are on a loopback fake over http.
    loopback: bool,
}

impl SpeechEgress {
    pub fn new(inner: Arc<dyn Egress>, catalog: Catalog) -> Self {
        Self { urls: catalog.urls(), inner, catalog, loopback: false }
    }

    /// The catalog moved to a fake on `http://127.0.0.1:<port>` (a test, or a debug daemon with `KAGENT_FAKE_SPEECH_HOST`).
    pub fn loopback(inner: Arc<dyn Egress>, catalog: Catalog) -> Self {
        Self { urls: catalog.urls(), inner, catalog, loopback: true }
    }
}

#[async_trait]
impl Egress for SpeechEgress {
    async fn admit(&self, url: &str) -> Result<Vec<SocketAddr>, EgressRefusal> {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|_| EgressRefusal::Scheme(url.chars().take(80).collect()))?;
        let host = parsed.host_str().unwrap_or_default().to_string();
        let plain = parsed.username().is_empty() && parsed.password().is_none() && parsed.query().is_none() && parsed.fragment().is_none();
        let exact = self.urls.iter().any(|u| u == url) && plain && parsed.port().is_none() == !self.loopback;
        let scheme_ok = parsed.scheme() == "https" || (self.loopback && exact && parsed.scheme() == "http" && host == "127.0.0.1");
        let redirect = parsed.scheme() == "https" && parsed.username().is_empty() && parsed.password().is_none() && parsed.port().is_none() && self.catalog.redirect_allowed(&host);
        if !(exact && scheme_ok) && !redirect {
            let why = if parsed.scheme() != "https" { format!("downloads use https only, not {}", parsed.scheme()) } else { format!("\"{host}\" (or that address) is not where local speech files come from: only the catalog's addresses on huggingface.co and the Hub's file hosts") };
            return Err(EgressRefusal::NotAllowed(why));
        }
        self.inner.admit(url).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::Unchecked;

    #[tokio::test]
    async fn only_the_catalogs_addresses_and_the_hubs_file_hosts_pass() {
        let e = SpeechEgress::new(Arc::new(Unchecked), Catalog::shipped());
        let base = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin";
        assert!(e.admit(base).await.is_ok());
        assert!(e.admit("https://huggingface.co/rhasspy/piper-voices/resolve/main/sl/sl_SI/artur/medium/MODEL_CARD").await.is_ok());
        assert!(e.admit("https://cas-bridge.xethub.hf.co/xet-bridge-us/abc?sig=1").await.is_ok(), "a redirect to the Hub's file host");
        for bad in [
            "http://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin?download=true",
            "https://huggingface.co:8443/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
            "https://user@huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
            "https://huggingface.co/api/models",
            "https://evil.example/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
            "https://huggingface.co.evil.example/x",
            "http://cas-bridge.xethub.hf.co/x",
            "https://:secret@cas-bridge.xethub.hf.co/x",
            "https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.6/whisper-cli",
            "not a url",
        ] {
            assert!(e.admit(bad).await.is_err(), "{bad}");
        }
        // The loopback form admits the moved addresses over http, and nothing else of the machine.
        let moved = Catalog::shipped().on_host("http://127.0.0.1:9");
        let l = SpeechEgress::loopback(Arc::new(Unchecked), moved);
        assert!(l.admit("http://127.0.0.1:9/ggerganov/whisper.cpp/resolve/main/ggml-base.bin").await.is_ok());
        assert!(l.admit("http://127.0.0.1:9/elsewhere/ggml-base.bin").await.is_err());
        assert!(l.admit("http://localhost:9/ggerganov/whisper.cpp/resolve/main/ggml-base.bin").await.is_err());
    }
}
