//! The contract tests (time-tracker.md section 12.8): ONE set, run over every backend through the fake Jira: REST in both shapes, MCP and
//! acli. Fixtures are "from documentation, not recorded".

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{NaiveDate, NaiveDateTime};

use super::acli::Acli;
use super::fake::{Fault, Model, Shared};
use super::fake_fronts::{FakeAcli, FakeMcp};
use super::fake_http::{self, Server};
use super::mcp::McpJira;
use super::rest::Rest;
use super::shape::Kind;
use super::time::Zone;
use super::{Backend, Clock, JiraError, NewWorklog, Reader};

pub const EMAIL: &str = "me@example.test";
pub const TOKEN: &str = "tok-SECRET-12345";

/// Records the waits it is asked for and returns at once.
#[derive(Default)]
pub struct TestClock(pub Mutex<Vec<u64>>);

#[async_trait]
impl Clock for TestClock {
    async fn sleep(&self, d: std::time::Duration) {
        self.0.lock().unwrap().push(d.as_secs());
    }
}

/// A zone with the changes of daylight saving of central Europe in 2026 (01:00 UTC on 29 March and on 25 October).
pub struct Steps;

impl Zone for Steps {
    fn offset_at(&self, utc: i64) -> i32 {
        let t = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap().and_utc().timestamp();
        if (t("2026-03-29 01:00")..t("2026-10-25 01:00")).contains(&utc) { 7200 } else { 3600 }
    }
}

pub fn eu() -> Arc<dyn Zone> {
    Arc::new(Steps)
}

/// A local wall time as an instant.
pub fn at(zone: &Arc<dyn Zone>, text: &str) -> i64 {
    zone.local_to_utc(NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap())
}

pub fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

pub struct Rig {
    pub name: &'static str,
    pub reader: Reader,
    pub backend: Arc<dyn Backend>,
    pub m: Shared,
    pub clock: Arc<TestClock>,
    pub zone: Arc<dyn Zone>,
    pub rest: bool,
    pub _server: Option<Server>,
}

/// One rig per backend, each with its own model (issues KA-1 "First" and KA-2 "Second").
pub async fn rigs(zone: Arc<dyn Zone>, page: usize) -> Vec<Rig> {
    let mut out = Vec::new();
    for name in ["rest-cloud", "rest-server", "mcp", "acli"] {
        let m = Model::shared(zone.clone(), page);
        {
            let mut g = m.lock().unwrap();
            g.add_issue("KA-1", "First");
            g.add_issue("KA-2", "Second");
        }
        let clock = Arc::new(TestClock::default());
        let (backend, server): (Arc<dyn Backend>, Option<Server>) = match name {
            "mcp" => (Arc::new(McpJira::new(Arc::new(FakeMcp(m.clone())), clock.clone(), zone.clone())), None),
            "acli" => (Arc::new(Acli::new(Arc::new(FakeAcli(m.clone())), clock.clone(), zone.clone())), None),
            _ => {
                let srv = fake_http::start(m.clone(), EMAIL, TOKEN).await;
                let kind = if name == "rest-cloud" { Kind::Cloud } else { Kind::Server };
                let url = reqwest::Url::parse(&srv.base).unwrap();
                (Arc::new(Rest::new(kind, url, EMAIL, TOKEN, clock.clone(), zone.clone()).unwrap()), Some(srv))
            }
        };
        out.push(Rig { name, reader: Reader::new(backend.clone(), zone.clone()), backend, m, clock, zone: zone.clone(), rest: name.starts_with("rest"), _server: server });
    }
    out
}

fn w(rig: &Rig, text: &str, seconds: i64, comment: &str) -> NewWorklog {
    NewWorklog { start: at(&rig.zone, text), seconds, comment: comment.into() }
}

#[tokio::test]
async fn whoami_says_who_the_credential_is() {
    for r in rigs(eu(), 100).await {
        let me = r.reader.whoami().await.unwrap_or_else(|e| panic!("{}: {e}", r.name));
        assert_eq!((me.name.as_str(), me.email.as_str()), ("Me Tester", "me@example.test"), "{}", r.name);
        assert!(!me.id.is_empty(), "{}", r.name);
    }
}

