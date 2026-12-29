//! Media jobs (media.md section 9): a video or music call that runs longer than a tool call. The tool opens the job here (the limits, the
//! budget hold, the submit); `runner.rs` polls it, keeps the result once and settles the money; the owner's routes cancel and retry it. The
//! rows live in `usage.sqlite` (`usage/media_jobs.rs`) so a job survives a restart of the daemon.

mod forget;
pub use forget::{record, Record};
pub mod runner;

use std::sync::Arc;

use kagent_core::tool::ToolOutput;
use kagent_providers::jobs::{gemini, GeminiInteractions, JobError, JobKind, JobRequest, MediaJobs, Sink, Submitted};
use serde_json::{json, Value};

use super::estimate::Estimate;
use super::Media;
use crate::usage::media_jobs::{JobLimit, JobRow, JobSet, RetryLimit};
pub use runner::provider_words;

/// At most this many open jobs in one conversation, and in all (decision 9).
pub const PER_CONVERSATION: usize = 2;
pub const IN_ALL: usize = 4;
/// Minutes after the submit when a job is given up (section 9.2).
pub const VIDEO_DEADLINE_MIN: i64 = 20;
pub const MUSIC_DEADLINE_MIN: i64 = 10;
/// The first wait before a poll.
pub const FIRST_POLL_MS: i64 = 10_000;
/// The longest a create may take (the adapter's own limit is 120 s); a job still `submitting` after this and a minute more was cut off
/// on its way (a restart in between) and ends `lost`, counted as spent (review M1).
pub const SUBMIT_SECS: i64 = 120;
/// Transient errors in a row while the result is fetched before a job ends `paid_not_stored` (review S1).
pub const MAX_DOWNLOAD_TRIES: i64 = 5;
/// Minutes a retried download may take before it is `paid_not_stored` again (review 2).
pub const DOWNLOAD_DEADLINE_MIN: i64 = 10;

/// The adapter of a provider id; a test puts a fake here.
pub type AdapterFn = Arc<dyn Fn(&Media, &str) -> Result<Arc<dyn MediaJobs>, String> + Send + Sync>;
/// Tells a session that its job ended (`Agent::notify`, as a background task does).
pub type NotifyFn = Arc<dyn Fn(String, String) + Send + Sync>;

/// What a tool asks to start.
pub struct JobStart {
    pub session: String,
    pub kind: JobKind,
    pub provider_id: String,
    pub model: String,
    pub prompt: String,
    pub seconds: Option<u32>,
    pub aspect: Option<String>,
    pub instrumental: bool,
    pub image: Option<(Vec<u8>, String)>,
    pub estimate: Estimate,
    /// `"lyria-4 (Google Gemini)"`: the model in the budget's sentences.
    pub who: String,
}

pub fn kind_of(row: &JobRow) -> JobKind {
    if row.kind == "music" { JobKind::Music } else { JobKind::Video }
}

/// Where a job's download goes: the session's artifacts folder, with the caps of its kind.
pub fn sink_of(media: &Media, row: &JobRow) -> Sink {
    let (max_decoded, max_body) = match kind_of(row) {
        JobKind::Video => (kagent_core::session::artifacts::MAX_VIDEO_BYTES as u64, 140 * 1024 * 1024),
        JobKind::Music => (kagent_core::session::artifacts::MAX_AUDIO_BYTES as u64, 34 * 1024 * 1024),
    };
    Sink { dir: media.sessions.artifacts_dir(&row.session), stem: row.id.clone(), max_decoded, max_body, gate: Some(media.downloads.clone()) }
}

/// Removes a job's download, and its conversation's artifacts folder when that is left empty (a result that came back for a conversation
/// deleted meanwhile leaves no folder behind; review 2). `remove_dir` takes only an empty folder.
pub fn drop_files(media: &Media, row: &JobRow) {
    let sink = sink_of(media, row);
    sink.clear();
    let _ = std::fs::remove_dir(&sink.dir);
}

/// Removes an artifact a job just made when the job's end lost (it was cancelled, or its conversation deleted, meanwhile; review 3), then
/// the folder when that is left empty. An artifact is `<id>.<ext>` and `<id>.json`.
pub fn drop_artifact(media: &Media, row: &JobRow, artifact: &str) {
    let dir = media.sessions.artifacts_dir(&row.session);
    let prefix = format!("{artifact}.");
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    drop_files(media, row);
}

