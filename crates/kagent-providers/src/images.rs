//! Image makers (media.md section 3): one trait and the adapter of the OpenAI-compatible endpoints, `POST <base>/images/generations`
//! (JSON) and `POST <base>/images/edits` (multipart). The cloud provider and a local server of the same shape are this one adapter with
//! another base address. Nothing here reads a setting or a key store: the daemon passes a base address and a key, and decides what
//! may be fetched when an answer holds a URL instead of the picture.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use serde_json::{json, Value};

use crate::voice::multipart::Multipart;

/// A request takes this long at most (a hosted model needs tens of seconds for four pictures).
pub const TIMEOUT_SECS: u64 = 180;
/// The answer of one request is read up to this many bytes (four pictures as base64).
pub const MAX_ANSWER_BYTES: usize = 48 * 1024 * 1024;
/// The sizes `create_image` takes (media.md section 3).
pub const SIZES: [&str; 7] = ["256x256", "512x512", "1024x1024", "1024x1536", "1536x1024", "1792x1024", "1024x1792"];

/// What an image request asks for.
#[derive(Debug, Clone)]
pub struct ImageRequest {
    pub model: String,
    pub prompt: String,
    /// 1 to 4.
    pub n: u8,
    pub size: Option<String>,
    /// The picture to edit: its bytes and type; `None` makes a new one.
    pub from: Option<(Vec<u8>, String)>,
}

/// One result: the picture itself, or where the provider keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Generated {
    Bytes(Vec<u8>),
    Url(String),
}

/// Why a request did not give pictures, in the words the owner reads (`plain`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    NoKey,
    WrongKey,
    /// 429 or 402: the quota or the balance is used up.
    Quota,
    /// 5xx.
    Busy(String),
    /// The provider's own filter said no; the reason is the provider's.
    Refused(String),
    Unreachable(String),
    Other(String),
}

impl ImageError {
    pub fn plain(&self, provider: &str) -> String {
        match self {
            Self::NoKey => format!("{provider} needs an API key: add it in Settings -> Models."),
            Self::WrongKey => format!("{provider} did not accept the key: check it in Settings -> Models."),
            Self::Quota => format!("{provider}: the quota or the balance is used up for now. Try later, or pick another image model."),
            Self::Busy(why) => format!("{provider} is busy ({why}). Try again in a minute."),
            Self::Refused(why) => format!("{provider} refused the prompt ({why})"),
            Self::Unreachable(why) => format!("{provider} is not reachable: {why}."),
            Self::Other(why) => format!("{provider} said: {why}"),
        }
    }

    /// The error of an HTTP status and the start of its body. FIXTURES of the bodies are from documentation (the OpenAI API's error object).
    pub fn from_status(status: u16, body: &str) -> Self {
        let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let code = v.pointer("/error/code").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let said = v.pointer("/error/message").or_else(|| v.get("error")).or_else(|| v.get("detail")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| body.to_string());
        let said = kagent_core::util::truncate_str(said.replace('\n', " ").trim(), 240).to_string();
        let lower = said.to_lowercase();
        let refused = ["content_policy_violation", "moderation_blocked", "safety"].iter().any(|c| code.contains(c))
            || (status == 400 && ["content policy", "safety system", "moderation", "not allowed by", "violates"].iter().any(|w| lower.contains(w)));
        match status {
            _ if refused => Self::Refused(said),
            401 | 403 => Self::WrongKey,
            402 | 429 => Self::Quota,
            500..=599 => Self::Busy(format!("{status}")),
            _ => Self::Other(format!("{status}: {said}")),
        }
    }
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.plain("the provider"))
    }
}

impl std::error::Error for ImageError {}

/// What an answer gave: the pictures, and what the provider said it charged (media.md section 8.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub items: Vec<Generated>,
    /// USD in micro-units, when the answer says (`usage.cost`, a number; shape from documentation, not recorded); a missing, negative or
    /// absurd one is none.
    pub charged_usd_micro: Option<i64>,
}

#[async_trait]
pub trait ImageMaker: Send + Sync {
    /// New pictures from a prompt, or edits of `request.from`, with what was charged when the answer says.
    async fn make_charged(&self, request: ImageRequest) -> Result<Made, ImageError>;

