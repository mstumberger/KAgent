//! Gemini's Interactions API as a job adapter (media.md section 9.1; facts 2 and 3, FROM DOCUMENTATION, NOT RECORDED):
//! `POST <base>/interactions`, `GET <base>/interactions/{id}`, `POST .../{id}/cancel`, `DELETE .../{id}`, where `<base>` is the provider's
//! address without its `/openai` (`https://generativelanguage.googleapis.com/v1beta`). The key goes only in `x-goog-api-key`, never in a
//! URL; the client given must follow no redirect (a 3xx is an error), so the key never travels to another host.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use super::{block_code, clean_text, walk, JobError, JobKind, JobRequest, MediaJobs, Poll, Sink, Submitted};

/// The revision the documentation's examples send.
pub const API_REVISION: &str = "2026-05-20";
/// A background create answers at once with an id; this is generous.
const SUBMIT_SECS: u64 = 120;
/// The synchronous fallback holds one call this long (decision 8).
pub const SYNC_SECS: u64 = 15 * 60;
/// A poll that carries a 100 MB video as base64 may take a while.
const POLL_SECS: u64 = 10 * 60;
/// An error answer is read up to this many bytes.
const MAX_ERROR_BYTES: usize = 64 * 1024;
/// The host of Gemini's API: a provider of another host does not run jobs here (media.md section 9.1).
pub const GEMINI_HOST: &str = "generativelanguage.googleapis.com";

#[derive(Clone)]
pub struct GeminiInteractions {
    http: reqwest::Client,
    base: String,
    key: String,
    /// A shorter time limit for every request (tests only set it: a create's 120 s cannot be waited out in a test).
    limit: Option<Duration>,
}

impl std::fmt::Debug for GeminiInteractions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeminiInteractions").field("base", &self.base).field("key", &(!self.key.is_empty())).finish()
    }
}

/// The Interactions base of a provider address: a trailing `/openai` (the chat endpoint of the template) and slashes removed.
pub fn interactions_base(provider_base: &str) -> String {
    let b = provider_base.trim().trim_end_matches('/');
    b.strip_suffix("/openai").unwrap_or(b).trim_end_matches('/').to_string()
}

/// Whether `base` is Gemini's own API host.
pub fn is_gemini_host(base: &str) -> bool {
    reqwest::Url::parse(base).ok().and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(GEMINI_HOST))).unwrap_or(false)
}

/// The most characters of an interaction id KAgent keeps.
const MAX_ID_CHARS: usize = 512;

/// An interaction id as KAgent keeps it (an `interactions/` prefix is taken off): not empty, at most 512 characters, no control character,
/// not `.` or `..`. The id's form is not documented, so any other id is taken and percent-encoded where it goes into a path (review M2).
fn checked_id(remote_id: &str) -> Option<&str> {
    usable(remote_id.strip_prefix("interactions/").unwrap_or(remote_id))
}

fn usable(id: &str) -> Option<&str> {
    let ok = !id.is_empty() && id.chars().count() <= MAX_ID_CHARS && id != "." && id != ".." && !id.chars().any(char::is_control);
    ok.then_some(id)
}

/// The kept id as one path segment: every byte but letters, digits, `-`, `_`, `.` and `~` percent-encoded (so `a/b` is `a%2Fb`). The
/// prefix was taken off once when the id was kept; it is not taken off again here (review 3).
fn segment(remote_id: &str) -> Result<String, JobError> {
    let id = usable(remote_id).ok_or_else(|| JobError::Other("the provider gave a job id KAgent cannot use".into()))?;
    Ok(id.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect())
}