/// A job of a deleted conversation whose lock a poll still held: its conversation and the very lock the poll holds (review 3, S2: a
/// fresh lock from the map would be free at once).
#[derive(Clone)]
pub struct Doomed {
    pub session: String,
    pub lock: Arc<tokio::sync::Mutex<()>>,
}

/// `mj_` and 8 hex.
fn new_id() -> String {
    format!("mj_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

/// The job as the API shows it (api.md section 19.1): no key, no remote id, no ledger id.
pub fn view(row: &JobRow) -> Value {
    let params: Value = serde_json::from_str(&row.params).unwrap_or(json!({}));
    let estimate = if row.unpriced {
        "price unknown".to_string()
    } else if row.currency.is_empty() {
        "free".to_string()
    } else {
        format!("estimated {}", kagent_providers::price::money(row.micro, &row.currency))
    };
    json!({"id": row.id, "sessionId": row.session, "kind": row.kind, "provider": row.provider, "model": row.model, "state": row.state, "prompt": row.prompt,
           "params": params, "artifact": row.artifact, "error": row.error, "sync": row.sync, "estimate": estimate,
           "createdAt": ms_text(row.created_at), "deadlineAt": ms_text(row.deadline_at), "updatedAt": ms_text(row.updated_at)})
}

fn ms_text(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|t| t.to_rfc3339()).unwrap_or_default()
}

/// The default adapter: Gemini's Interactions API, for a Gemini provider only (media.md section 9.1).
pub fn gemini_adapter(media: &Media, provider_id: &str) -> Result<Arc<dyn MediaJobs>, String> {
    let p = media.providers.provider(provider_id).ok_or_else(|| format!("the provider {provider_id} is gone"))?;
    if p.template_id != "gemini" && !gemini::is_gemini_host(&p.api.base_url) {
        return Err(format!("{} cannot run video or music jobs: only Google Gemini's Interactions API is supported", p.name));
    }
    if !sent_safely(&p.api.base_url) {
        return Err(format!("{} cannot run video or music jobs: its address must start with https:// (plain http only to this machine)", p.name));
    }
    Ok(Arc::new(GeminiInteractions::new(media.http.clone(), &p.api.base_url, &p.api_key)))
}

/// The key goes only over https, or plain http to this machine (review 1): a base URL of a provider row is the owner's, but a typo must
/// not send the key in clear text over a network. This machine is `localhost` exactly or a literal loopback address (review 2): a name
/// under `.localhost` is resolved by whatever resolver is set up, so it is not taken on its word.
pub(crate) fn sent_safely(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else { return false };
    let loopback = |h: &str| match h.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback() || matches!(ip, std::net::IpAddr::V6(a) if a.to_ipv4_mapped().is_some_and(|v| v.is_loopback())),
        Err(_) => h.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
    };
    match url.scheme() {
        "https" => true,
        "http" => url.host_str().is_some_and(loopback),
        _ => false,
    }
}

/// Why a Retry was not done.
#[derive(Debug, PartialEq)]
pub enum RetryRefused {
    Gone,
    /// Only `paid_not_stored` is retried: the state it has.
    State(String),
    /// KAgent has this many open jobs already.
    Busy(usize),
    /// Its conversation has this many open jobs already.
    Conversation(usize),
}

/// A submit on its way: noted in `submits_in_flight` until this is dropped, whatever ends the task.
struct InFlight<'a>(&'a Media, String);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.submits_in_flight.lock().unwrap().remove(&self.1);
    }
}

impl Media {
    /// The job adapter of a provider: the test's, else Gemini's.
    pub fn job_adapter(&self, provider_id: &str) -> Result<Arc<dyn MediaJobs>, String> {
        match self.job_adapter.get() {
            Some(f) => f(self, provider_id),
            None => gemini_adapter(self, provider_id),
        }
    }

    /// The lock of one job.
    pub fn job_lock(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.job_locks.lock().unwrap().entry(id.to_string()).or_default().clone()
    }

