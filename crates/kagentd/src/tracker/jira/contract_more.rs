//! More of the contract: days at the edges, and what only the REST backend and the hub can show (redirects, the credential's origin, the
//! choice of a backend).

use std::sync::Arc;

use serde_json::json;

use super::config::JiraSection;
use super::contract::{at, day, eu, rigs, Rig, TestClock, EMAIL, TOKEN};
use super::fake::{Fault, Model};
use super::fake_fronts::FakeMcp;
use super::fake_http;
use super::hub::{Hub, McpDir};
use super::mcp::Call;
use super::rest::Rest;
use super::shape::Kind;
use super::time;
use super::{Backend, JiraError};
use crate::secrets::TokenStore;
use crate::tracker::evidence::sys::Sys;

fn log(r: &Rig, issue: &str, local: &str) {
    let t = at(&r.zone, local);
    r.m.lock().unwrap().log(issue, true, t, 900, local);
}

#[tokio::test]
async fn a_worklog_at_2330_local_is_on_that_day_and_one_at_0030_after_it_is_on_the_next() {
    for r in rigs(eu(), 100).await {
        log(&r, "KA-1", "2026-03-28 23:30");
        log(&r, "KA-1", "2026-03-29 00:30");
        let (a, b) = (r.reader.worklogs_day(day("2026-03-28")).await.unwrap(), r.reader.worklogs_day(day("2026-03-29")).await.unwrap());
        assert_eq!(a.iter().map(|w| w.comment.as_str()).collect::<Vec<_>>(), ["2026-03-28 23:30"], "{}: 22:30 UTC is still the 28th", r.name);
        assert_eq!(b.iter().map(|w| w.comment.as_str()).collect::<Vec<_>>(), ["2026-03-29 00:30"], "{}: 23:30 UTC of the 28th is the 29th here", r.name);
    }
}

#[tokio::test]
async fn a_day_of_23_hours_and_a_day_of_25_hours_keep_their_edges() {
    let z = eu();
    let len = |d: &str| {
        let (a, b) = time::day_range(z.as_ref(), day(d));
        (b - a) / 3600
    };
    assert_eq!((len("2026-03-29"), len("2026-10-25"), len("2026-11-27")), (23, 25, 24));
    for r in rigs(eu(), 100).await {
        for t in ["2026-03-29 00:00", "2026-03-29 23:59", "2026-03-30 00:00", "2026-10-24 23:59", "2026-10-25 00:00", "2026-10-25 23:59", "2026-10-26 00:00"] {
            log(&r, "KA-2", t);
        }
        let on = |d: &str| {
            let d = day(d);
            let r = &r;
            async move { r.reader.worklogs_day(d).await.unwrap().iter().map(|w| w.comment.clone()).collect::<Vec<_>>() }
        };
        assert_eq!(on("2026-03-29").await, ["2026-03-29 00:00", "2026-03-29 23:59"], "{}", r.name);
        assert_eq!(on("2026-03-30").await, ["2026-03-30 00:00"], "{}", r.name);
        assert_eq!(on("2026-10-25").await, ["2026-10-25 00:00", "2026-10-25 23:59"], "{}: the 25 hour day", r.name);
        assert_eq!(on("2026-10-26").await, ["2026-10-26 00:00"], "{}", r.name);
    }
}

#[tokio::test]
async fn a_worklog_keeps_its_seconds_and_hours_are_rounded_only_to_show() {
    for r in rigs(eu(), 100).await {
        let w = r.backend.add_worklog("KA-1", &super::NewWorklog { start: at(&r.zone, "2026-11-27 09:00"), seconds: 3599, comment: String::new() }).await.unwrap();
        assert_eq!(w.seconds, 3599, "{}: the backend never rounds", r.name);
        assert_eq!(time::hours(w.seconds), 1.0, "{}", r.name);
    }
}

fn rest_rigs() -> Vec<&'static str> {
    vec!["rest-cloud", "rest-server"]
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_no_other_origin_is_reached() {
    for r in rigs(eu(), 100).await.into_iter().filter(|r| r.rest) {
        let other = Model::shared(eu(), 100);
        let srv = fake_http::start(other.clone(), EMAIL, TOKEN).await;
        let path = if r.name == "rest-cloud" { "rest/api/3" } else { "rest/api/2" };
        r.m.lock().unwrap().fault = Some(Fault::Redirect(format!("{}/{path}/myself", srv.base)));
        let e = r.reader.whoami().await.unwrap_err();
        assert!(matches!(&e, JiraError::Unavailable(w) if w.contains("redirects")), "{}: {e:?}", r.name);
        assert!(other.lock().unwrap().requests.is_empty(), "{}: the other origin saw a request", r.name);
    }
    assert_eq!(rest_rigs().len(), 2);
}

