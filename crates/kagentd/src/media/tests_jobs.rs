//! Media jobs (media.md section 9.2) with a fake job adapter and an injected clock: the money, the states, the runner and a restart of the
//! store and the runner over the same files. No network, no real provider and no real key: the key below is made up.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use kagent_providers::jobs::{JobError, JobKind, JobRequest, MediaJobs, Poll, Sink, Submitted};
use kagent_providers::ProviderStore;
use serde_json::json;

use super::estimate::Estimate;
use super::jobs::runner::backoff_ms;
use super::jobs::JobStart;
use super::*;
use crate::web::guard::Unchecked;
use crate::web::transport::Transport;

pub const KEY: &str = "AIzaFAKE-jobs-key-9876543210";

/// What the fake answers a poll with.
pub enum Next {
    Running,
    /// The result's bytes: written to the sink's part file as a real adapter does.
    Done(Vec<u8>),
    Blocked(&'static str),
    Failed,
    Err(JobError),
}

#[derive(Default)]
pub struct FakeJobs {
    pub calls: Mutex<Vec<String>>,
    pub submits: Mutex<VecDeque<Result<Submitted, JobError>>>,
    pub polls: Mutex<VecDeque<Next>>,
    pub requests: Mutex<Vec<JobRequest>>,
    /// When set, a submit or a poll waits here (after it is noted in `calls`) until the test lets it go.
    pub hold_submit: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub hold_poll: Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl FakeJobs {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    pub fn next(&self, n: Next) {
        self.polls.lock().unwrap().push_back(n);
    }

    pub fn submit_answers(&self, a: Result<Submitted, JobError>) {
        self.submits.lock().unwrap().push_back(a);
    }
}

/// The first bytes of an MP4 video.
pub fn mp4() -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0x18];
    b.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    b.resize(256, 7);
    b
}

fn done_in(sink: &Sink, bytes: &[u8]) -> Poll {
    std::fs::create_dir_all(&sink.dir).unwrap();
    std::fs::write(sink.part(), bytes).unwrap();
    Poll::Done { mime: "video/mp4".into(), file: sink.part(), bytes: bytes.len() as u64 }
}

#[async_trait]
impl MediaJobs for FakeJobs {
    async fn submit(&self, request: &JobRequest, sink: &Sink) -> Result<Submitted, JobError> {
        self.calls.lock().unwrap().push(format!("submit {}", if request.background { "background" } else { "sync" }));
        self.requests.lock().unwrap().push(request.clone());
        let hold = self.hold_submit.lock().unwrap().clone();
        if let Some(h) = hold {
            h.notified().await;
        }
        let next = self.submits.lock().unwrap().pop_front();
        match next {
            Some(Ok(Submitted::Finished { remote_id, poll: Poll::Done { .. } })) => Ok(Submitted::Finished { remote_id, poll: done_in(sink, &mp4()) }),
            Some(a) => a,
            None => Ok(Submitted::Started { remote_id: "r1".into() }),
        }
    }

    async fn poll(&self, remote_id: &str, _kind: JobKind, sink: &Sink) -> Result<Poll, JobError> {
        self.calls.lock().unwrap().push(format!("poll {remote_id}"));
        let hold = self.hold_poll.lock().unwrap().clone();
        if let Some(h) = hold {
            h.notified().await;
        }
        let next = self.polls.lock().unwrap().pop_front();
        match next.unwrap_or(Next::Running) {
            Next::Running => Ok(Poll::Running),
            Next::Done(bytes) => Ok(done_in(sink, &bytes)),
            Next::Blocked(code) => Ok(Poll::Blocked { code: code.into() }),
            Next::Failed => Ok(Poll::Failed { code: "internal".into(), message: "Generation failed.".into() }),
            Next::Err(e) => Err(e),
        }
    }

    async fn cancel(&self, remote_id: &str) -> Result<(), JobError> {
        self.calls.lock().unwrap().push(format!("cancel {remote_id}"));
        Ok(())
    }

    async fn delete(&self, remote_id: &str) -> Result<(), JobError> {
        self.calls.lock().unwrap().push(format!("delete {remote_id}"));
        Ok(())
    }
}

pub struct JRig {
    pub dir: tempfile::TempDir,
    pub media: Arc<Media>,
    pub session: String,
    pub fake: Arc<FakeJobs>,
    pub now: Arc<Mutex<DateTime<Utc>>>,
    pub told: Arc<Mutex<Vec<(String, String)>>>,
}