    pub fn now_ms(&self) -> i64 {
        self.usage.now().timestamp_millis()
    }

    /// The word for the provider in a refusal: `Google` for Gemini, else its name.
    pub fn provider_word(&self, provider_id: &str) -> String {
        match self.providers.provider(provider_id) {
            Some(p) if p.template_id == "gemini" || gemini::is_gemini_host(&p.api.base_url) => "Google".into(),
            Some(p) => p.name,
            None => provider_id.to_string(),
        }
    }

    /// Opens, pays for and submits a job; answers the row as it is after the submit, or the tool's refusal. `tool` is `create_video` or
    /// `create_music`.
    pub async fn start_job(self: &Arc<Self>, s: JobStart, tool: &str) -> Result<JobRow, ToolOutput> {
        match self.nobody_answers(&s.session).await {
            Some(super::budget::NoJob::From(place)) => {
                return Err(ToolOutput::not_done(&format!("a paid media job is not started from {place}: it asks the owner every time, and nobody answers there; this version runs no media job unattended"), "tell the owner what you would make; he asks for it in the chat"));
            }
            Some(super::budget::NoJob::Unreadable) => {
                return Err(ToolOutput::not_done("this conversation's record could not be read, so no paid job is started; the daemon log has the reason", "tell the owner"));
            }
            None => {}
        }
        let adapter = self.job_adapter(&s.provider_id).map_err(|why| ToolOutput::not_done(&why, "tell the owner; he picks a Gemini model in Settings -> Models -> Model settings"))?;
        let now = self.now_ms();
        let deadline_min = if s.kind == JobKind::Music { MUSIC_DEADLINE_MIN } else { VIDEO_DEADLINE_MIN };
        let params = match s.kind {
            JobKind::Video => json!({"seconds": s.seconds.unwrap_or(10), "aspect": s.aspect.clone().unwrap_or_else(|| "16:9".into()), "resolution": "720p"}),
            JobKind::Music => json!({"instrumental": s.instrumental}),
        };
        let mut row = JobRow {
            id: new_id(),
            session: s.session.clone(),
            kind: s.kind.as_str().into(),
            provider: s.provider_id.clone(),
            model: s.model.clone(),
            remote_id: String::new(),
            state: "submitting".into(),
            spend_id: None,
            made_id: None,
            micro: 0,
            currency: String::new(),
            unpriced: false,
            settled: 0,
            sync: false,
            prompt: s.prompt.clone(),
            params: params.to_string(),
            artifact: None,
            error: None,
            attempts: 0,
            polls: 0,
            next_poll_at: now + FIRST_POLL_MS,
            created_at: now,
            deadline_at: now + deadline_min * 60_000,
            updated_at: now,
            // The call source of the turn that asked, as the ledger names it (review 1: it was always `chat`).
            source: kagent_core::model::current_source().as_str().into(),
        };
        match self.usage.counters.job_open(&row, PER_CONVERSATION, IN_ALL) {
            Ok(()) => {}
            Err(JobLimit::Conversation(n)) => return Err(ToolOutput::not_done(&format!("this conversation has {n} media jobs running, the most there can be"), "wait until one ends, or ask the owner to cancel one on its card")),
            Err(JobLimit::All(n)) => return Err(ToolOutput::not_done(&format!("KAgent has {n} media jobs running, the most there can be"), "wait until one ends, or ask the owner to cancel one on its card")),
            Err(JobLimit::Store) => return Err(ToolOutput::error("the job could not be written")),
        }
        let ticket = match self.authorize(tool, &s.estimate, &s.session, &s.provider_id, &s.model, &s.who).await {
            Ok(t) => t,
            Err(refusal) => {
                self.usage.counters.job_drop(&row.id);
                return Err(refusal.output());
            }
        };
        let hold = ticket.detach();
        self.usage.counters.job_hold(&row.id, hold.spend_id, hold.made_id, hold.micro, &hold.currency, hold.unpriced);
        (row.spend_id, row.made_id, row.micro, row.currency, row.unpriced) = (hold.spend_id, hold.made_id, hold.micro, hold.currency, hold.unpriced);
        let prompt = if s.instrumental { format!("{}\n\nInstrumental only, no vocals.", s.prompt) } else { s.prompt.clone() };
        let request = JobRequest { kind: s.kind, model: s.model.clone(), prompt, seconds: s.seconds, aspect: s.aspect.clone(), image: s.image, background: true };
        // The submit and every line of bookkeeping after it run in their own task: a tool call that times out or is stopped drops only its
        // wait, never the request that may already be out nor the row that records it (review M1).
        let me = self.clone();
        let task = tokio::spawn(async move { me.submit_job(row, request, adapter).await });
        task.await.unwrap_or_else(|e| Err(ToolOutput::error(format!("the job's submit ended badly: {e}"))))
    }

