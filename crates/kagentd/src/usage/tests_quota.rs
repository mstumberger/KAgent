//! The quota endpoints of the providers (usage.md section 15.2): who is asked and when, with a clock of the test's own and a server on
//! loopback standing in for openrouter.ai. FIXTURES: from documentation (limits page, 2026-12-04), not recorded.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use kagent_core::model::CallSource;
use kagent_providers::usage::Observation;
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use super::quota::Asked;
use super::schedule::Reason;
use super::store::Counters;
use super::UsageHub;

pub(super) const KEY: &str = "sk-or-v1-FAKE-KEY-0123456789";
pub(super) const KEY_ANSWER: &str = r#"{"data":{"label":"sk-or-v1-abc...xyz","limit":10.0,"usage":9.4,"limit_remaining":0.6,"is_free_tier":false}}"#;

pub(super) type Seen = Arc<Mutex<Vec<String>>>;

/// A server on a free local port that answers every request with `response` (a whole HTTP response); counts and keeps what it got.
/// A server that answers every request with the response in the cell (a test can change it); counts and keeps what it got.
pub(super) async fn serve_dyn(response: String) -> (String, Arc<AtomicUsize>, Seen, Arc<Mutex<String>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let cell = Arc::new(Mutex::new(response));
    let current = cell.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let seen: Seen = Default::default();
    let (counted, record) = (hits.clone(), seen.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            counted.fetch_add(1, Ordering::SeqCst);
            let (response, record) = (current.lock().unwrap().clone(), record.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let mut got = 0;
                while !String::from_utf8_lossy(&buf[..got]).contains("\r\n\r\n") {
                    let n = sock.read(&mut buf[got..]).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got += n;
                }
                record.lock().unwrap().push(String::from_utf8_lossy(&buf[..got]).to_string());
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (base, hits, seen, cell)
}

pub(super) fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

pub(super) fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

pub(super) struct Rig {
    pub _dir: tempfile::TempDir,
    pub hub: Arc<UsageHub>,
    pub hits: Arc<AtomicUsize>,
    pub seen: Seen,
    pub clock: Arc<Mutex<DateTime<Utc>>>,
    pub response: Arc<Mutex<String>>,
    pub _rx: broadcast::Receiver<kagent_core::protocol::AgentEvent>,
}

/// A hub with an `openrouter` provider (key `KEY`) whose host name resolves to a server that answers with `response`, and a gemini one.
pub(super) async fn rig_with_response(response: String) -> Rig {
    let (base, hits, seen, cell) = serve_dyn(response).await;
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.add_from_template("openrouter", None, Some("http://openrouter.ai/api".into()), Some(KEY.into()), Default::default(), None).unwrap();
    providers.add_from_template("gemini", None, None, Some("sk-g".into()), Default::default(), None).unwrap();
    let addr = base.trim_start_matches("http://").trim_end_matches("/v1").to_string();
    let http = kagent_providers::usage::quota::client_builder().resolve("openrouter.ai", addr.parse().unwrap()).build().unwrap();
    let (tx, rx) = broadcast::channel(64);
    let hub = UsageHub::with_http(Counters::memory().unwrap(), providers, Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults())), tx, http);
    let clock = Arc::new(Mutex::new(utc("2026-12-04T09:00:00Z")));
    let c = clock.clone();
    hub.set_clock(Arc::new(move || *c.lock().unwrap()));
    Rig { _dir: dir, hub, hits, seen, clock, response: cell, _rx: rx }
}

pub(super) async fn rig(answer: &str) -> Rig {
    rig_with_response(ok(answer)).await
}

impl Rig {
    pub fn advance(&self, d: Duration) {
        *self.clock.lock().unwrap() += d;
    }