/// A media service over `dir` (the providers, the settings, `usage.sqlite`, the sessions), on the clock `now`, with `fake` as the adapter.
pub async fn open_over(dir: &Path, fake: Arc<FakeJobs>, now: Arc<Mutex<DateTime<Utc>>>, told: Arc<Mutex<Vec<(String, String)>>>) -> Arc<Media> {
    let providers = Arc::new(ProviderStore::load(dir.join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    if providers.provider("gemini").is_none() {
        providers.add_from_template("gemini", None, None, Some(KEY.into()), Default::default(), None).unwrap();
        providers.update("gemini", |p| p.models.extend(["gemini-omni-1.2-flash", "lyria-4"].map(|id| super::tests::image_row(id, false, None)).map(|mut m| {
            m.capabilities = Default::default();
            m.refresh_roles();
            m
        })))
        .unwrap();
    }
    let mut settings = crate::settings::Settings::defaults();
    settings.extra.insert("videoModel".into(), json!("gemini::gemini-omni-1.2-flash"));
    settings.extra.insert("musicModel".into(), json!("gemini::lyria-4"));
    let settings = Arc::new(RwLock::new(settings));
    let (events, _rx) = tokio::sync::broadcast::channel(64);
    let usage = crate::usage::UsageHub::open(dir, providers.clone(), settings.clone(), events.clone());
    let clock = now.clone();
    usage.set_clock(Arc::new(move || *clock.lock().unwrap()));
    let speech = crate::speech::Speech::new(settings.clone(), usage.clone(), dir.join("config"));
    let sessions = kagent_core::session::SessionStore::new(dir.join("sessions")).unwrap();
    let transport = Transport { egress: Arc::new(Unchecked), user_agent: "test".into(), accept: "*/*".into(), timeout: std::time::Duration::from_secs(5) };
    let media = Media::new(providers, settings, sessions, usage, speech, transport);
    let _ = media.events.set(events);
    let adapter = fake.clone();
    let _ = media.job_adapter.set(Arc::new(move |_, _| Ok(adapter.clone() as Arc<dyn MediaJobs>)));
    let _ = media.job_notify.set(Arc::new(move |session, text| told.lock().unwrap().push((session, text))));
    media
}

pub async fn jrig() -> JRig {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeJobs::default());
    let now = Arc::new(Mutex::new(Utc.with_ymd_and_hms(2026, 12, 19, 10, 0, 0).unwrap()));
    let told = Arc::new(Mutex::new(Vec::new()));
    let media = open_over(dir.path(), fake.clone(), now.clone(), told.clone()).await;
    let session = media.sessions.create("t").await.unwrap().id;
    JRig { dir, media, session, fake, now, told }
}

impl JRig {
    pub fn advance(&self, secs: i64) {
        let mut n = self.now.lock().unwrap();
        *n += chrono::Duration::seconds(secs);
    }

    pub fn video(&self, session: &str) -> JobStart {
        JobStart {
            session: session.into(),
            kind: JobKind::Video,
            provider_id: "gemini".into(),
            model: "gemini-omni-1.2-flash".into(),
            prompt: "a cat on a roof at dusk".into(),
            seconds: Some(10),
            aspect: Some("16:9".into()),
            instrumental: false,
            image: None,
            estimate: Estimate::Priced { micro: 700_000, currency: "USD".into(), note: None },
            who: "gemini-omni-1.2-flash (Google Gemini)".into(),
        }
    }

    pub fn music(&self, session: &str) -> JobStart {
        JobStart { kind: JobKind::Music, model: "lyria-4".into(), prompt: "calm piano".into(), seconds: None, aspect: None, estimate: Estimate::Priced { micro: 100_000, currency: "USD".into(), note: None }, who: "lyria-4".into(), ..self.video(session) }
    }

    pub async fn start(&self) -> crate::usage::media_jobs::JobRow {
        self.media.start_job(self.video(&self.session), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content))
    }

    /// The state of a ledger row, read from the file as it is.
    pub fn spend_state(&self, id: i64) -> Option<String> {
        let c = rusqlite::Connection::open(self.dir.path().join("usage.sqlite")).unwrap();
        c.query_row("SELECT state FROM media_spend WHERE id=?1", [id], |r| r.get(0)).ok()
    }

    pub fn made_count(&self) -> i64 {
        let c = rusqlite::Connection::open(self.dir.path().join("usage.sqlite")).unwrap();
        c.query_row("SELECT COUNT(*) FROM media_made", [], |r| r.get(0)).unwrap()
    }

    pub fn job(&self, id: &str) -> crate::usage::media_jobs::JobRow {
        self.media.usage.counters.job(id).unwrap()
    }
}