#[tokio::test]
async fn an_issue_is_read_and_a_missing_one_is_not_found() {
    for r in rigs(eu(), 100).await {
        let i = r.reader.issue("ka-1").await.unwrap_or_else(|e| panic!("{}: {e}", r.name));
        assert_eq!((i.key.as_str(), i.title.as_str(), i.status.as_str()), ("KA-1", "First", "In Progress"), "{}", r.name);
        assert_eq!(r.reader.issue("KA-99").await, Err(JiraError::NotFound), "{}", r.name);
        assert!(matches!(r.reader.issue("../etc").await, Err(JiraError::Invalid(_))), "{}: a key is checked before it goes into a path", r.name);
    }
}

#[tokio::test]
async fn search_follows_every_page_and_matches_the_text() {
    for r in rigs(eu(), 2).await {
        {
            let mut m = r.m.lock().unwrap();
            for n in 3..=7 {
                m.add_issue(&format!("KA-{n}"), &format!("Task number {n}"));
            }
            for i in m.issues.iter_mut() {
                i.assigned_me = true;
            }
        }
        let all = r.reader.search_mine("", 50).await.unwrap_or_else(|e| panic!("{}: {e}", r.name));
        assert_eq!(all.len(), 7, "{}: three pages of two and one more", r.name);
        assert_eq!(all[0].key, "KA-7", "{}: newest first", r.name);
        let some = r.reader.search_mine("number", 50).await.unwrap();
        assert_eq!(some.len(), 5, "{}", r.name);
        assert_eq!(r.reader.search_mine("", 3).await.unwrap().len(), 3, "{}: the limit", r.name);
        assert_eq!(r.reader.search_mine("ka-2", 50).await.unwrap().iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["KA-2"], "{}: a key finds its issue", r.name);
    }
}

#[tokio::test]
async fn the_worklogs_of_a_day_and_a_month_follow_pages_and_are_only_mine() {
    for r in rigs(eu(), 2).await {
        {
            let z = r.zone.clone();
            let mut m = r.m.lock().unwrap();
            for h in 8..13 {
                m.log("KA-1", true, at(&z, &format!("2026-11-27 {h:02}:00")), 1800, &format!("part {h}"));
            }
            m.log("KA-1", false, at(&z, "2026-11-27 09:00"), 3600, "someone else");
            m.log("KA-2", true, at(&z, "2026-11-26 10:00"), 900, "the day before");
            m.log("KA-2", true, at(&z, "2026-12-01 10:00"), 900, "next month");
        }
        let d = r.reader.worklogs_day(day("2026-11-27")).await.unwrap_or_else(|e| panic!("{}: {e}", r.name));
        assert_eq!(d.len(), 5, "{}: five of mine over three pages", r.name);
        assert!(d.iter().all(|x| x.issue == "KA-1" && x.title == "First" && x.seconds == 1800), "{}", r.name);
        assert!(d.windows(2).all(|p| p[0].start < p[1].start), "{}: by start", r.name);
        assert_eq!(d[0].comment, "part 8", "{}", r.name);
        let month = r.reader.worklogs_month(2026, 11).await.unwrap();
        assert_eq!(month.len(), 6, "{}: the day before is in the month, the next month is not", r.name);
        assert_eq!(r.reader.worklogs_month(2026, 12).await.unwrap().len(), 1, "{}", r.name);
        assert!(r.reader.worklogs_day(day("2026-11-20")).await.unwrap().is_empty(), "{}", r.name);
    }
}