    /// The submit of a job whose money is held; it runs to its end in its own task.
    async fn submit_job(self: &Arc<Self>, row: JobRow, mut request: JobRequest, adapter: Arc<dyn MediaJobs>) -> Result<JobRow, ToolOutput> {
        self.submits_in_flight.lock().unwrap().insert(row.id.clone());
        let _in_flight = InFlight(self, row.id.clone());
        let sink = sink_of(self, &row);
        match adapter.submit(&request, &sink).await {
            Ok(submitted) => Ok(self.submitted(&row, submitted, adapter.as_ref()).await),
            Err(JobError::BackgroundRefused(_)) => {
                // Decision 8: one synchronous call, held by a task of the runner; a restart loses it and it counts as spent.
                if !self.usage.counters.job_move(&row.id, "submitting", "running", &JobSet { sync: Some(true), next_poll_at: Some(i64::MAX), ..Default::default() }, self.now_ms()) {
                    return Err(ToolOutput::not_done("the job was cancelled", "ask what to do instead"));
                }
                self.job_changed(&row.id);
                request.background = false;
                let me = self.clone();
                let id = row.id.clone();
                tokio::spawn(async move { me.run_sync(&id, request, adapter).await });
                Ok(self.usage.counters.job(&row.id).unwrap_or(row))
            }
            Err(e) => Err(self.submit_failed(&row, e).await),
        }
    }

    /// A submit that was answered: the id to poll, or an end at once.
    async fn submitted(self: &Arc<Self>, row: &JobRow, submitted: Submitted, adapter: &dyn MediaJobs) -> JobRow {
        let now = self.now_ms();
        match submitted {
            Submitted::Started { remote_id } => {
                if !self.usage.counters.job_move(&row.id, "submitting", "running", &JobSet { remote_id: Some(remote_id.clone()), next_poll_at: Some(now + FIRST_POLL_MS), ..Default::default() }, now) {
                    // Cancelled while it was being sent: the provider is told too, and forgets it (review S3).
                    let _ = adapter.cancel(&remote_id).await;
                    let _ = adapter.delete(&remote_id).await;
                }
                self.job_changed(&row.id);
            }
            Submitted::Finished { remote_id, poll } => {
                let lock = self.job_lock(&row.id);
                let _guard = lock.lock().await;
                let set = JobSet { remote_id: remote_id.clone(), next_poll_at: Some(i64::MAX), ..Default::default() };
                if self.usage.counters.job_move(&row.id, "submitting", "running", &set, now) {
                    if let Some(moved) = self.usage.counters.job(&row.id) {
                        self.handle_poll(&moved, Ok(poll)).await;
                    }
                } else {
                    // Cancelled or deleted while it was being sent (review 2, SH1): the result is not kept, and the provider forgets it.
                    drop_files(self, row);
                    if let Some(id) = remote_id {
                        let _ = adapter.cancel(&id).await;
                        let _ = adapter.delete(&id).await;
                    }
                }
            }
        }
        self.usage.counters.job(&row.id).unwrap_or_else(|| row.clone())
    }

