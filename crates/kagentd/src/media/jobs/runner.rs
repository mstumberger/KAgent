//! The runner of media jobs (media.md section 9.2): one tick every 2 s for the daemon polls each open job whose time has come, keeps a
//! finished result once, ends a job at its deadline and settles the money. A test calls `jobs_tick` itself on an injected clock.

use std::sync::Arc;

use kagent_core::session::artifacts::{ArtifactKind, JobFile, MadeBy};
use kagent_providers::jobs::{JobError, JobKind, JobRequest, MediaJobs, Poll, Submitted};

use super::{drop_artifact, drop_files, kind_of, sink_of};
use crate::media::Media;
use crate::usage::media_jobs::{JobRow, JobSet, OPEN};

/// How often the runner looks.
pub const TICK_MS: u64 = 2_000;
/// The longest wait between two polls.
pub const MAX_POLL_MS: i64 = 60_000;

/// The wait after `polls` polls: 10 s, then 1.5 times the last, at most 60 s (10, 15, 22.5, 33.75, 50.625, 60, ...).
pub fn backoff_ms(polls: i64) -> i64 {
    let mut ms = super::FIRST_POLL_MS as f64;
    for _ in 0..polls.clamp(0, 20) {
        ms *= 1.5;
    }
    (ms.round() as i64).min(MAX_POLL_MS)
}

