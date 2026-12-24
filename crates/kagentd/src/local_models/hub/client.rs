//! The client of the Hub (local-models.md section 10): every request is a GET through the web
//! transport (`web.md` section 1), after the host allow-list and the guard. Redirects are followed by
//! hand, each hop admitted again. The owner's token goes to the Hub's own host only, in a header, and is
//! in no error text.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Url;
use serde_json::Value;

use super::hosts::HubEgress;
use super::limit;
use crate::secrets::{TokenStore, HF_TOKEN};
use crate::web::{Answer, Egress, Guard, Request, SystemResolver, Transport};

pub const BASE: &str = "https://huggingface.co";
/// The dataset viewer (datasets.md section 3): metadata only, never a file body, never a token.
// `cfg(test)` until the preview (commit 5 of the datasets feature) calls the viewer: the release build has no caller yet, and a constant nothing
// reads is a dead-code error. That commit removes this line and the two like it.
#[cfg(test)]
pub const VIEWER_BASE: &str = "https://datasets-server.huggingface.co";
/// A viewer answer is read up to this.
#[cfg(test)]
pub const VIEWER_CAP: usize = 2 * 1024 * 1024;
/// An API answer is read up to this (local-models.md section 10).
pub const API_CAP: usize = 1024 * 1024;
const API_TIMEOUT: Duration = Duration::from_secs(20);
const FILE_TIMEOUT: Duration = Duration::from_secs(24 * 3600);
const MAX_HOPS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubError {
    /// 401 or 403: a gated repository, or a token the Hub does not accept.
    Unauthorized { token_set: bool },
    NotFound,
    Status(u16),
    /// GitHub's rate limit (a 403 or 429 with the limit used up), with the time it resets when the headers say (Unix seconds). Only for
    /// the GitHub clients: no token is involved, none is ever sent there.
    RateLimited { reset: Option<i64> },
    /// Nothing came back, or the host was refused: in words, without a URL query or a token.
    Net(String),
    /// More than this many bytes (the cap of the call).
    TooLarge(usize),
    Parse(String),
    /// 429 of the Hub or of the dataset viewer (not GitHub): the bucket and the seconds to wait, from the `RateLimit` header when it has
    /// the documented shape (`limit.rs`). Nothing is retried by itself.
    Limited { bucket: Option<String>, wait_s: Option<u64> },
    /// 503 of the Hub or of the dataset viewer (not GitHub): not ready yet (the viewer has not prepared a dataset), with the seconds of
    /// `Retry-After` when it gives a number. Nothing is retried by itself.
    Busy { retry_after_s: Option<u64> },
}

impl std::fmt::Display for HubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized { token_set: false } => write!(f, "this repository is gated: it needs a Hugging Face token (and the licence accepted on the Hub). Paste a token in Settings -> Local models."),
            Self::Unauthorized { token_set: true } => write!(f, "the Hub refused the token: it may be wrong, or the licence of this repository is not accepted on huggingface.co with that account"),
            Self::NotFound => write!(f, "the Hub has no such repository or file"),
            Self::Status(c) => write!(f, "the Hub answered {c}"),
            Self::RateLimited { reset } => {
                let at = reset.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|t| format!(" (it resets at {})", t.with_timezone(&chrono::Local).format("%H:%M")));
                write!(f, "GitHub's rate limit is used up, try again later{}", at.unwrap_or_default())
            }
            Self::Net(why) => write!(f, "the Hub could not be reached: {why}"),
            Self::TooLarge(cap) => write!(f, "the Hub's answer is larger than {} MB", (*cap).div_ceil(1024 * 1024)),
            Self::Parse(why) => write!(f, "the Hub's answer could not be read: {why}"),
            Self::Limited { bucket, wait_s } => write!(f, "{}", super::limit::words(bucket.as_deref(), *wait_s)),
            Self::Busy { retry_after_s: Some(s) } => write!(f, "the Hub is not ready yet: try again in {s} s"),
            Self::Busy { retry_after_s: None } => write!(f, "the Hub is not ready yet: try again in a few minutes"),
        }
    }
}

/// A JSON answer, and the `rel="next"` link of its `Link` header.
pub struct Json {
    pub value: Value,
    pub next: Option<String>,
}

pub struct Hub {
    api: Transport,
    files: Transport,
    pub base: String,
    token: TokenStore,
    /// A client of GitHub: a 401, 403 or 429 is GitHub's own refusal (its rate limit), never "needs a Hugging Face token".
    github: bool,
}