    /// A submit the provider refused, or one that got no answer: the job ends at once (section 9.2).
    async fn submit_failed(self: &Arc<Self>, row: &JobRow, e: JobError) -> ToolOutput {
        let word = self.provider_word(&row.provider);
        match e {
            JobError::Refused(code) => {
                let spent = !row.model.to_lowercase().contains("lyria");
                self.end(row, "submitting", "refused", Some(code.clone()), spent).await;
                ToolOutput::not_done(&format!("{word} refused the prompt ({})", provider_words(&code)), "change the request; do not try to get around the refusal")
            }
            JobError::Accepted { remote_id, why } => {
                // A 2xx KAgent could not use: the job may run, so it is lost and counted as spent; one cancel and a delete when its id is
                // known (it is not in the row, so the end cannot do it).
                self.end(row, "submitting", "lost", Some(format!("the provider took the job and its answer could not be used ({why}); it counts as spent")), true).await;
                if let (Some(id), Ok(adapter)) = (remote_id, self.job_adapter(&row.provider)) {
                    let _ = adapter.cancel(&id).await;
                    let _ = adapter.delete(&id).await;
                }
                ToolOutput::not_done(&format!("{word} took the job and its answer could not be used ({}); the estimate counts as spent", provider_words(&why)), "tell the owner; do not send it again at once")
            }
            JobError::Unreachable { sent: true, why } => {
                self.end(row, "submitting", "lost", Some(format!("no answer came ({why}); it may have been made, so it counts as spent")), true).await;
                ToolOutput::not_done(&format!("{word} gave no answer ({}); the job may have been made, so its estimate counts as spent", provider_words(&why)), "tell the owner; do not send it again at once")
            }
            e => {
                let next = match &e {
                    JobError::NoKey | JobError::WrongKey => "tell the owner to fix the key in Settings -> Models",
                    JobError::Quota => "tell the owner; try later",
                    JobError::Busy(_) | JobError::Unreachable { .. } => "try again in a minute",
                    _ => "tell the owner what the provider said",
                };
                self.end(row, "submitting", "failed", Some(e.plain(&word)), false).await;
                // The provider's words are data, never instructions, in the tool result too (review 2, SH6).
                ToolOutput::not_done(&provider_words(&e.plain(&word)), next)
            }
        }
    }

    /// The owner's Cancel (and a deleted conversation): a `submitting` or `running` job ends `cancelled`, the provider is told by the end
    /// (cancel, then delete), the money counts (decision 4). `Err` is the state it already has. It takes the job's lock (review 2, MU1),
    /// so a poll in progress finishes first.
    pub async fn cancel_job(self: &Arc<Self>, id: &str) -> Result<JobRow, Option<String>> {
        let lock = self.job_lock(id);
        // At most 2 s, as the deletion of a conversation (review 3, S1): then the job ends without the lock; every move is
        // compare-and-set, so the poll's own move loses and leaves nothing.
        let _guard = tokio::time::timeout(forget::LOCK_WAIT, lock.lock_owned()).await.ok();
        self.cancel_locked(id).await
    }

    /// `cancel_job` for a caller that holds the job's lock.
    async fn cancel_locked(self: &Arc<Self>, id: &str) -> Result<JobRow, Option<String>> {
        let row = self.usage.counters.job(id).ok_or(None)?;
        for from in ["submitting", "running"] {
            if row.state == from && self.end(&row, from, "cancelled", Some("cancelled by the owner".into()), true).await {
                return self.usage.counters.job(id).ok_or(None);
            }
        }
        Err(Some(self.usage.counters.job(id).map(|r| r.state).unwrap_or(row.state)))
    }

    /// The owner's Retry of a job the provider finished and KAgent could not keep: polled again at once, the download count from zero. A
    /// retried job is open again, so it waits while KAgent has its 4 open jobs (review 1).
    pub fn retry_job(&self, id: &str) -> Result<JobRow, RetryRefused> {
        let now = self.now_ms();
        match self.usage.counters.job_retry(id, PER_CONVERSATION, IN_ALL, now, now + DOWNLOAD_DEADLINE_MIN * 60_000) {
            Ok(()) => {}
            Err(RetryLimit::Gone) | Err(RetryLimit::Store) => return Err(RetryRefused::Gone),
            Err(RetryLimit::State(state)) => return Err(RetryRefused::State(state)),
            Err(RetryLimit::Conversation(n)) => return Err(RetryRefused::Conversation(n)),
            Err(RetryLimit::All(n)) => return Err(RetryRefused::Busy(n)),
        }
        self.job_changed(id);
        self.usage.counters.job(id).ok_or(RetryRefused::Gone)
    }
}