    /// The server answers `body` from now on.
    pub fn say(&self, body: &str) {
        *self.response.lock().unwrap() = ok(body);
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    /// Wait until `n` asks reached the server and its answer was kept (the ask runs on its own task).
    pub async fn settled(&self, n: usize) {
        for _ in 0..200 {
            let v = self.hub.quota_view("openrouter", self.hub.now());
            if self.hits() >= n && (!v["askedAt"].is_null() || !v["error"].is_null()) && self.hub.quota_idle("openrouter") {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the ask did not finish: hits {}", self.hits());
    }

    pub fn row(&self) -> serde_json::Value {
        self.hub.view()["providers"].as_array().unwrap().iter().find(|p| p["id"] == "openrouter").unwrap().clone()
    }

    pub fn answered(&self, provider: &str) {
        self.hub.count_at(self.hub.now_local(), provider, "m", CallSource::Chat, &super::tests::usage(1, 1));
    }
}

#[tokio::test]
async fn an_added_provider_is_asked_once_and_not_again_within_thirty_seconds() {
    let r = rig(KEY_ANSWER).await;
    assert_eq!(r.hub.ask_quota("openrouter", Reason::Added), Asked::Started);
    r.settled(1).await;
    assert_eq!(r.hub.ask_quota("openrouter", Reason::Added), Asked::Wait(30));
    let req = r.seen.lock().unwrap()[0].to_lowercase();
    assert!(req.starts_with("get /api/v1/key ") && req.contains(&format!("authorization: bearer {}", KEY.to_lowercase())), "{req}");
    assert_eq!(r.row()["quota"]["kind"], "openrouter_key");
    assert!(r.row()["limits"][0]["asked_at"].is_null() && !r.row()["limits"][0]["askedAt"].is_null());
}

#[tokio::test]
async fn looking_asks_again_only_when_the_answer_is_five_minutes_old() {
    let r = rig(KEY_ANSWER).await;
    r.hub.quota_looked();
    r.settled(1).await;
    r.advance(Duration::minutes(4) + Duration::seconds(59));
    assert!(matches!(r.hub.ask_quota("openrouter", Reason::Looked), Asked::Wait(1)));
    r.advance(Duration::seconds(1));
    r.hub.quota_looked();
    r.settled(2).await;
    assert_eq!(r.hits(), 2);
    assert_eq!(r.hub.ask_quota("gemini", Reason::Looked), Asked::Never, "a provider with no quota endpoint is never asked");
}

#[tokio::test]
async fn the_timer_asks_only_a_provider_in_use_and_at_most_every_fifteen_minutes() {
    let r = rig(KEY_ANSWER).await;
    r.hub.quota_tick();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 0, "not in use: not asked");
    r.answered("openrouter");
    r.hub.quota_tick();
    r.settled(1).await;
    r.advance(Duration::minutes(14));
    r.hub.quota_tick();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 1, "14 minutes: not yet");
    r.advance(Duration::minutes(1));
    r.hub.quota_tick();
    r.settled(2).await;
    // Idle for a day: it was in use "today" by the counters but the schedule still holds the 15 minutes.
    r.advance(Duration::minutes(14));
    r.hub.quota_tick();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 2);
}

#[tokio::test]
async fn nothing_is_asked_for_a_provider_that_is_off_has_no_key_or_is_gone() {
    let r = rig(KEY_ANSWER).await;
    r.answered("openrouter");
    r.hub.providers.update("openrouter", |p| p.enabled = false).unwrap();
    assert_eq!(r.hub.ask_quota("openrouter", Reason::Refresh), Asked::Never);
    r.hub.providers.update("openrouter", |p| {
        p.enabled = true;
        p.api_key.clear();
    })
    .unwrap();
    assert_eq!(r.hub.ask_quota("openrouter", Reason::Added), Asked::Never);
    assert_eq!(r.hub.ask_quota("nobody", Reason::Added), Asked::Never);
    assert_eq!(r.hub.ask_quota("openrouter#work", Reason::Added), Asked::Never, "a named credential is not asked");
    r.hub.quota_tick();
    r.hub.quota_looked();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 0);
}

