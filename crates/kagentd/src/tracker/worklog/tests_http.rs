//! The day and the month through a whole `Tracker`, the error words of the Jira reads, and the router: one route writes to Jira (K5).

use std::sync::Arc;

use serde_json::{json, Value};

use crate::tracker::jira::contract::{eu, TestClock, EMAIL, TOKEN};
use crate::tracker::jira::fake::Model;
use crate::tracker::jira::fake_http;
use crate::tracker::jira::hub::Hub;
use crate::tracker::jira::JiraError;
use crate::tracker::tests::attend::{rig, TRig};
use crate::tracker::tests::at;

fn tracker(folder: &std::path::Path, extra: Value) -> TRig {
    let mut patch = json!({"tracker": {"worklog": {"folder": folder.display().to_string()}}});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        patch["tracker"][k] = v;
    }
    rig(patch)
}

const DAY: &str = "1970-01-12";

#[tokio::test]
async fn the_day_has_the_blocks_the_rows_and_the_totals() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = tracker(dir.path(), json!({"workDays": [1, 2, 3, 4, 5]}));
    r.work(30, at("jetbrains-idea", "kagent \u{2013} main.rs")).await;
    let day = r.t.time_day(Some(DAY)).unwrap();
    assert_eq!((day["folder"]["set"].as_bool(), day["exists"].as_bool(), day["version"].as_str()), (Some(true), Some(false), Some("none")), "{day}");
    assert_eq!((day["recordedSeconds"].as_i64(), day["targetSeconds"].as_i64(), day["slotMin"].as_u64(), day["workDay"].as_bool()), (Some(1795), Some(28_800), Some(15), Some(true)), "{day}");
    let b = &day["blocks"][0];
    assert_eq!((b["ticket"].as_str(), b["kind"].as_str(), b["items"].is_array()), (Some("KA-31"), Some("work"), true), "{day}");
    let rows = json!([{"start": "09:00", "end": "09:45", "issue": "ka-31", "comment": "wired it", "estimated": false, "evidence": "KAgent tracker"}]);
    let saved = r.t.time_save_day(DAY, "none", serde_json::from_value(rows).unwrap()).unwrap();
    assert_eq!((saved["plannedSeconds"].as_i64(), saved["rows"][0]["issue"].as_str(), saved["exists"].as_bool()), (Some(2700), Some("KA-31"), Some(true)), "{saved}");
    assert!(dir.path().join("January/1970-01-12.json").is_file());
    let stale = r.t.time_save_day(DAY, "none", Vec::new()).unwrap_err();
    assert_eq!(stale, "conflict", "the page's old version is refused");
    let month = r.t.time_month("1970-01").unwrap();
    let days = month["days"].as_array().unwrap();
    let d12 = days.iter().find(|x| x["date"] == DAY).unwrap();
    assert_eq!((days.len(), d12["recordedSeconds"].as_i64(), d12["plannedSeconds"].as_i64(), d12["unloggedRows"].as_u64()), (31, Some(1795), Some(2700), Some(1)), "{month}");
    assert_eq!((month["totals"]["plannedSeconds"].as_i64(), month["totals"]["targetSeconds"].as_i64()), (Some(2700), Some(22 * 28_800)), "22 work days in January 1970: {month}");
    assert!(r.t.time_month("1970-13").is_err() && r.t.time_day(Some("12.1.1970")).is_err());
}

#[tokio::test]
async fn without_a_folder_the_day_says_so_and_nothing_is_written() {
    let r = rig(json!({}));
    let day = r.t.time_day(Some(DAY)).unwrap();
    assert_eq!((day["folder"]["set"].as_bool(), day["rows"].as_array().map(Vec::len)), (Some(false), Some(0)), "{day}");
    assert!(r.t.time_save_day(DAY, "none", Vec::new()).unwrap_err().contains("work log folder"));
    assert_eq!(r.t.time_month("1970-01").unwrap()["folder"]["set"], false);
}

