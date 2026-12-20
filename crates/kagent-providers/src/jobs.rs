//! Long media jobs (media.md section 9): a paid call of a video or music model that is submitted, polled and fetched once. One trait,
//! `MediaJobs`, and the adapter of Gemini's Interactions API (`jobs/gemini.rs`). Every shape is FROM DOCUMENTATION, NOT RECORDED
//! (`plans/facts-media-jobs.md`). Nothing here reads a setting or a key store: the daemon passes a base address and a key, and decides what
//! happens to the money and the file. Everything a provider says is data: it is cut and cleaned before anyone reads it.

#[path = "jobs/gemini.rs"]
pub mod gemini;
#[path = "jobs/walk.rs"]
mod walk;

pub use gemini::GeminiInteractions;

use std::path::{Path, PathBuf};

use async_trait::async_trait;

/// What a job makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Video,
    Music,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Music => "music",
        }
    }
}

/// The lowercase block codes of Lyria ("Blocked requests are not billed"; facts 3).
pub const BLOCK_CODES: [&str; 5] = ["prohibited_content", "recitation", "safety", "blocklist", "content_blocked"];

/// One job to submit.
#[derive(Debug, Clone)]
pub struct JobRequest {
    pub kind: JobKind,
    pub model: String,
    pub prompt: String,
    /// Video: 3 to 15.
    pub seconds: Option<u32>,
    /// Video: `16:9` or `9:16`.
    pub aspect: Option<String>,
    /// Video: a reference image, its bytes and type.
    pub image: Option<(Vec<u8>, String)>,
    /// `true`: the provider runs it in the background and the answer is an id to poll. `false`: the synchronous fallback (decision 8).
    pub background: bool,
}

/// Where an answer's body and the decoded result go, and how large they may be.
#[derive(Debug, Clone)]
pub struct Sink {
    pub dir: PathBuf,
    /// The job id: the files are `<stem>.body` and `<stem>.part`.
    pub stem: String,
    /// Bytes of the decoded result (video 100 MB, music 24 MB).
    pub max_decoded: u64,
    /// Bytes of the answer read from the network (video 140 MB, music 34 MB).
    pub max_body: u64,
    /// One answer decoded at a time (review 2: a 140 MB answer is held as text while it is decoded, so the daemon passes one gate for all
    /// its jobs). It holds the decode only, never the network (review 3). `None`: no gate.
    pub gate: Option<std::sync::Arc<tokio::sync::Semaphore>>,
}

impl Sink {
    /// The gate's permit, held while one answer is decoded.
    pub(crate) async fn admit(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        match &self.gate {
            Some(g) => g.clone().acquire_owned().await.ok(),
            None => None,
        }
    }

    pub fn body(&self) -> PathBuf {
        self.dir.join(format!("{}.body", self.stem))
    }

    pub fn part(&self) -> PathBuf {
        self.dir.join(format!("{}.part", self.stem))
    }

    /// One decoded `data` of an answer, before the one that is the result is chosen.
    fn piece(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{}.d{n}", self.stem))
    }

    /// Removes every file of this job's download: on a failure and at the start.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.body());
        let _ = std::fs::remove_file(self.part());
        for n in 0..walk::MAX_PIECES {
            let _ = std::fs::remove_file(self.piece(n));
        }
    }
}

/// Where a job is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    Running,
    /// The result, decoded into `Sink::part`: its mime type as the provider said and its size.
    Done { mime: String, file: PathBuf, bytes: u64 },
    /// The provider's filter said no: one of `BLOCK_CODES`.
    Blocked { code: String },
    /// It ended without a result: the provider's code and message (cleaned).
    Failed { code: String, message: String },
    Cancelled,
}

/// What a submit gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submitted {
    /// Running in the background under this id.
    Started { remote_id: String },
    /// Answered at once (the synchronous fallback, or a provider that finished in the create): the interaction's id, if it had one, and
    /// where it ended.
    Finished { remote_id: Option<String>, poll: Poll },
}