#[tokio::test]
async fn a_submit_holds_the_money_and_the_job_runs_under_the_providers_id() {
    let r = jrig().await;
    let row = r.start().await;
    assert_eq!((row.state.as_str(), row.remote_id.as_str(), row.kind.as_str(), row.micro, row.currency.as_str()), ("running", "r1", "video", 700_000, "USD"));
    assert!(row.id.starts_with("mj_") && row.id.len() == 11, "{}", row.id);
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("held"), "held while it runs");
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.micro, 700_000);
    assert_eq!(r.made_count(), 1, "counted like a picture");
    assert_eq!(r.fake.calls(), ["submit background"]);
    let sent = r.fake.requests.lock().unwrap()[0].clone();
    assert_eq!((sent.seconds, sent.aspect.as_deref(), sent.prompt.as_str()), (Some(10), Some("16:9"), "a cat on a roof at dusk"));
}

#[test]
fn the_wait_between_polls_grows_by_half_from_ten_seconds_to_a_minute() {
    let waits: Vec<i64> = (0..8).map(backoff_ms).collect();
    assert_eq!(waits, [10_000, 15_000, 22_500, 33_750, 50_625, 60_000, 60_000, 60_000]);
}

#[tokio::test]
async fn the_runner_polls_on_time_and_a_finished_job_is_kept_once_and_deleted_at_the_provider() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(9);
    r.media.jobs_tick().await;
    assert_eq!(r.fake.calls(), ["submit background"], "not before 10 s");
    r.advance(1);
    r.media.jobs_tick().await;
    assert_eq!(r.fake.calls().last().map(String::as_str), Some("poll r1"));
    assert_eq!(r.job(&row.id).next_poll_at, r.media.now_ms() + 15_000, "then 15 s");
    r.fake.next(Next::Done(mp4()));
    r.advance(15);
    r.media.jobs_tick().await;
    let done = r.job(&row.id);
    assert_eq!(done.state, "done");
    let artifact = done.artifact.clone().unwrap();
    let (bytes, a) = r.media.sessions.artifact_file(&r.session, &artifact).await.unwrap();
    assert_eq!((bytes, a.kind, a.seconds, a.aspect.as_deref()), (mp4(), kagent_core::session::artifacts::ArtifactKind::Video, Some(10.0), Some("16:9")));
    assert_eq!(r.spend_state(done.spend_id.unwrap()).as_deref(), Some("done"));
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.estimated, 700_000, "the estimate stands, marked");
    assert!(r.fake.calls().contains(&"delete r1".to_string()), "decision 5");
    assert_eq!(r.told.lock().unwrap().clone(), [(r.session.clone(), format!("[Media job {} done: video {artifact}, 10 s]", row.id))]);
    // Another tick polls nothing and keeps nothing again.
    let calls = r.fake.calls().len();
    r.advance(120);
    r.media.jobs_tick().await;
    assert_eq!(r.fake.calls().len(), calls);
    let kept = std::fs::read_dir(r.media.sessions.artifacts_dir(&r.session)).unwrap().count();
    assert_eq!(kept, 2, "one file and its description, no part file");
}

#[tokio::test]
async fn a_restart_of_the_store_and_the_runner_goes_on_with_the_job_and_keeps_its_hold() {
    let r = jrig().await;
    let row = r.start().await;
    let dir = r.dir.path().to_path_buf();
    let session = r.session.clone();
    // The daemon stops: the service, its hub and its runner go; the files stay.
    drop(r.media);
    let fake = Arc::new(FakeJobs::default());
    let media = open_over(&dir, fake.clone(), r.now.clone(), r.told.clone()).await;
    let again = media.usage.counters.job(&row.id).unwrap();
    assert_eq!((again.state.as_str(), again.remote_id.as_str()), ("running", "r1"));
    let c = rusqlite::Connection::open(dir.join("usage.sqlite")).unwrap();
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [row.spend_id.unwrap()], |x| x.get(0)).unwrap();
    assert_eq!(state, "held", "the sweep at the open keeps the hold of a live job");
    fake.next(Next::Done(mp4()));
    *r.now.lock().unwrap() += chrono::Duration::seconds(30);
    media.jobs_tick().await;
    let done = media.usage.counters.job(&row.id).unwrap();
    assert_eq!(done.state, "done");
    assert!(media.sessions.artifact_ref(&session, done.artifact.as_deref().unwrap()).await.is_ok());
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [row.spend_id.unwrap()], |x| x.get(0)).unwrap();
    assert_eq!(state, "done");
}