/// What a 401, 403 or 429 of GitHub means: the rate limit when the headers say so (`x-ratelimit-remaining: 0`, `retry-after`, or a 429),
/// else the plain status.
fn github_refusal(answer: &Answer) -> HubError {
    let remaining_zero = answer.header("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
    if answer.status != 429 && !remaining_zero && answer.header("retry-after").is_none() {
        return HubError::Status(answer.status);
    }
    let reset = answer.header("x-ratelimit-reset").and_then(|v| v.trim().parse::<i64>().ok()).or_else(|| answer.header("retry-after").and_then(|v| v.trim().parse::<i64>().ok()).map(|s| chrono::Utc::now().timestamp() + s));
    HubError::RateLimited { reset }
}

fn authority(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    Some(format!("{}:{}", u.host_str()?, u.port_or_known_default()?))
}

impl Hub {
    /// The Hub as the daemon talks to it: the web guard behind the host allow-list.
    pub fn new(config_dir: &Path) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::new(Arc::new(Guard::new(Arc::new(SystemResolver)))));
        Self::with(egress, BASE.into(), TokenStore::slot(config_dir, HF_TOKEN))
    }

    pub fn with(egress: Arc<dyn Egress>, base: String, token: TokenStore) -> Self {
        let user_agent = format!("KAgent/{}", env!("CARGO_PKG_VERSION"));
        let api = Transport { egress: egress.clone(), user_agent: user_agent.clone(), accept: "application/json".into(), timeout: API_TIMEOUT };
        let files = Transport { egress, user_agent, accept: "*/*".into(), timeout: FILE_TIMEOUT };
        Self { api, files, base, token, github: false }
    }

    /// The client of the dataset viewer: the same host rule (`datasets-server.huggingface.co` is a subdomain of `huggingface.co`), and NO
    /// token ever (`TokenStore::None`): a gated dataset gets no viewer preview (datasets.md section 3). (`cfg(test)` until commit 5, see `VIEWER_BASE`.)
    #[cfg(test)]
    pub fn viewer() -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::new(Arc::new(Guard::new(Arc::new(SystemResolver)))));
        Self::with(egress, VIEWER_BASE.into(), TokenStore::None)
    }

    /// The viewer on a loopback fake (tests).
    #[cfg(test)]
    pub fn viewer_for_test(base: String) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::loopback(Arc::new(crate::web::Unchecked)));
        Self::with(egress, base, TokenStore::None)
    }

    /// The client of the release files of GitHub (ocr.md section 10.3): no token is ever sent, the egress allows GitHub's hosts only.
    pub fn github(config_dir: &Path) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::github(Arc::new(Guard::new(Arc::new(SystemResolver)))));
        Self { github: true, ..Self::with(egress, "https://github.com".into(), TokenStore::File(config_dir.join("no-such-token"))) }
    }

    /// The client of the llama.cpp setup (local-models.md section 13F.5): the release API and the archives on the exact hosts of
    /// `LLAMA_HOSTS`, no token ever.
    pub fn llama() -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::llama(Arc::new(Guard::new(Arc::new(SystemResolver)))));
        Self { github: true, ..Self::with(egress, crate::local_models::runtime::release::API.into(), TokenStore::None) }
    }

    /// The same on a loopback fake (tests).
    #[cfg(test)]
    pub fn llama_for_test(base: String) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::llama_loopback(Arc::new(crate::web::Unchecked)));
        Self { github: true, ..Self::with(egress, base, TokenStore::None) }
    }

    /// The client of the local speech files (local-speech.md section 5): only the catalog's exact addresses and the Hub's file hosts, no
    /// token ever. In a debug daemon the seam `KAGENT_FAKE_SPEECH_HOST` moves the catalog to a loopback fake (a release build ignores it).
    pub fn speech() -> Self {
        use crate::speech::local::egress::SpeechEgress;
        use crate::speech::local::engines::Catalog;
        let egress: Arc<dyn Egress> = match crate::seams::seam("KAGENT_FAKE_SPEECH_HOST") {
            Some(host) => Arc::new(SpeechEgress::loopback(Arc::new(crate::web::Unchecked), Catalog::shipped().on_host(&host))),
            None => Arc::new(SpeechEgress::new(Arc::new(Guard::new(Arc::new(SystemResolver))), Catalog::shipped())),
        };
        Self::with(egress, BASE.into(), TokenStore::None)
    }

    /// The same on a loopback fake that serves the catalog moved to `catalog` (tests).
    #[cfg(test)]
    pub fn speech_for_test(catalog: crate::speech::local::engines::Catalog) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(crate::speech::local::egress::SpeechEgress::loopback(Arc::new(crate::web::Unchecked), catalog));
        Self::with(egress, BASE.into(), TokenStore::None)
    }

    /// A Hub on a loopback fake (tests): plain http to 127.0.0.1 is let through, nothing else on this machine.
    #[cfg(test)]
    pub fn for_test(base: String, token_file: std::path::PathBuf) -> Self {
        let egress: Arc<dyn Egress> = Arc::new(HubEgress::loopback(Arc::new(crate::web::Unchecked)));
        Self::with(egress, base, TokenStore::File(token_file))
    }

    pub async fn token(&self) -> Option<String> {
        self.token.get().await.ok().flatten().filter(|t| !t.trim().is_empty())
    }

    pub async fn set_token(&self, token: &str) -> anyhow::Result<()> {
        self.token.set(token.trim()).await
    }

    pub async fn clear_token(&self) -> anyhow::Result<()> {
        self.token.clear().await
    }

    /// One request, redirects followed by hand (at most 5 hops), each hop admitted by the egress. The
    /// token is sent to this Hub's own authority only; `range_from > 0` asks for the rest of a file.
    async fn fetch(&self, transport: &Transport, url: &str, range_from: u64) -> Result<Answer, HubError> {
        let token = self.token().await;
        let hub = authority(&self.base);
        let mut url = url.to_string();
        for _ in 0..=MAX_HOPS {
            let mut req = Request::get(&url);
            if range_from > 0 {
                req.headers.push(("range", format!("bytes={range_from}-")));
            }
            if let (Some(t), true) = (&token, hub.is_some() && authority(&url) == hub) {
                req.headers.push(("authorization", format!("Bearer {t}")));
            }
            let answer = transport.send(req).await.map_err(|f| HubError::Net(f.to_string()))?;
            if matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
                let next = answer.header("location").ok_or_else(|| HubError::Net("a redirect without a place to go".into()))?;
                url = Url::parse(&url).and_then(|b| b.join(next)).map_err(|_| HubError::Net("a redirect to an address that is not a URL".into()))?.to_string();
                continue;
            }
            return Ok(answer);
        }
        Err(HubError::Net(format!("more than {MAX_HOPS} redirects")))
    }

    /// `GET <base><path>` as JSON (a path that starts with `/api/`).
    pub async fn get_json(&self, path: &str) -> Result<Json, HubError> {
        self.get_json_capped(&format!("{}{path}", self.base), API_CAP).await
    }

    /// `GET <url>` as JSON for a whole address (the egress of this client says which are allowed) and a cap on the body: the dataset
    /// viewer's answers are read up to 2 MB.
    pub async fn get_json_capped(&self, url: &str, cap: usize) -> Result<Json, HubError> {
        let answer = self.fetch(&self.api, url, 0).await?;
        match answer.status {
            200 => {}
            401 | 403 | 429 if self.github => return Err(github_refusal(&answer)),
            401 | 403 => return Err(HubError::Unauthorized { token_set: self.token().await.is_some() }),
            404 => return Err(HubError::NotFound),
            429 => return Err(limit::refusal(&answer)),
            503 => return Err(HubError::Busy { retry_after_s: answer.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()) }),
            c => return Err(HubError::Status(c)),
        }
        let next = answer.header("link").and_then(next_link);
        let body = answer.body(cap).await.map_err(|f| match f {
            crate::web::Fail::TooLarge(_) => HubError::TooLarge(cap),
            other => HubError::Net(other.to_string()),
        })?;
        let value = serde_json::from_slice(&body).map_err(|e| HubError::Parse(e.to_string()))?;
        Ok(Json { value, next })
    }

    /// A plain-text file of a repository (the card), at most `cap` bytes; `None` when there is none or it is not text.
    pub async fn get_text(&self, path: &str, cap: usize) -> Result<Option<(String, bool)>, HubError> {
        self.get_text_at(&format!("{}{path}", self.base), cap).await
    }

    /// The same for a whole address (the egress of this client says which are allowed).
    pub async fn get_text_at(&self, url: &str, cap: usize) -> Result<Option<(String, bool)>, HubError> {
        let answer = self.fetch(&self.api, url, 0).await?;
        match answer.status {
            200 => {}
            404 => return Ok(None),
            401 | 403 | 429 if self.github => return Err(github_refusal(&answer)),
            401 | 403 => return Err(HubError::Unauthorized { token_set: self.token().await.is_some() }),
            429 => return Err(limit::refusal(&answer)),
            c => return Err(HubError::Status(c)),
        }
        let media = answer.media_type();
        if !media.is_empty() && !media.starts_with("text/") && media != "application/octet-stream" {
            return Ok(None);
        }
        // More than `cap` is cut there, not refused: a long card is still a card.
        let mut kept = Vec::new();
        let mut cut = false;
        let mut stream = Box::pin(answer.into_stream());
        use futures::StreamExt;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|f| HubError::Net(f.to_string()))?;
            if kept.len() + chunk.len() > cap {
                kept.extend_from_slice(&chunk[..cap - kept.len()]);
                cut = true;
                break;
            }
            kept.extend_from_slice(&chunk);
        }
        Ok(Some((String::from_utf8_lossy(&kept).into_owned(), cut)))
    }

    /// A repository with its files and their checksums (`?blobs=true`).
    pub async fn repo(&self, id: &str) -> Result<super::repo::Repo, HubError> {
        if !super::repo::valid_repo_id(id) {
            return Err(HubError::NotFound);
        }
        let v = self.get_json(&format!("/api/models/{id}?blobs=true")).await?;
        super::repo::parse_repo(&v.value).map_err(HubError::Parse)
    }

    /// The bytes at `url` from `from` on (a file host this client's egress allows), as they arrive.
    pub async fn open_url(&self, url: &str, from: u64) -> Result<Answer, HubError> {
        let answer = self.fetch(&self.files, url, from).await?;
        match answer.status {
            200 | 206 => Ok(answer),
            404 => Err(HubError::NotFound),
            429 if !self.github => Err(limit::refusal(&answer)),
            c => Err(HubError::Status(c)),
        }
    }

    /// The Hub's bytes of `<repo>/resolve/main/<file>` from `from` on, as they arrive.
    pub async fn open_file(&self, repo: &str, file: &str, from: u64) -> Result<Answer, HubError> {
        let path: Vec<String> = file.split('/').map(urlencode).collect();
        let url = format!("{}/{repo}/resolve/main/{}", self.base, path.join("/"));
        let answer = self.fetch(&self.files, &url, from).await?;
        match answer.status {
            200 | 206 => Ok(answer),
            401 | 403 => Err(HubError::Unauthorized { token_set: self.token().await.is_some() }),
            404 => Err(HubError::NotFound),
            429 if !self.github => Err(limit::refusal(&answer)),
            c => Err(HubError::Status(c)),
        }
    }
}