#[test]
fn a_jira_error_has_a_code_and_a_refusal_is_not_a_401() {
    use crate::tracker::worklog::http::jira_error;
    let all = [(JiraError::NotConfigured, 409), (JiraError::Refused, 502), (JiraError::Forbidden, 502), (JiraError::NotFound, 404), (JiraError::RateLimited { retry_after: 3 }, 429), (JiraError::Server(503), 502), (JiraError::Invalid("x".into()), 400)];
    for (e, status) in all {
        let h = jira_error(e.clone());
        assert_eq!((h.0.as_u16(), h.2.as_str()), (status, e.to_string().as_str()), "{e:?}");
        assert_ne!(h.0.as_u16(), 401, "the page would take it for its own token");
    }
}

#[tokio::test]
async fn the_credential_reaches_no_response_no_error_and_no_setting() {
    let dir = tempfile::tempdir().unwrap();
    let m = Model::shared(eu(), 100);
    m.lock().unwrap().add_issue("KA-1", "First");
    let srv = fake_http::start(m.clone(), EMAIL, TOKEN).await;
    let r = tracker(dir.path(), json!({"jira": {"kind": "server", "address": srv.base, "allowLocal": true}}));
    let sys = crate::tracker::evidence::sys::Sys { home: dir.path().into(), path: Some(dir.path().join("nobin").into()), timeout: std::time::Duration::from_secs(5) };
    let secret = dir.path().join("jira.secret");
    r.t.set_jira(Arc::new(Hub::with_parts(crate::secrets::TokenStore::File(secret.clone()), sys, Arc::new(TestClock::default()), eu(), None)));
    let hub = r.t.jira();
    let cfg = r.t.config().jira;
    let mut said = vec![hub.view(&cfg).await.to_string()];
    hub.set_credential(&cfg, TOKEN).await.unwrap();
    said.push(hub.view(&cfg).await.to_string());
    said.push(hub.test(&cfg).await.to_string());
    m.lock().unwrap().fault = Some(crate::tracker::jira::fake::Fault::Unauthorized);
    said.push(hub.test(&cfg).await.to_string());
    {
        let e = hub.reader(&cfg).await.unwrap().issue("KA-1").await.unwrap_err();
        said.push(format!("{e:?} {e}"));
    }
    said.push(r.t.time_day(Some(DAY)).unwrap().to_string());
    said.push(r.t.time_month("1970-01").unwrap().to_string());
    said.push(serde_json::to_string(&r.t.config()).unwrap());
    for s in &said {
        assert!(!s.contains(TOKEN), "the credential is in: {s}");
    }
    assert!(said[1].contains("\"hasCredential\":true"), "{}", said[1]);
    assert_eq!(std::fs::metadata(&secret).unwrap().permissions().mode_bits(), 0o600, "the fallback file is private");
}

trait Mode {
    fn mode_bits(&self) -> u32;
}

impl Mode for std::fs::Permissions {
    fn mode_bits(&self) -> u32 {
        std::os::unix::fs::PermissionsExt::mode(self) & 0o777
    }
}

#[test]
fn the_router_has_no_time_route_that_could_write_to_jira() {
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/server.rs")).unwrap();
    let mut routes: Vec<String> = src.lines().filter_map(|l| l.split("\"/time/").nth(1)).filter_map(|r| r.split('"').next()).map(str::to_string).collect();
    routes.sort();
    let expected = ["day", "day/{date}/log", "evidence", "evidence/collect", "jira", "jira/credential", "jira/issue", "jira/search", "jira/test", "jira/worklogs", "month", "review/confirm"];
    assert_eq!(routes, expected, "a new /time route is a decision: the one write to Jira is the owner's log route (K5, section 13)");
    let log: Vec<&str> = src.lines().filter(|l| l.contains("\"/time/day/{date}/log\"")).collect();
    assert_eq!(log, [r#"        .route("/time/day/{date}/log", post(crate::tracker::worklog::log_http::post))"#], "POST only, to the log module");
    for line in src.lines().filter(|l| l.contains("\"/time/jira")) {
        let writes: Vec<&str> = ["post(", "put(", "delete(", "patch("].into_iter().filter(|m| line.contains(m)).collect();
        let ok = match () {
            _ if line.contains("/time/jira/credential") => writes == ["put(", "delete("] || writes == ["delete(", "put("] || writes.len() == 2,
            _ if line.contains("/time/jira/test") => writes == ["post("],
            _ => writes.is_empty(),
        };
        assert!(ok, "{line}");
    }
}