/// Why a request failed, in classes the daemon turns into sentences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    NoKey,
    /// 401, 403.
    WrongKey,
    /// 402, 429.
    Quota,
    /// 5xx.
    Busy(String),
    /// 404: the interaction is gone (or never was).
    NotFound,
    /// The prompt was blocked: one of `BLOCK_CODES`.
    Refused(String),
    /// A 400 whose message names `background`: the model does not run in the background (decision 8).
    BackgroundRefused(String),
    /// Another 400: the provider's message.
    Invalid(String),
    /// The answer was larger than its cap.
    TooLarge(u64),
    /// No answer. `sent`: the request may have reached the provider (a timeout or a cut after the connection was made).
    Unreachable { sent: bool, why: String },
    /// The create was accepted (a 2xx) and KAgent could not read or follow the answer: the job may run and be billed (review M2). The
    /// id, when it was read, is for one best-effort cancel.
    Accepted { remote_id: Option<String>, why: String },
    /// The answer arrived and KAgent could not keep it on this machine (a full disk, a write or a rename that failed, too many results):
    /// never the provider's failure (review 2, SH2).
    Storage(String),
    /// The answer was cut while its body was read (a timeout or a broken connection after the status came): transient, and counted.
    Cut(String),
    Other(String),
}

impl JobError {
    /// Whether polling again later may work.
    pub fn transient(&self) -> bool {
        matches!(self, Self::Busy(_) | Self::Unreachable { .. } | Self::Cut(_))
    }

    /// The sentence without a provider's name: `the key was not accepted`, ...
    pub fn plain(&self, provider: &str) -> String {
        match self {
            Self::NoKey => format!("{provider} needs an API key: add it in Settings -> Models"),
            Self::WrongKey => format!("{provider} did not accept the key: check it in Settings -> Models"),
            Self::Quota => format!("{provider}: the quota or the balance is used up for now"),
            Self::Busy(why) => format!("{provider} is busy ({why})"),
            Self::NotFound => format!("{provider} no longer knows this job"),
            Self::Refused(code) => format!("{provider} refused the prompt ({code})"),
            Self::BackgroundRefused(why) => format!("{provider} does not run this model in the background ({why})"),
            Self::Invalid(why) => format!("{provider} did not take the request ({why})"),
            Self::TooLarge(cap) => format!("the answer of {provider} is larger than {} MB", cap / 1024 / 1024),
            Self::Unreachable { why, .. } => format!("{provider} is not reachable: {why}"),
            Self::Accepted { why, .. } => format!("{provider} took the job and its answer could not be used ({why})"),
            Self::Storage(why) => format!("the answer of {provider} could not be kept on this machine ({why})"),
            Self::Cut(why) => format!("the answer of {provider} was cut while it was read ({why})"),
            Self::Other(why) => format!("{provider} said: {why}"),
        }
    }
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.plain("the provider"))
    }
}

impl std::error::Error for JobError {}

/// A job adapter.
#[async_trait]
pub trait MediaJobs: Send + Sync {
    async fn submit(&self, request: &JobRequest, sink: &Sink) -> Result<Submitted, JobError>;
    async fn poll(&self, remote_id: &str, kind: JobKind, sink: &Sink) -> Result<Poll, JobError>;
    async fn cancel(&self, remote_id: &str) -> Result<(), JobError>;
    async fn delete(&self, remote_id: &str) -> Result<(), JobError>;
}

/// A provider's text as data: control characters gone, `secret` (the key) cut out, at most 300 characters.
pub fn clean_text(text: &str, secret: &str) -> String {
    let mut t: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if secret.len() >= 8 {
        t = t.replace(secret, "[key]");
    }
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 300 {
        format!("{}...", t.chars().take(300).collect::<String>())
    } else {
        t
    }
}

/// A block code in `word`: the word itself, or the last part of a URI (`.../errors/prohibited_content`).
pub fn block_code(word: &str) -> Option<&'static str> {
    let last = word.trim().rsplit(['/', '#', ':', '.']).next().unwrap_or("").to_ascii_lowercase();
    BLOCK_CODES.iter().copied().find(|c| *c == last || word.trim().eq_ignore_ascii_case(c))
}

/// Removes `path` if it is there.
pub(crate) fn remove(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
#[path = "jobs/tests.rs"]
mod tests;