#[tokio::test]
async fn a_job_that_was_being_sent_when_kagent_stopped_is_lost_and_spent_at_the_next_start() {
    let r = jrig().await;
    // A job caught between the hold and the answer of the POST.
    let s = r.video(&r.session);
    let now = r.media.now_ms();
    let row = crate::usage::media_jobs::JobRow {
        id: "mj_0000dead".into(), session: s.session.clone(), kind: "video".into(), provider: "gemini".into(), model: s.model.clone(), remote_id: String::new(),
        state: "submitting".into(), spend_id: None, made_id: None, micro: 0, currency: String::new(), unpriced: false, settled: 0, sync: false, prompt: "x".into(),
        params: "{}".into(), artifact: None, error: None, attempts: 0, polls: 0, next_poll_at: now, created_at: now, deadline_at: now + 1_200_000, updated_at: now,
    };
    r.media.usage.counters.job_open(&row, 2, 4).unwrap();
    let meta = crate::usage::media_spend::SpendMeta { kind: "create_video".into(), session: s.session.clone(), ..Default::default() };
    let spend = r.media.usage.counters.spend_reserve(r.media.usage.now_local(), "USD", 700_000, None, None, None, &meta).unwrap();
    r.media.usage.counters.job_hold(&row.id, Some(spend), None, 700_000, "USD", false);
    let dir = r.dir.path().to_path_buf();
    drop(r.media);
    let media = open_over(&dir, Arc::new(FakeJobs::default()), r.now.clone(), r.told.clone()).await;
    let lost = media.usage.counters.job(&row.id).unwrap();
    assert_eq!((lost.state.as_str(), lost.settled), ("lost", 1));
    assert!(lost.error.unwrap().contains("counts as spent"));
    let c = rusqlite::Connection::open(dir.join("usage.sqlite")).unwrap();
    let state: String = c.query_row("SELECT state FROM media_spend WHERE id=?1", [spend], |x| x.get(0)).unwrap();
    assert_eq!(state, "done", "it may have been sent: spent");
}

#[tokio::test]
async fn a_cancel_and_a_finished_poll_cannot_both_win() {
    // The cancel first: a poll that was on its way when it came keeps nothing.
    let r = jrig().await;
    let row = r.start().await;
    let stale = r.job(&row.id);
    let cancelled = r.media.cancel_job(&row.id).await.unwrap();
    assert_eq!(cancelled.state, "cancelled");
    assert!(r.fake.calls().contains(&"cancel r1".to_string()));
    let sink = super::jobs::sink_of(&r.media, &stale);
    let poll = done_in(&sink, &mp4());
    r.media.handle_poll(&stale, Ok(poll)).await;
    let after = r.job(&row.id);
    assert_eq!((after.state.as_str(), after.artifact.clone()), ("cancelled", None));
    assert!(!sink.part().exists(), "the loser leaves no file");
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"), "a cancel counts (decision 4)");
    // The poll first: the cancel finds it done.
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Done(mp4()));
    r.advance(10);
    r.media.jobs_tick().await;
    assert_eq!(r.media.cancel_job(&row.id).await.unwrap_err(), Some("done".to_string()));
    assert_eq!(r.job(&row.id).state, "done");
}

#[tokio::test]
async fn a_job_past_its_deadline_is_cancelled_at_the_provider_and_counts() {
    let r = jrig().await;
    let row = r.start().await;
    r.advance(20 * 60);
    r.media.jobs_tick().await;
    let t = r.job(&row.id);
    assert_eq!(t.state, "timed_out");
    assert!(r.fake.calls().contains(&"cancel r1".to_string()) && !r.fake.calls().iter().any(|c| c.starts_with("poll")), "{:?}", r.fake.calls());
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"));
    assert!(r.told.lock().unwrap()[0].1.contains("timed out: <untrusted-provider-text>not finished after 20 min"));
    // Music gives up after 10 minutes.
    let m = r.media.start_job(r.music(&r.session), "create_music").await.unwrap_or_else(|o| panic!("{}", o.content));
    assert_eq!(m.deadline_at - m.created_at, 10 * 60_000);
}