#[tokio::test]
async fn a_wrong_token_is_refused_and_the_words_never_hold_a_credential() {
    for r in rigs(eu(), 100).await.into_iter().filter(|r| r.rest) {
        let base = r._server.as_ref().unwrap().base.clone();
        let kind = if r.name == "rest-cloud" { Kind::Cloud } else { Kind::Server };
        let bad = Rest::new(kind, reqwest::Url::parse(&base).unwrap(), EMAIL, "tok-WRONG-0000", Arc::new(TestClock::default()), eu()).unwrap();
        assert_eq!(bad.whoami().await, Err(JiraError::Refused), "{}: a real mismatch of the header", r.name);
        let dead = Rest::new(kind, reqwest::Url::parse("http://127.0.0.1:1").unwrap(), EMAIL, TOKEN, Arc::new(TestClock::default()), eu()).unwrap();
        let mut said = vec![format!("{:?}", dead.whoami().await.unwrap_err())];
        for f in [Fault::Unauthorized, Fault::Forbidden, Fault::Server, Fault::Malformed, Fault::Redirect("https://x".into())] {
            r.m.lock().unwrap().fault = Some(f);
            for e in [r.reader.whoami().await.unwrap_err(), r.reader.issue("KA-1").await.unwrap_err()] {
                said.push(format!("{e:?} {e}"));
            }
        }
        use base64::Engine as _;
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("{EMAIL}:{TOKEN}"));
        for s in said {
            assert!(!s.contains(TOKEN) && !s.contains(&basic) && !s.contains("Authorization"), "{}: {s}", r.name);
        }
    }
}

fn section(address: &str, kind: &str) -> JiraSection {
    JiraSection { backend: "auto".into(), kind: kind.into(), address: address.into(), email: EMAIL.into(), mcp_server: String::new(), allow_local: true, ..Default::default() }
}

fn hub(dir: &tempfile::TempDir, mcp: Option<Arc<dyn McpDir>>, acli: bool) -> Hub {
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if acli {
        std::fs::write(bin.join("acli"), "").unwrap();
    }
    let sys = Sys { home: dir.path().to_path_buf(), path: Some(bin.into()), timeout: std::time::Duration::from_secs(5) };
    Hub::with_parts(TokenStore::File(dir.path().join("jira.secret")), sys, Arc::new(TestClock::default()), eu(), mcp)
}

#[tokio::test]
async fn with_nothing_set_nothing_is_asked_of_anyone() {
    let dir = tempfile::tempdir().unwrap();
    let h = hub(&dir, None, false);
    let cfg = JiraSection::default();
    assert_eq!(h.reader(&cfg).await.err(), Some(JiraError::NotConfigured));
    let v = h.view(&cfg).await;
    assert_eq!((v["state"].as_str(), v["hasCredential"].as_bool(), v["backend"]["chosen"].is_null()), (Some("notConfigured"), Some(false), true), "{v}");
    assert_eq!(h.test(&cfg).await["state"], "notConfigured");
}

#[tokio::test]
async fn the_credential_is_set_used_cleared_and_bound_to_its_origin() {
    let dir = tempfile::tempdir().unwrap();
    let (m1, m2) = (Model::shared(eu(), 100), Model::shared(eu(), 100));
    let (s1, s2) = (fake_http::start(m1.clone(), EMAIL, TOKEN).await, fake_http::start(m2.clone(), EMAIL, TOKEN).await);
    let h = hub(&dir, None, false);
    let cfg = section(&s1.base, "server");
    assert!(h.set_credential(&JiraSection::default(), TOKEN).await.is_err(), "no address, no credential");
    assert!(h.set_credential(&cfg, "two words").await.is_err());
    h.set_credential(&cfg, TOKEN).await.unwrap();
    let on_disk = std::fs::read_to_string(dir.path().join("jira.secret")).unwrap();
    assert!(on_disk.contains(TOKEN), "the file is the fallback store");
    let t = h.test(&cfg).await;
    assert_eq!((t["ok"].as_bool(), t["message"].as_str()), (Some(true), Some("connected as Me Tester")), "{t}");
    let shown = format!("{} {t} {}", h.view(&cfg).await, h.view(&section(&s2.base, "server")).await);
    assert!(!shown.contains(TOKEN), "no view holds the credential");
    assert_eq!(m1.lock().unwrap().requests, ["GET /rest/api/2/myself"], "whoami and nothing else");
    // The same credential at another address: not sent.
    let other = section(&s2.base, "server");
    assert_eq!(h.reader(&other).await.err(), Some(JiraError::NotConfigured));
    assert_eq!(h.view(&other).await["hasCredential"], false);
    assert!(m2.lock().unwrap().requests.is_empty(), "the other origin got nothing");
    h.clear_credential().await.unwrap();
    assert_eq!(h.view(&cfg).await["hasCredential"], false);
    assert_eq!(h.reader(&cfg).await.err(), Some(JiraError::NotConfigured));
}