    /// The pictures only.
    async fn make(&self, request: ImageRequest) -> Result<Vec<Generated>, ImageError> {
        Ok(self.make_charged(request).await?.items)
    }
}

/// `usage.cost` of an answer in micro-USD: a finite number of 0 to 1 000 000.
pub fn charged_of(body: &str) -> Option<i64> {
    let v: Value = serde_json::from_str(body).ok()?;
    let cost = v.pointer("/usage/cost").and_then(Value::as_f64).filter(|c| c.is_finite() && (0.0..=1_000_000.0).contains(c))?;
    Some((cost * 1_000_000.0).round() as i64)
}

/// The results of an answer: `data[]` with `b64_json` or `url`. FIXTURES are from documentation, not recorded.
pub fn parse_answer(body: &str) -> Result<Vec<Generated>, ImageError> {
    let v: Value = serde_json::from_str(body).map_err(|_| ImageError::Other(format!("the answer is not JSON: {}", kagent_core::util::truncate_str(body.trim(), 80))))?;
    let items = v.get("data").and_then(Value::as_array).ok_or_else(|| ImageError::Other("the answer has no pictures".into()))?;
    let mut out = Vec::new();
    for item in items {
        if let Some(b64) = item.get("b64_json").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| ImageError::Other("a picture of the answer is not valid base64".into()))?;
            out.push(Generated::Bytes(bytes));
        } else if let Some(url) = item.get("url").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            out.push(Generated::Url(url.to_string()));
        }
    }
    if out.is_empty() {
        return Err(ImageError::Other("the answer has no pictures".into()));
    }
    Ok(out)
}

/// The body of a generation. `response_format` is left out: the gpt-image models refuse it and always answer base64, the older ones answer a URL
/// and both are read.
pub fn generation_body(r: &ImageRequest) -> Value {
    let mut body = json!({"model": r.model, "prompt": r.prompt, "n": r.n});
    if let Some(size) = &r.size {
        body["size"] = json!(size);
    }
    body
}

#[derive(Clone)]
pub struct OpenAiImages {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl std::fmt::Debug for OpenAiImages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiImages").field("base", &self.base).field("key", &(!self.key.is_empty())).finish()
    }
}

impl OpenAiImages {
    /// `http` should not follow redirects: a key in a header must not travel to another host.
    pub fn new(http: reqwest::Client, base: &str, key: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), key: key.to_string() }
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        let r = self.http.post(format!("{}{path}", self.base)).timeout(Duration::from_secs(TIMEOUT_SECS));
        if self.key.is_empty() { r } else { r.bearer_auth(&self.key) }
    }
}

fn reason(e: reqwest::Error) -> String {
    let e = e.without_url();
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "the connection was refused or failed".into()
    } else {
        kagent_core::util::truncate_str(&e.to_string(), 120).to_string()
    }
}

/// The body of an answer, read up to `MAX_ANSWER_BYTES`.
async fn read_capped(mut response: reqwest::Response) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| ImageError::Unreachable(reason(e)))? {
        if out.len() + chunk.len() > MAX_ANSWER_BYTES {
            return Err(ImageError::Other("the answer is larger than 48 MB".into()));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    }
}

#[async_trait]
impl ImageMaker for OpenAiImages {
    async fn make_charged(&self, request: ImageRequest) -> Result<Made, ImageError> {
        let builder = match &request.from {
            None => self.post("/images/generations").json(&generation_body(&request)),
            Some((bytes, mime)) => {
                let mut form = Multipart::default().text("model", &request.model).text("prompt", &request.prompt).text("n", &request.n.to_string());
                if let Some(size) = &request.size {
                    form = form.text("size", size);
                }
                let (content_type, body) = form.file("image", &format!("image.{}", extension(mime)), mime, bytes).finish();
                self.post("/images/edits").header("content-type", content_type).body(body)
            }
        };
        let response = builder.send().await.map_err(|e| ImageError::Unreachable(reason(e)))?;
        let status = response.status().as_u16();
        let bytes = read_capped(response).await?;
        let text = String::from_utf8_lossy(&bytes);
        if !(200..300).contains(&status) {
            return Err(ImageError::from_status(status, &text));
        }
        Ok(Made { items: parse_answer(&text)?, charged_usd_micro: charged_of(&text) })
    }
}

#[cfg(test)]
#[path = "images/tests.rs"]
mod tests;