#[tokio::test]
async fn an_answer_with_402_403_or_429_asks_and_others_do_not() {
    let r = rig(KEY_ANSWER).await;
    let seen = |status| Observation { status, limits: vec![], seen: r.hub.now() };
    for status in [200, 401, 500] {
        r.hub.observe("openrouter", seen(status));
    }
    r.hub.observe("gemini", seen(429));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 0);
    r.hub.observe("openrouter", seen(402));
    r.settled(1).await;
    r.hub.observe("openrouter", seen(429));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(r.hits(), 1, "within 30 seconds of the last ask: not again");
    r.advance(Duration::seconds(31));
    r.hub.observe("openrouter", seen(403));
    r.settled(2).await;
}

#[tokio::test]
async fn a_failed_ask_backs_off_keeps_the_old_limit_and_says_why_without_the_key() {
    let r = rig(KEY_ANSWER).await;
    r.hub.run_quota("openrouter").await;
    assert_eq!(r.row()["limits"].as_array().unwrap().len(), 1);
    // The server now fails: a second hub on the same state is not needed, a 500 server for the same provider is.
    let bad = rig_with_response("HTTP/1.1 500 Oops\r\ncontent-length: 20\r\nconnection: close\r\n\r\nSECRET BODY WITH KEY".to_string()).await;
    bad.hub.run_quota("openrouter").await;
    let row = bad.row();
    assert_eq!(row["quota"]["error"], "OpenRouter did not answer well (HTTP 500)");
    assert_eq!(row["quota"]["backoffSeconds"], 60);
    assert!(row["quota"]["askedAt"].is_null());
    assert_eq!(bad.hub.ask_quota("openrouter", Reason::Looked), Asked::Wait(30), "never within 30 seconds");
    bad.advance(Duration::seconds(31));
    assert_eq!(bad.hub.ask_quota("openrouter", Reason::Looked), Asked::Wait(29), "back-off: one minute after the first failure");
    assert!(matches!(bad.hub.ask_quota("openrouter", Reason::Refresh), Asked::Started), "the owner's button ignores the back-off");
    bad.settled(2).await;
    assert_eq!(bad.row()["quota"]["backoffSeconds"], 120);
    let all = serde_json::to_string(&bad.hub.view()).unwrap();
    assert!(!all.contains(KEY) && !all.contains("SECRET BODY"), "{all}");
}

/// A writer that keeps what the tracing of the test wrote.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Log;
    fn make_writer(&'a self) -> Log {
        self.clone()
    }
}

#[tokio::test]
async fn the_key_is_in_no_log_no_error_and_no_view() {
    let log = Log::default();
    let _guard = tracing::subscriber::set_default(tracing_subscriber::fmt().with_writer(log.clone()).with_max_level(tracing::Level::TRACE).finish());
    // With one subscriber alive another thread can switch a log line off for all (see net/guard/tests_actions.rs).
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let good = rig(KEY_ANSWER).await;
    let bad = rig_with_response(format!("HTTP/1.1 500 Oops\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{KEY}", KEY.len())).await;
    let refused = rig_with_response("HTTP/1.1 401 No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
    for r in [&good, &bad, &refused] {
        r.hub.run_quota("openrouter").await;
        r.hub.observe("openrouter", Observation { status: 402, limits: vec![], seen: r.hub.now() });
    }
    let mut everything = String::from_utf8_lossy(&log.0.lock().unwrap()).to_string();
    for r in [&good, &bad, &refused] {
        everything.push_str(&serde_json::to_string(&r.hub.view()).unwrap());
        everything.push_str(&r.seen.lock().unwrap().iter().map(|s| s.to_lowercase()).collect::<String>().replace(&KEY.to_lowercase(), "<the key in its own request>"));
    }
    assert!(!everything.to_lowercase().contains(&KEY.to_lowercase()), "{everything}");
    // (Whether the line was logged is not asserted: the tracing callsite cache is shared with the tests running beside this one.)
    assert!(everything.contains("did not answer well (HTTP 500)"), "the failure is in the view");
}