/// The body of a create (facts 2 and 3). Music leaves `response_format` out (the default MP3).
pub fn create_body(r: &JobRequest) -> Value {
    let input = match &r.image {
        // The shape of an image part is not in the pages read: `type`, `data` (base64) and `mime_type`, as the result parts are.
        Some((bytes, mime)) => json!([{"type": "text", "text": r.prompt}, {"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(bytes), "mime_type": mime}]),
        None => json!(r.prompt),
    };
    let mut body = json!({"model": r.model, "input": input, "store": true});
    if r.background {
        body["background"] = json!(true);
    }
    if r.kind == JobKind::Video {
        body["response_format"] = json!({"type": "video", "aspect_ratio": r.aspect.as_deref().unwrap_or("16:9"), "resolution": "720p", "duration": format!("{}s", r.seconds.unwrap_or(10))});
    }
    body
}

/// Whether a 400 says the model does not run in the background: an `INVALID_ARGUMENT` whose field violation names `background`, or whose
/// message says background mode is not supported for the model. The exact wording is not in the pages read (facts 2): this matches the
/// documented error shape (`error.status`, `error.details[].fieldViolations[].field`), not any 400 that mentions the word.
fn background_refused(v: &Value) -> bool {
    let status = v.pointer("/error/status").and_then(Value::as_str).unwrap_or("");
    if status != "INVALID_ARGUMENT" {
        return false;
    }
    let field = v.pointer("/error/details").and_then(Value::as_array).into_iter().flatten().filter_map(|d| d.get("fieldViolations").and_then(Value::as_array)).flatten().any(|f| f.get("field").and_then(Value::as_str) == Some("background"));
    let message = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("").to_lowercase();
    field || (message.contains("background") && message.contains("not supported"))
}

impl GeminiInteractions {
    /// `provider_base` is the provider's address (with or without `/openai`). `http` must follow no redirect.
    pub fn new(http: reqwest::Client, provider_base: &str, key: &str) -> Self {
        Self { http, base: interactions_base(provider_base), key: key.to_string(), limit: None }
    }

    /// Every request's time limit cut to `limit` (a test of what runs inside the limit).
    #[cfg(test)]
    pub(crate) fn time_limit(self, limit: Duration) -> Self {
        Self { limit: Some(limit), ..self }
    }

    fn request(&self, method: reqwest::Method, path: &str, secs: u64) -> reqwest::RequestBuilder {
        let time = self.limit.map_or(Duration::from_secs(secs), |l| l.min(Duration::from_secs(secs)));
        self.http.request(method, format!("{}{path}", self.base)).timeout(time).header("x-goog-api-key", &self.key).header("Api-Revision", API_REVISION)
    }

    fn reason(&self, e: reqwest::Error) -> JobError {
        let e = e.without_url();
        // A request that could not be built (a header value it refuses) was never sent (review 2).
        let sent = !e.is_connect() && !e.is_builder();
        let why = if e.is_timeout() {
            "no answer in time".to_string()
        } else if e.is_connect() {
            "the connection was refused or failed".to_string()
        } else {
            clean_text(&e.to_string(), &self.key).chars().take(120).collect()
        };
        JobError::Unreachable { sent, why }
    }

    /// The error of a status and its body (an `error` object with `code`, `status`, `message`; facts 3).
    fn error_of(&self, status: u16, body: &str) -> JobError {
        let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let word = |k: &str| v.pointer(&format!("/error/{k}")).map(|c| c.as_str().map(str::to_string).unwrap_or_else(|| c.to_string())).unwrap_or_default();
        let message = clean_text(&if v.is_null() { body.to_string() } else { word("message") }, &self.key);
        let block = block_code(&word("status")).or_else(|| block_code(&word("code"))).or_else(|| message.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).find_map(|w| super::BLOCK_CODES.iter().copied().find(|b| *b == w)));
        match status {
            _ if block.is_some() => JobError::Refused(block.unwrap_or_default().into()),
            300..=399 => JobError::Other(format!("{status}: a redirect, which is not followed")),
            400 if background_refused(&v) => JobError::BackgroundRefused(message),
            401 | 403 => JobError::WrongKey,
            404 => JobError::NotFound,
            402 | 429 => JobError::Quota,
            400 | 422 => JobError::Invalid(if message.is_empty() { format!("{status}") } else { message }),
            500..=599 => JobError::Busy(format!("{status}")),
            _ => JobError::Other(format!("{status}: {message}")),
        }
    }

    /// Sends `rb`; a status other than 2xx is the error of its body.
    async fn send(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response, JobError> {
        let mut r = rb.send().await.map_err(|e| self.reason(e))?;
        let status = r.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(r);
        }
        let mut body = Vec::new();
        while let Ok(Some(chunk)) = r.chunk().await {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_ERROR_BYTES {
                break;
            }
        }
        Err(self.error_of(status, &String::from_utf8_lossy(&body[..body.len().min(MAX_ERROR_BYTES)])))
    }

    /// The answer streamed to `sink.body()` within `sink.max_body`, then read as an interaction; with it, the top-level `id` when it was
    /// read, even if the rest could not be (review 2, SH7: a create that was accepted can then still be cancelled).
    async fn interaction(&self, r: reqwest::Response, kind: JobKind, sink: &Sink) -> (Result<(Value, Poll), JobError>, Option<String>) {
        let out = self.keep_body(r, sink).await;
        let body_there = sink.body().exists();
        let (parsed, id) = if out.is_ok() || body_there {
            // The gate holds only the decode (review 3, M1): the body is on disk already, so no network timer runs while this waits. The
            // permit goes into the blocking task, so it is held until the decode really ends, even when this future is dropped (review 4).
            let permit = sink.admit().await;
            let s = sink.clone();
            match tokio::task::spawn_blocking(move || {
                let _permit = permit;
                walk::read_body(&s)
            })
            .await
            {
                Ok((parsed, id)) => (out.and(parsed), id),
                Err(e) => (Err(JobError::Storage(e.to_string())), None),
            }
        } else {
            (out.map(|()| (Value::Null, Vec::new())), None)
        };
        super::remove(&sink.body());
        let read = match parsed {
            Ok((v, pieces)) => walk::interpret(&v, pieces, kind, sink, &self.key).map(|poll| (v, poll)),
            Err(e) => Err(e),
        };
        (read.inspect_err(|_| sink.clear()), id)
    }

    async fn keep_body(&self, mut r: reqwest::Response, sink: &Sink) -> Result<(), JobError> {
        if r.content_length().is_some_and(|n| n > sink.max_body) {
            return Err(JobError::TooLarge(sink.max_body));
        }
        let stored = |e: std::io::Error| JobError::Storage(format!("the download could not be written: {e}"));
        tokio::fs::create_dir_all(&sink.dir).await.map_err(stored)?;
        let mut f = tokio::fs::File::create(sink.body()).await.map_err(stored)?;
        let mut got = 0u64;
        loop {
            let chunk = match r.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(e) => {
                    let why = match self.reason(e) {
                        JobError::Unreachable { why, .. } => why,
                        other => other.plain("the provider"),
                    };
                    return Err(JobError::Cut(why));
                }
            };
            got += chunk.len() as u64;
            if got > sink.max_body {
                return Err(JobError::TooLarge(sink.max_body));
            }
            f.write_all(&chunk).await.map_err(stored)?;
        }
        f.flush().await.map_err(stored)?;
        Ok(())
    }
}

#[async_trait]
impl MediaJobs for GeminiInteractions {
    async fn submit(&self, request: &JobRequest, sink: &Sink) -> Result<Submitted, JobError> {
        if self.key.is_empty() {
            return Err(JobError::NoKey);
        }
        let secs = if request.background { SUBMIT_SECS } else { SYNC_SECS };
        let r = self.send(self.request(reqwest::Method::POST, "/interactions", secs).json(&create_body(request))).await?;
        // From here the create was accepted: whatever goes wrong, the job may run and be billed (review M2). Only the decode waits for the
        // gate, inside `interaction`.
        let (read, id) = self.interaction(r, request.kind, sink).await;
        let id = id.as_deref().and_then(checked_id).map(str::to_string);
        let (v, poll) = read.map_err(|e| JobError::Accepted { remote_id: id.clone(), why: e.plain("the provider") })?;
        let remote_id = v.get("id").and_then(Value::as_str).and_then(checked_id).map(str::to_string);
        match (poll, remote_id) {
            (Poll::Running, Some(id)) => Ok(Submitted::Started { remote_id: id }),
            (Poll::Running, None) => Err(JobError::Accepted { remote_id: None, why: "it gave no id KAgent can follow".into() }),
            (poll, id) => Ok(Submitted::Finished { remote_id: id, poll }),
        }
    }

    async fn poll(&self, remote_id: &str, kind: JobKind, sink: &Sink) -> Result<Poll, JobError> {
        let id = segment(remote_id)?;
        let r = self.send(self.request(reqwest::Method::GET, &format!("/interactions/{id}"), POLL_SECS)).await?;
        Ok(self.interaction(r, kind, sink).await.0?.1)
    }

    async fn cancel(&self, remote_id: &str) -> Result<(), JobError> {
        let id = segment(remote_id)?;
        self.send(self.request(reqwest::Method::POST, &format!("/interactions/{id}/cancel"), SUBMIT_SECS).json(&json!({}))).await.map(|_| ())
    }

    async fn delete(&self, remote_id: &str) -> Result<(), JobError> {
        let id = segment(remote_id)?;
        self.send(self.request(reqwest::Method::DELETE, &format!("/interactions/{id}"), SUBMIT_SECS)).await.map(|_| ())
    }
}