#[tokio::test]
async fn writes_round_trip_in_the_model_with_the_offset_of_that_instant() {
    for r in rigs(eu(), 100).await {
        let winter = r.backend.add_worklog("KA-1", &w(&r, "2026-03-28 12:00", 3600, "winter")).await.unwrap_or_else(|e| panic!("{}: {e}", r.name));
        let summer = r.backend.add_worklog("KA-1", &w(&r, "2026-03-30 12:00", 5400, "line one\nline two")).await.unwrap();
        assert_eq!(summer.seconds, 5400, "{}", r.name);
        assert_eq!(summer.comment, "line one\nline two", "{}", r.name);
        {
            let m = r.m.lock().unwrap();
            let sent: Vec<&str> = m.worklogs.iter().map(|x| x.sent.as_str()).collect();
            assert_eq!(sent, ["2026-03-28T12:00:00.000+0100", "2026-03-30T12:00:00.000+0200"], "{}: the offset in force at that instant, never local time labelled UTC", r.name);
        }
        let upd = r.backend.update_worklog("KA-1", &winter.id, &w(&r, "2026-03-28 13:00", 900, "edited")).await.unwrap();
        assert_eq!((upd.seconds, upd.comment.as_str()), (900, "edited"), "{}", r.name);
        assert_eq!(r.reader.worklogs_day(day("2026-03-28")).await.unwrap().len(), 1, "{}", r.name);
        r.backend.delete_worklog("KA-1", &winter.id).await.unwrap();
        assert!(r.reader.worklogs_day(day("2026-03-28")).await.unwrap().is_empty(), "{}", r.name);
        assert_eq!(r.backend.delete_worklog("KA-1", &winter.id).await, Err(JiraError::NotFound), "{}", r.name);
        assert_eq!(r.backend.add_worklog("KA-99", &w(&r, "2026-03-28 12:00", 60, "")).await, Err(JiraError::NotFound), "{}", r.name);
        assert!(matches!(r.backend.delete_worklog("KA-1", "1; drop").await, Err(JiraError::Invalid(_))), "{}", r.name);
    }
}

#[tokio::test]
async fn each_failure_has_its_state_and_its_words() {
    let cases: [Case; 4] = [
        (Fault::Unauthorized, |e| *e == JiraError::Refused, "the credential was refused"),
        (Fault::Forbidden, |e| *e == JiraError::Forbidden, "Jira says this account may not do that"),
        (Fault::Server, |e| *e == JiraError::Server(503), "Jira failed (503)"),
        (Fault::Malformed, |e| matches!(e, JiraError::Malformed(_)), "cannot read"),
    ];
    for (fault, is, words) in cases {
        for r in rigs(eu(), 100).await {
            r.m.lock().unwrap().fault = Some(fault.clone());
            for e in [r.reader.whoami().await.unwrap_err(), r.reader.issue("KA-1").await.unwrap_err(), r.reader.worklogs_day(day("2026-11-27")).await.unwrap_err()] {
                assert!(is(&e), "{} {fault:?}: {e:?}", r.name);
                assert!(e.to_string().contains(words), "{} {fault:?}: {e}", r.name);
            }
            assert!(r.clock.0.lock().unwrap().is_empty(), "{}: nothing but a 429 is waited for", r.name);
        }
    }
}

#[tokio::test]
async fn a_429_is_waited_for_with_the_injected_clock_and_retried_twice_at_most() {
    for r in rigs(eu(), 100).await {
        r.m.lock().unwrap().fault = Some(Fault::RateLimit { after: 7, times: 2 });
        assert!(r.reader.whoami().await.is_ok(), "{}", r.name);
        assert_eq!(*r.clock.0.lock().unwrap(), [7, 7], "{}: Retry-After honoured, twice", r.name);
    }
    for r in rigs(eu(), 100).await {
        r.m.lock().unwrap().fault = Some(Fault::RateLimit { after: 7, times: 3 });
        assert_eq!(r.reader.whoami().await, Err(JiraError::RateLimited { retry_after: 7 }), "{}", r.name);
        assert_eq!(r.clock.0.lock().unwrap().len(), 2, "{}: two waits, then the error", r.name);
    }
    for r in rigs(eu(), 100).await {
        r.m.lock().unwrap().fault = Some(Fault::RateLimit { after: 300, times: 1 });
        assert_eq!(r.reader.whoami().await, Err(JiraError::RateLimited { retry_after: 300 }), "{}: an ask for 5 minutes is not waited for", r.name);
        assert!(r.clock.0.lock().unwrap().is_empty(), "{}", r.name);
    }
}

type Case<'a> = (Fault, fn(&JiraError) -> bool, &'a str);