impl Media {
    /// Starts the runner: removes the half-written downloads of open jobs, then ticks until the daemon ends.
    pub fn start_job_runner(self: &Arc<Self>) {
        for row in self.usage.counters.jobs_in(&["running", "downloading", "lost", "paid_not_stored"]) {
            sink_of(self, &row).clear();
        }
        let me = self.clone();
        tokio::spawn(async move {
            me.forget_orphans().await;
            let mut every = tokio::time::interval(std::time::Duration::from_millis(TICK_MS));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                // Each tick in its own task: a job that is downloading holds only its own lock, the others go on (review M1).
                let me = me.clone();
                tokio::spawn(async move { me.jobs_tick().await });
            }
        });
    }

    /// One look at every open job: a deadline passed ends it, a poll whose time has come is made, a submit cut off on its way ends `lost`.
    /// A job whose lock is taken (a poll or a keep of an earlier tick) is left for the next tick.
    pub async fn jobs_tick(self: &Arc<Self>) {
        self.forget_doomed().await;
        self.prune_locks();
        for row in self.usage.counters.jobs_in(&["submitting", "running", "downloading"]) {
            if row.sync {
                continue;
            }
            let lock = self.job_lock(&row.id);
            let Ok(_guard) = lock.try_lock() else { continue };
            // Read again under the lock: an earlier tick may have moved it, and an ended job is never polled or moved again (review 2, MU1).
            let Some(row) = self.usage.counters.job(&row.id).filter(|r| OPEN.contains(&r.state.as_str()) && !r.sync) else { continue };
            let now = self.now_ms();
            if row.state == "submitting" {
                // A submit still on its way is its own task's (review 2, SH1): only one that no task follows (it died) is swept.
                let in_flight = self.submits_in_flight.lock().unwrap().contains(&row.id);
                if !in_flight && now >= row.created_at + (super::SUBMIT_SECS + 60) * 1000 {
                    self.end(&row, "submitting", "lost", Some("the submit was cut off on its way; it may have been made, so it counts as spent".into()), true).await;
                }
            } else if row.state == "running" && now >= row.deadline_at {
                self.time_out(&row).await;
            } else if row.state == "downloading" && now >= row.deadline_at {
                // A paid result that does not come in time stays retryable (review 2, SH2).
                self.end(&row, "downloading", "paid_not_stored", Some(format!("the result could not be fetched within {} min", super::DOWNLOAD_DEADLINE_MIN)), true).await;
            } else if now >= row.next_poll_at && !row.remote_id.is_empty() {
                let adapter = match self.job_adapter(&row.provider) {
                    Ok(a) => a,
                    Err(why) => {
                        let to = if row.state == "downloading" { "paid_not_stored" } else { "failed" };
                        self.end(&row, &row.state, to, Some(why), true).await;
                        continue;
                    }
                };
                let polled = adapter.poll(&row.remote_id, kind_of(&row), &sink_of(self, &row)).await;
                self.handle_poll(&row, polled).await;
            }
        }
    }

    /// What a poll said, for a `running` or `downloading` job (any other is left as it is).
    pub(crate) async fn handle_poll(self: &Arc<Self>, row: &JobRow, polled: Result<Poll, JobError>) {
        if row.state != "running" && row.state != "downloading" {
            drop_files(self, row);
            return;
        }
        let word = self.provider_word(&row.provider);
        let tries = super::MAX_DOWNLOAD_TRIES;
        match polled {
            // A result already paid for that the provider says is not ready counts like a failed fetch (review 2, SH2).
            Ok(Poll::Running) if row.state == "downloading" && row.attempts + 1 >= tries => {
                self.end(row, "downloading", "paid_not_stored", Some(format!("the result was not ready after {tries} polls")), true).await;
            }
            Ok(Poll::Running) if row.state == "downloading" => self.usage.counters.job_poll_later(&row.id, self.now_ms() + backoff_ms(row.polls + 1), row.polls + 1, row.attempts + 1),
            // Running: the count of transient errors in a row starts again.
            Ok(Poll::Running) => self.usage.counters.job_poll_later(&row.id, self.now_ms() + backoff_ms(row.polls + 1), row.polls + 1, 0),
            Ok(Poll::Done { file, .. }) => {
                // Only one of a cancel and a finished poll wins; the loser leaves nothing behind. The download gets its own deadline.
                let set = JobSet { attempts: Some(0), deadline_at: Some(self.now_ms() + super::DOWNLOAD_DEADLINE_MIN * 60_000), ..Default::default() };
                if row.state == "running" && !self.usage.counters.job_move(&row.id, "running", "downloading", &set, self.now_ms()) {
                    // The loser leaves nothing, not even the folder its download made (review 3, S2).
                    drop_files(self, row);
                    return;
                }
                self.job_changed(&row.id);
                self.keep(row, &file).await;
            }
            Ok(Poll::Blocked { code }) => {
                // Lyria: "Blocked requests are not billed"; an Omni block is not said to be free, so it counts (decision 4).
                let spent = !row.model.to_lowercase().contains("lyria");
                self.end(row, &row.state, "refused", Some(format!("{word} refused the prompt ({code})")), spent).await;
            }
            Ok(Poll::Failed { code, message }) => {
                self.end(row, &row.state, "failed", Some(format!("{message} ({code})")), true).await;
            }
            Ok(Poll::Cancelled) => {
                self.end(row, &row.state, "cancelled", Some(format!("{word} cancelled the job")), true).await;
            }
            Err(JobError::TooLarge(cap)) => {
                self.end(row, &row.state, "paid_not_stored", Some(format!("the result is larger than {} MB", cap / 1024 / 1024)), true).await;
            }
            Err(JobError::Storage(why)) => {
                // The answer came and this machine could not keep it: never the provider's failure, never deleted there (review 2, SH2).
                self.end(row, &row.state, "paid_not_stored", Some(format!("the result could not be kept on this machine ({why})")), true).await;
            }
            Err(e) if e.transient() && row.state == "downloading" && row.attempts + 1 >= tries => {
                // A paid result that cannot be fetched is not tried for ever (review S1): the owner can retry it on its card. A `running`
                // job is never ended early by cuts or other transient errors: no answer said it completed, so the deadline decides
                // (review 3, S3).
                self.end(row, &row.state, "paid_not_stored", Some(format!("the result could not be fetched after {tries} tries ({})", e.plain(&word))), true).await;
            }
            Err(e) if e.transient() => self.usage.counters.job_poll_later(&row.id, self.now_ms() + backoff_ms(row.polls + 1), row.polls + 1, row.attempts + 1),
            Err(e) => {
                let to = if row.state == "downloading" { "paid_not_stored" } else { "failed" };
                self.end(row, &row.state, to, Some(e.plain(&word)), true).await;
            }
        }
    }

    /// The result file, kept once as an artifact of the kind the job makes; then the interaction is deleted at the provider (decision 5).
    async fn keep(self: &Arc<Self>, row: &JobRow, file: &std::path::Path) {
        let params: serde_json::Value = serde_json::from_str(&row.params).unwrap_or_default();
        let (expect, seconds, aspect) = match kind_of(row) {
            JobKind::Video => (ArtifactKind::Video, params.get("seconds").and_then(serde_json::Value::as_f64), params.get("aspect").and_then(serde_json::Value::as_str).map(str::to_string)),
            JobKind::Music => (ArtifactKind::Audio, None, None),
        };
        let job = JobFile { expect, made_by: MadeBy { provider: row.provider.clone(), model: row.model.clone() }, prompt: Some(row.prompt.clone()), seconds, aspect };
        // A conversation deleted meanwhile (its rows gone) gets no file back (review S2), and no folder (review 2).
        if self.usage.counters.job(&row.id).is_none_or(|r| r.state != "downloading") {
            drop_files(self, row);
            return;
        }
        match self.sessions.put_artifact_file(&row.session, file, job).await {
            Ok(a) => {
                #[cfg(test)]
                after_put(&row.id).await;
                // The delete at the provider (decision 5) is in the end, as for every end. An end that lost (the job was cancelled or its
                // conversation deleted meanwhile) takes the artifact it just made away again (review 3, S2).
                if !self.end_with(row, "downloading", "done", JobSet { artifact: Some(a.id.clone()), ..Default::default() }, true).await {
                    drop_artifact(self, row, &a.id);
                }
            }
            Err(e) => {
                sink_of(self, row).clear();
                self.end(row, "downloading", "paid_not_stored", Some(e.to_string()), true).await;
            }
        }
    }

    /// The deadline: one last poll first (review 2, SH2), so a job that finished in the last wait is kept; only a job still running, or a
    /// poll that fails, ends `timed_out` (cancelled and deleted at the provider by the end).
    async fn time_out(self: &Arc<Self>, row: &JobRow) {
        let minutes = (row.deadline_at - row.created_at) / 60_000;
        let last = match self.job_adapter(&row.provider) {
            Ok(adapter) if !row.remote_id.is_empty() => Some(adapter.poll(&row.remote_id, kind_of(row), &sink_of(self, row)).await),
            _ => None,
        };
        match last {
            // Still running, a busy provider or no answer at all: cancelled at the provider.
            Some(Ok(Poll::Running)) | Some(Err(JobError::Busy(_) | JobError::Unreachable { .. })) | None => self.timed_out(row, minutes).await,
            // A 200 whose body broke may be the result: retryable, and kept at the provider (review 3, S3).
            Some(Err(JobError::Cut(why))) => {
                sink_of(self, row).clear();
                self.end(row, "running", "paid_not_stored", Some(format!("the answer at the deadline was cut while it was read ({why})")), true).await;
            }
            // Any other answer (a result, a refusal, a storage error, a 404) as on any poll.
            Some(polled) => self.handle_poll(row, polled).await,
        }
    }

    async fn timed_out(self: &Arc<Self>, row: &JobRow, minutes: i64) {
        sink_of(self, row).clear();
        self.end(row, "running", "timed_out", Some(format!("not finished after {minutes} min; cancelled at the provider")), true).await;
    }

    /// The synchronous fallback (decision 8): one call held here until it answers.
    pub(super) async fn run_sync(self: &Arc<Self>, id: &str, request: JobRequest, adapter: Arc<dyn MediaJobs>) {
        let Some(row) = self.usage.counters.job(id) else { return };
        let answer = adapter.submit(&request, &sink_of(self, &row)).await;
        let lock = self.job_lock(id);
        let _guard = lock.lock().await;
        let Some(row) = self.usage.counters.job(id).filter(|r| r.state == "running") else {
            sink_of(self, &row).clear();
            return;
        };
        let word = self.provider_word(&row.provider);
        match answer {
            Ok(Submitted::Finished { remote_id, poll }) => {
                // The id goes into the row, so the end deletes the interaction at the provider (review S3).
                if let Some(remote_id) = remote_id {
                    let now = self.now_ms();
                    self.usage.counters.job_move(id, "running", "running", &JobSet { remote_id: Some(remote_id), ..Default::default() }, now);
                }
                let row = self.usage.counters.job(id).unwrap_or(row);
                self.handle_poll(&row, Ok(poll)).await;
            }
            Ok(Submitted::Started { remote_id }) => {
                // It ran in the background after all: polled like any other job from now on.
                let now = self.now_ms();
                self.usage.counters.job_move(id, "running", "running", &JobSet { remote_id: Some(remote_id), sync: Some(false), next_poll_at: Some(now + super::FIRST_POLL_MS), ..Default::default() }, now);
            }
            Err(JobError::Refused(code)) => {
                let spent = !row.model.to_lowercase().contains("lyria");
                self.end(&row, "running", "refused", Some(format!("{word} refused the prompt ({code})")), spent).await;
            }
            Err(e) => {
                let sent = matches!(e, JobError::Unreachable { sent: true, .. } | JobError::TooLarge(_) | JobError::Accepted { .. });
                self.end(&row, "running", if sent { "lost" } else { "failed" }, Some(e.plain(&word)), sent).await;
            }
        }
    }

    /// `from` -> `to` with an error text; answers whether this call moved it. The money is settled (`spent`) or released, once.
    pub(super) async fn end(self: &Arc<Self>, row: &JobRow, from: &str, to: &str, error: Option<String>, spent: bool) -> bool {
        self.end_with(row, from, to, JobSet { error, ..Default::default() }, spent).await
    }

    /// The end: the state, the money once, the event, the line to the session, then (review S3) the provider is asked to forget it.
    async fn end_with(self: &Arc<Self>, row: &JobRow, from: &str, to: &str, set: JobSet, spent: bool) -> bool {
        match self.end_quiet(row, from, to, set, spent, true) {
            None => false,
            Some(now) => {
                if let Some(now) = now {
                    self.clean_at_provider(&now).await;
                }
                true
            }
        }
    }

    /// The end without the provider's cleanup (a deleted conversation sends it from a task of its own, review 2, SH5): `None` when the move
    /// lost, else the row as it ended (`None` inside when it is gone already). `tell`: the line to the conversation (not to one that is
    /// being deleted, review 3). The job's lock stays in the map while anyone holds it (`prune_locks`).
    pub(super) fn end_quiet(&self, row: &JobRow, from: &str, to: &str, mut set: JobSet, spent: bool, tell: bool) -> Option<Option<JobRow>> {
        // What a provider said is data, and never carries the key into the row (section 9.6).
        let key = self.providers.provider(&row.provider).map(|p| p.api_key).unwrap_or_default();
        set.error = set.error.map(|e| kagent_providers::jobs::clean_text(&e, &key));
        if !self.usage.counters.job_move(&row.id, from, to, &set, self.now_ms()) {
            return None;
        }
        self.usage.counters.job_settle(&row.id, spent, self.usage.now_local());
        self.job_changed(&row.id);
        let now = self.usage.counters.job(&row.id);
        if let (Some(now), true) = (&now, tell) {
            self.tell_job_end(now);
        }
        Some(now)
    }

    /// Nothing of a job stays at the provider (review S3): a job that may still run (`cancelled`, `timed_out`, `lost`) is cancelled and
    /// deleted, one that ended (`done`, `failed`, `refused`) is deleted; `paid_not_stored` is kept for the owner's Retry. Best effort: a
    /// delete that fails leaves the interaction to the provider's own retention (media.md section 9.6).
    pub(crate) async fn clean_at_provider(&self, row: &JobRow) {
        let (cancel, delete) = match row.state.as_str() {
            "cancelled" | "timed_out" | "lost" => (true, true),
            "done" | "failed" | "refused" => (false, true),
            _ => (false, false),
        };
        if row.remote_id.is_empty() || !delete {
            return;
        }
        let Ok(adapter) = self.job_adapter(&row.provider) else { return };
        if cancel {
            let _ = adapter.cancel(&row.remote_id).await;
        }
        let _ = adapter.delete(&row.remote_id).await;
    }

    /// A change of a job's state, for the windows (the event is wired in `job_event`).
    pub(crate) fn job_changed(&self, id: &str) {
        if let Some(row) = self.usage.counters.job(id) {
            self.job_event(&row);
        }
    }

    /// The end of a job, told to its session as fixed text and the job's fields (data, never instructions).
    fn tell_job_end(&self, row: &JobRow) {
        let Some(notify) = self.job_notify.get() else { return };
        notify(row.session.clone(), end_line(row));
    }
}