#[tokio::test]
async fn a_refused_credential_is_the_state_the_page_shows() {
    let dir = tempfile::tempdir().unwrap();
    let m = Model::shared(eu(), 100);
    let s = fake_http::start(m, EMAIL, TOKEN).await;
    let h = hub(&dir, None, false);
    let cfg = section(&s.base, "cloud");
    h.set_credential(&cfg, "tok-WRONG-0000").await.unwrap();
    let t = h.test(&cfg).await;
    assert_eq!((t["ok"].as_bool(), t["state"].as_str(), t["message"].as_str()), (Some(false), Some("refused"), Some("the credential was refused")));
    assert_eq!(h.view(&cfg).await["state"], "refused");
}

struct Dir(Arc<dyn Call>);

impl McpDir for Dir {
    fn has_server(&self, name: &str) -> bool {
        name == "atlassian"
    }
    fn caller(&self, _: &str) -> Arc<dyn Call> {
        self.0.clone()
    }
}

#[tokio::test]
async fn the_backend_is_chosen_in_the_plans_order_or_forced() {
    let dir = tempfile::tempdir().unwrap();
    let m = Model::shared(eu(), 100);
    m.lock().unwrap().add_issue("KA-1", "First");
    let s = fake_http::start(m.clone(), EMAIL, TOKEN).await;
    let mcp: Arc<dyn McpDir> = Arc::new(Dir(Arc::new(FakeMcp(m.clone()))));
    let h = hub(&dir, Some(mcp), true);
    let mut cfg = section(&s.base, "server");
    cfg.mcp_server = "atlassian".into();
    h.set_credential(&cfg, TOKEN).await.unwrap();
    let chosen = |cfg: &JiraSection| {
        let (h, cfg) = (&h, cfg.clone());
        async move { h.choice(&cfg).await.0 }
    };
    assert_eq!(chosen(&cfg).await, Some("mcp"));
    cfg.mcp_server = "nope".into();
    assert_eq!(chosen(&cfg).await, Some("acli"), "no such MCP server: the next one");
    cfg.backend = "rest".into();
    assert_eq!(chosen(&cfg).await, Some("rest"), "forced");
    assert_eq!(h.reader(&cfg).await.unwrap().name(), "rest");
    cfg.backend = "mcp".into();
    assert_eq!(chosen(&cfg).await, None, "forced and not available: no silent fallback");
    assert_eq!(h.reader(&cfg).await.err(), Some(JiraError::NotConfigured));
    assert_eq!(json!(h.view(&cfg).await["backend"]["available"]), json!({"mcp": false, "acli": true, "rest": true}));
}

#[test]
fn the_address_is_checked_like_other_outbound_addresses() {
    let ok = |a: &str, local: bool| JiraSection { address: a.into(), allow_local: local, ..Default::default() }.check();
    assert!(ok("https://example.atlassian.net", false).is_ok());
    assert!(ok("", false).is_ok(), "not set is allowed");
    for bad in ["http://example.com", "https://user:pw@example.com", "ftp://example.com", "https://example.com/#x", "https://example.com/?api_key=1", "not an address"] {
        assert!(ok(bad, false).is_err(), "{bad}");
    }
    assert!(ok("https://192.168.1.5", false).is_err(), "a local network needs the owner's tick");
    assert!(ok("https://192.168.1.5", true).is_ok());
    assert!(ok("http://127.0.0.1:8080", true).is_ok());
    assert!(JiraSection { backend: "soap".into(), ..Default::default() }.check().is_err());
}