#[tokio::test]
async fn a_result_that_cannot_be_kept_is_paid_not_stored_and_retry_keeps_it() {
    let r = jrig().await;
    let row = r.start().await;
    r.fake.next(Next::Done(b"<html>not a video</html>".to_vec()));
    r.advance(10);
    r.media.jobs_tick().await;
    let p = r.job(&row.id);
    assert_eq!(p.state, "paid_not_stored");
    assert!(p.error.as_deref().unwrap().contains("not kept"), "{:?}", p.error);
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"), "the provider finished: the money counts");
    assert!(!r.fake.calls().iter().any(|c| c.starts_with("delete")), "the interaction is kept for a retry");
    assert!(!super::jobs::sink_of(&r.media, &p).part().exists());
    // Retry: polled again at once, kept, and the money is not counted twice.
    assert_eq!(r.media.retry_job(&row.id).unwrap().state, "downloading");
    r.fake.next(Next::Done(mp4()));
    r.media.jobs_tick().await;
    let done = r.job(&row.id);
    assert_eq!(done.state, "done");
    assert_eq!(r.media.usage.counters.spend_totals(r.media.usage.now_local(), "USD").0.micro, 700_000);
    assert_eq!(r.media.retry_job(&row.id).unwrap_err(), Some("done".into()), "only a paid_not_stored job is retried");
}

#[tokio::test]
async fn a_deleted_conversation_cancels_its_jobs_and_takes_their_rows() {
    let r = jrig().await;
    let row = r.start().await;
    let other = r.media.sessions.create("other").await.unwrap().id;
    let kept = r.media.start_job(r.video(&other), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    r.media.forget_session_jobs(&r.session).await;
    assert!(r.media.usage.counters.job(&row.id).is_none());
    assert!(r.fake.calls().contains(&"cancel r1".to_string()));
    assert_eq!(r.spend_state(row.spend_id.unwrap()).as_deref(), Some("done"));
    assert_eq!(r.job(&kept.id).state, "running", "another conversation's job is untouched");
}

#[tokio::test]
async fn at_most_two_open_jobs_in_a_conversation_and_four_in_all() {
    let r = jrig().await;
    r.start().await;
    r.start().await;
    let third = r.media.start_job(r.video(&r.session), "create_video").await.unwrap_err();
    assert!(third.content.contains("this conversation has 2 media jobs running, the most there can be"), "{}", third.content);
    let b = r.media.sessions.create("b").await.unwrap().id;
    r.media.start_job(r.video(&b), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    r.media.start_job(r.video(&b), "create_video").await.unwrap_or_else(|o| panic!("{}", o.content));
    let c = r.media.sessions.create("c").await.unwrap().id;
    let fifth = r.media.start_job(r.video(&c), "create_video").await.unwrap_err();
    assert!(fifth.content.contains("KAgent has 4 media jobs running"), "{}", fifth.content);
    assert_eq!(r.fake.calls().iter().filter(|c| c.starts_with("submit")).count(), 4, "nothing sent for the refused ones");
    assert_eq!(r.made_count(), 4, "and nothing counted");
}

#[test]
fn the_end_lines_are_fixed_text_and_the_jobs_fields() {
    let mut row = crate::usage::media_jobs::JobRow {
        id: "mj_1a2b3c4d".into(), session: "s".into(), kind: "video".into(), provider: "gemini".into(), model: "m".into(), remote_id: String::new(), state: "failed".into(),
        spend_id: None, made_id: None, micro: 0, currency: String::new(), unpriced: false, settled: 0, sync: false, prompt: "p".into(), params: r#"{"seconds":10}"#.into(),
        artifact: None, error: Some("bad\u{7} thing\nhappened".into()), attempts: 0, polls: 0, next_poll_at: 0, created_at: 0, deadline_at: 0, updated_at: 0,
    };
    assert_eq!(super::jobs::runner::end_line(&row), "[Media job mj_1a2b3c4d failed: <untrusted-provider-text>bad thing happened</untrusted-provider-text>]");
    row.state = "cancelled".into();
    assert_eq!(super::jobs::runner::end_line(&row), "[Media job mj_1a2b3c4d cancelled]");
    row.state = "done".into();
    row.kind = "music".into();
    row.artifact = Some("9f3a".into());
    assert_eq!(super::jobs::runner::end_line(&row), "[Media job mj_1a2b3c4d done: music 9f3a]");
}