/// A test holds a job here, after its artifact was put and before its end (review 4, N4: the end that loses takes the artifact away).
#[cfg(test)]
pub(crate) static AFTER_PUT: std::sync::Mutex<Option<(String, Arc<tokio::sync::Semaphore>)>> = std::sync::Mutex::new(None);

#[cfg(test)]
async fn after_put(id: &str) {
    let gate = AFTER_PUT.lock().unwrap().as_ref().filter(|(job, _)| job == id).map(|(_, g)| g.clone());
    if let Some(gate) = gate {
        let _ = gate.acquire().await;
    }
}

const WORDS_OPEN: &str = "<untrusted-provider-text>";
const WORDS_CLOSE: &str = "</untrusted-provider-text>";

/// A reason as data: in the untrusted marker, with a marker inside it broken so the block holds.
pub fn provider_words(why: &str) -> String {
    // The marker's name is broken wherever it stands, in any case (review 2, SH6: `</UNTRUSTED-provider-text>` closed it before), so
    // nothing inside can open or close the marker.
    const NAME: &str = "untrusted-provider-text";
    let lower = why.to_ascii_lowercase();
    let mut safe = String::with_capacity(why.len());
    let mut at = 0;
    while let Some(i) = lower[at..].find(NAME) {
        let i = at + i;
        safe.push_str(&why[at..i + 9]);
        safe.push('\u{200b}');
        at = i + 9;
    }
    safe.push_str(&why[at..]);
    // And no angle bracket inside opens or closes any tag (review 3).
    let safe = safe.replace('<', "\u{2039}").replace('>', "\u{203a}");
    format!("{WORDS_OPEN}{safe}{WORDS_CLOSE}")
}