/// The target of `<url>; rel="next"` in a `Link` header.
pub fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let (url, rest) = part.split_once(';')?;
        rest.contains("rel=\"next\"").then(|| url.trim().trim_start_matches('<').trim_end_matches('>').to_string())
    })
}

pub fn urlencode(part: &str) -> String {
    part.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_link_is_the_one_with_rel_next() {
        assert_eq!(next_link("<https://huggingface.co/api/models?cursor=abc&limit=20>; rel=\"next\"").as_deref(), Some("https://huggingface.co/api/models?cursor=abc&limit=20"));
        assert_eq!(next_link("<https://x/a>; rel=\"prev\", <https://x/b>; rel=\"next\"").as_deref(), Some("https://x/b"));
        assert_eq!(next_link("<https://x/a>; rel=\"prev\""), None);
        assert_eq!(next_link(""), None);
    }

    #[test]
    fn file_names_are_encoded_for_the_path() {
        assert_eq!(urlencode("a b+c(1).gguf"), "a%20b%2Bc%281%29.gguf");
        assert_eq!(urlencode("Q4_K-M.v1~"), "Q4_K-M.v1~");
    }

    #[test]
    fn errors_speak_and_name_no_token() {
        assert!(HubError::Unauthorized { token_set: false }.to_string().contains("needs a Hugging Face token"));
        assert!(HubError::Unauthorized { token_set: true }.to_string().contains("refused the token"));
        assert!(HubError::Net("could not connect to huggingface.co".into()).to_string().contains("huggingface.co"));
    }
}
