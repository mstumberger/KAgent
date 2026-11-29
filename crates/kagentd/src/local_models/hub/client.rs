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
use crate::secrets::{TokenStore, HF_TOKEN};
use crate::web::{Answer, Egress, Guard, Request, SystemResolver, Transport};

pub const BASE: &str = "https://huggingface.co";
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
    /// Nothing came back, or the host was refused: in words, without a URL query or a token.
    Net(String),
    TooLarge,
    Parse(String),
}

impl std::fmt::Display for HubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized { token_set: false } => write!(f, "this repository is gated: it needs a Hugging Face token (and the licence accepted on the Hub). Paste a token in Settings -> Local models."),
            Self::Unauthorized { token_set: true } => write!(f, "the Hub refused the token: it may be wrong, or the licence of this repository is not accepted on huggingface.co with that account"),
            Self::NotFound => write!(f, "the Hub has no such repository or file"),
            Self::Status(c) => write!(f, "the Hub answered {c}"),
            Self::Net(why) => write!(f, "the Hub could not be reached: {why}"),
            Self::TooLarge => write!(f, "the Hub's answer is larger than {} MB", API_CAP / (1024 * 1024)),
            Self::Parse(why) => write!(f, "the Hub's answer could not be read: {why}"),
        }
    }
}

pub struct Hub {
    api: Transport,
    files: Transport,
    pub base: String,
    token: TokenStore,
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
        Self { api, files, base, token }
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

    #[cfg_attr(not(test), allow(dead_code))] // the route of the token comes with the search
    pub async fn set_token(&self, token: &str) -> anyhow::Result<()> {
        self.token.set(token.trim()).await
    }

    #[cfg_attr(not(test), allow(dead_code))] // the route of the token comes with the search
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
    pub async fn get_json(&self, path: &str) -> Result<Value, HubError> {
        let answer = self.fetch(&self.api, &format!("{}{path}", self.base), 0).await?;
        match answer.status {
            200 => {}
            401 | 403 => return Err(HubError::Unauthorized { token_set: self.token().await.is_some() }),
            404 => return Err(HubError::NotFound),
            c => return Err(HubError::Status(c)),
        }
        let body = answer.body(API_CAP).await.map_err(|f| match f {
            crate::web::Fail::TooLarge(_) => HubError::TooLarge,
            other => HubError::Net(other.to_string()),
        })?;
        serde_json::from_slice(&body).map_err(|e| HubError::Parse(e.to_string()))
    }

    /// A repository with its files and their checksums (`?blobs=true`).
    pub async fn repo(&self, id: &str) -> Result<super::repo::Repo, HubError> {
        if !super::repo::valid_repo_id(id) {
            return Err(HubError::NotFound);
        }
        let v = self.get_json(&format!("/api/models/{id}?blobs=true")).await?;
        super::repo::parse_repo(&v).map_err(HubError::Parse)
    }

    /// The bytes of `<repo>/resolve/main/<file>` from `from` on, as they arrive.
    pub async fn open_file(&self, repo: &str, file: &str, from: u64) -> Result<Answer, HubError> {
        let path: Vec<String> = file.split('/').map(urlencode).collect();
        let url = format!("{}/{repo}/resolve/main/{}", self.base, path.join("/"));
        let answer = self.fetch(&self.files, &url, from).await?;
        match answer.status {
            200 | 206 => Ok(answer),
            401 | 403 => Err(HubError::Unauthorized { token_set: self.token().await.is_some() }),
            404 => Err(HubError::NotFound),
            c => Err(HubError::Status(c)),
        }
    }
}

fn urlencode(part: &str) -> String {
    part.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