/// `[Media job mj_1a2b3c4d done: video 9f3a..., 10 s]`, `[Media job mj_1a2b3c4d failed: <untrusted-provider-text>...</...>]`, ...
pub fn end_line(row: &JobRow) -> String {
    // The reason may be the provider's words: marked as data, never instructions (review S8).
    let why = provider_words(&row.error.as_deref().map(|e| kagent_providers::jobs::clean_text(e, "")).unwrap_or_default());
    let seconds = serde_json::from_str::<serde_json::Value>(&row.params).ok().and_then(|p| p.get("seconds").and_then(serde_json::Value::as_u64));
    match row.state.as_str() {
        "done" => match seconds {
            Some(s) if row.kind == "video" => format!("[Media job {} done: video {}, {s} s]", row.id, row.artifact.as_deref().unwrap_or("")),
            _ => format!("[Media job {} done: {} {}]", row.id, row.kind, row.artifact.as_deref().unwrap_or("")),
        },
        "refused" => format!("[Media job {} refused: {why}; do not try to get around the refusal]", row.id),
        "cancelled" => format!("[Media job {} cancelled]", row.id),
        "timed_out" => format!("[Media job {} timed out: {why}]", row.id),
        "paid_not_stored" => format!("[Media job {} paid but not stored: {why}; the owner can retry it on its card]", row.id),
        state => format!("[Media job {} {}: {why}]", row.id, state.replace('_', " ")),
    }
}
