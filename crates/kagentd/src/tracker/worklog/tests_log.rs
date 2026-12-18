//! The owner's log of a day through a whole `Tracker` and the fake Jira's MCP front (time-tracker.md section 13.3): the setting, the version,
//! the confirmed values, one worklog per row whatever happens to an answer, a failure that stops the rest, update and delete, the limits.

use std::sync::Arc;

use kagent_core::audit::AuditLog;
use serde_json::{json, Value};

use super::log::{LogError, LogRequest};
use crate::tracker::jira::contract::{at, eu, TestClock};
use crate::tracker::jira::fake::{Model, Shared};
use crate::tracker::jira::fake_fronts::FakeMcp;
use crate::tracker::jira::hub::{Hub, McpDir};
use crate::tracker::jira::mcp::Call;
use crate::tracker::tests::attend::{rig, TRig};

pub const DAY: &str = "2026-11-27";
pub const SITE: &str = "MCP server atlassian";

struct Dir(Arc<dyn Call>);

impl McpDir for Dir {
    fn has_server(&self, name: &str) -> bool {
        name == "atlassian"
    }
    fn caller(&self, _: &str) -> Arc<dyn Call> {
        self.0.clone()
    }
}

pub struct LRig {
    pub r: TRig,
    pub m: Shared,
    pub dir: tempfile::TempDir,
    pub audit: AuditLog,
}

pub const ROWS: &str = r#"[
  {"start": "09:00", "end": "09:45", "issue": "KA-1", "comment": "wired it", "estimated": false, "evidence": "git", "color": "blue"},
  {"start": "10:00", "end": "11:30", "issue": "KA-2", "comment": "review", "estimated": true, "evidence": ""},
  {"start": "13:00", "end": "14:00", "issue": "KA-1", "comment": "logged before", "estimated": false, "evidence": "", "worklogId": "777"},
  {"start": "15:00", "end": "15:30", "issue": "KA-2", "comment": "", "estimated": true, "evidence": ""}
]"#;

/// A tracker with a work log folder holding `rows` on `date`, the fake Jira behind the MCP front, and an audit log.
pub fn lrig_on(logging: bool, extra: Value, date: &str, rows: &str) -> LRig {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("worklog");
    let mut patch = json!({"tracker": {"worklog": {"folder": folder.display().to_string()}, "jira": {"logging": logging, "mcpServer": "atlassian"}}});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        patch["tracker"]["jira"][k] = v;
    }
    let r = rig(patch);
    let month = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap().format("%B").to_string();
    std::fs::create_dir_all(folder.join(&month)).unwrap();
    std::fs::write(folder.join(month).join(format!("{date}.json")), format!("{{\"date\": \"{date}\", \"rows\": {rows}}}")).unwrap();
    let m = Model::shared(eu(), 100);
    m.lock().unwrap().add_issue("KA-1", "First");
    m.lock().unwrap().add_issue("KA-2", "Second");
    let sys = crate::tracker::evidence::sys::Sys { home: dir.path().into(), path: Some(dir.path().join("nobin").into()), timeout: std::time::Duration::from_secs(5) };
    let hub = Hub::with_parts(crate::secrets::TokenStore::File(dir.path().join("jira.secret")), sys, Arc::new(TestClock::default()), eu(), Some(Arc::new(Dir(Arc::new(FakeMcp(m.clone()))))));
    r.t.set_jira(Arc::new(hub));
    let audit = AuditLog::open(&dir.path().join("audit.jsonl")).unwrap();
    LRig { r, m, dir, audit }
}

pub fn lrig(logging: bool) -> LRig {
    lrig_on(logging, json!({}), DAY, ROWS)
}

impl LRig {
    pub fn day(&self, date: &str) -> Value {
        self.r.t.time_day(Some(date)).unwrap()
    }

    /// The request the page sends for `indexes` of the day as it is now.
    pub fn ask(&self, action: &str, date: &str, indexes: &[usize]) -> Value {
        let day = self.day(date);
        let rows: Vec<Value> = indexes
            .iter()
            .map(|i| {
                let r = &day["rows"][*i];
                let mut row = json!({"index": i, "issue": r["issue"], "start": r["start"], "end": r["end"], "comment": r["comment"]});
                if let Some(id) = r.get("worklogId") {
                    row["worklogId"] = json!(crate::tracker::worklog::id_text(id));
                }
                row
            })
            .collect();
        json!({"action": action, "version": day["version"], "site": SITE, "rows": rows})
    }

    pub async fn send(&self, date: &str, body: Value) -> Result<Value, LogError> {
        let req: LogRequest = serde_json::from_value(body).unwrap();
        self.r.t.time_log(date, req, Some(&self.audit)).await
    }

    pub fn jira(&self) -> Vec<(String, i64, i64, String)> {
        self.m.lock().unwrap().worklogs.iter().map(|w| (w.issue.clone(), w.start, w.seconds, w.comment.clone())).collect()
    }

    pub fn audit_text(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("audit.jsonl")).unwrap_or_default()
    }
}

pub fn states(out: &Value) -> Vec<String> {
    out["results"].as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn with_logging_off_the_route_refuses_and_the_day_says_so() {
    let l = lrig(false);
    assert_eq!(l.day(DAY)["logging"], false);
    assert_eq!(l.send(DAY, l.ask("log", DAY, &[0])).await, Err(LogError::Off));
    assert!(l.jira().is_empty() && l.m.lock().unwrap().requests.is_empty(), "nobody was asked anything");
    assert_eq!(lrig(true).day(DAY)["logging"], true);
}

#[tokio::test]
async fn the_owner_logs_two_rows_once_each_and_the_file_gets_the_ids() {
    let l = lrig(true);
    let out = l.send(DAY, l.ask("log", DAY, &[0, 1])).await.unwrap();
    assert_eq!(states(&out), ["logged", "logged"], "{out}");
    let z = eu();
    assert_eq!(l.jira(), [("KA-1".to_string(), at(&z, "2026-11-27 09:00"), 2700, "wired it".to_string()), ("KA-2".to_string(), at(&z, "2026-11-27 10:00"), 5400, "review".to_string())]);
    let rows = &out["day"]["rows"];
    assert_eq!((rows[0]["worklogId"].as_str(), rows[1]["worklogId"].as_str()), (out["results"][0]["worklogId"].as_str(), out["results"][1]["worklogId"].as_str()), "{out}");
    assert!(rows[0]["worklogId"].is_string() && rows[3].get("worklogId").is_none());
    assert_eq!(rows[0]["color"], "blue", "the owner's own fields stay");
    let audit = l.audit_text();
    assert_eq!(audit.matches("\"kind\":\"worklog\"").count(), 2, "{audit}");
    assert!(audit.contains("\"via\":\"owner window\"") && audit.contains("\"commentChars\":8") && audit.contains("\"issue\":\"KA-1\""), "{audit}");
    assert!(!audit.contains("wired it") && !audit.contains("review\""), "the comment's text is not in the audit log: {audit}");
    assert!(kagent_core::audit::verify(&l.dir.path().join("audit.jsonl")).is_ok());
}

#[tokio::test]
async fn a_stale_version_is_a_conflict_and_nothing_is_written() {
    let l = lrig(true);
    let mut body = l.ask("log", DAY, &[0]);
    body["version"] = json!("0011223344556677");
    assert_eq!(l.send(DAY, body).await, Err(LogError::Conflict));
    assert!(l.jira().is_empty());
}

#[tokio::test]
async fn values_that_differ_from_the_stored_row_are_refused() {
    let l = lrig(true);
    let base = l.ask("log", DAY, &[0]);
    for (field, value) in [("comment", json!("padded to look busy")), ("start", json!("08:00")), ("end", json!("17:00")), ("issue", json!("KA-2")), ("index", json!(9))] {
        let mut b = base.clone();
        b["rows"][0][field] = value;
        assert!(matches!(l.send(DAY, b).await, Err(LogError::Changed(_))), "{field}");
    }
    assert!(matches!(l.send(DAY, l.ask("log", DAY, &[2])).await, Err(LogError::Changed(_))), "a logged row is not logged twice");
    let mut upd = l.ask("update", DAY, &[2]);
    upd["rows"][0]["worklogId"] = json!("778");
    assert!(matches!(l.send(DAY, upd).await, Err(LogError::Changed(_))), "update names the row's own worklog");
    assert!(matches!(l.send(DAY, l.ask("update", DAY, &[0])).await, Err(LogError::Changed(_))), "a proposal has nothing to update");
    let mut twice = l.ask("log", DAY, &[0]);
    twice["rows"] = json!([twice["rows"][0], twice["rows"][0]]);
    assert!(matches!(l.send(DAY, twice).await, Err(LogError::Bad(_))));
    let mut site = l.ask("log", DAY, &[0]);
    site["site"] = json!("https://other.atlassian.net");
    assert_eq!(l.send(DAY, site).await, Err(LogError::SiteChanged), "the target he confirmed is the target");
    assert!(l.jira().is_empty());
}

#[tokio::test]
async fn a_double_click_and_a_retry_after_a_lost_answer_make_one_worklog() {
    let l = lrig(true);
    l.m.lock().unwrap().lose_answers = 1;
    let body = l.ask("log", DAY, &[0]);
    let (a, b) = tokio::join!(l.send(DAY, body.clone()), l.send(DAY, body.clone()));
    let ok: Vec<&Value> = [&a, &b].into_iter().filter_map(|x| x.as_ref().ok()).collect();
    assert_eq!(ok.len(), 1, "{a:?} {b:?}");
    assert_eq!(states(ok[0]), ["found"], "the answer was lost and the worklog it wrote was found: {}", ok[0]);
    assert!([&a, &b].iter().any(|x| matches!(x, Err(LogError::Busy) | Err(LogError::Conflict))));
    assert_eq!(l.send(DAY, body).await, Err(LogError::Conflict), "the same click again: the file moved on");
    assert_eq!(l.jira().len(), 1, "one worklog");

    // A daemon that wrote and then lost the answer, and stopped before the file had the id: the next click finds it.
    let l = lrig(true);
    let z = eu();
    l.m.lock().unwrap().log("KA-2", true, at(&z, "2026-11-27 10:00"), 5400, "review");
    let out = l.send(DAY, l.ask("log", DAY, &[1])).await.unwrap();
    assert_eq!(states(&out), ["found"]);
    assert_eq!(l.jira().len(), 1);
    assert!(out["day"]["rows"][1]["worklogId"].is_string());
}

#[tokio::test]
async fn a_failure_stops_the_rest_and_says_so_per_row() {
    let rows = ROWS.replacen("\"issue\": \"KA-2\", \"comment\": \"review\"", "\"issue\": \"KA-99\", \"comment\": \"review\"", 1);
    let l = lrig_on(true, json!({}), DAY, &rows);
    let out = l.send(DAY, l.ask("log", DAY, &[0, 1, 3])).await.unwrap();
    assert_eq!(states(&out), ["logged", "failed", "notTried"], "{out}");
    assert!(out["results"][1]["message"].as_str().unwrap().contains("no such issue"), "{out}");
    let r = &out["day"]["rows"];
    assert!(r[0]["worklogId"].is_string() && r[1].get("worklogId").is_none() && r[3].get("worklogId").is_none(), "{r}");
    assert_eq!(l.jira().len(), 1);
}

#[tokio::test]
async fn a_logged_row_is_updated_and_deleted_by_the_owner_and_becomes_a_proposal_again() {
    let l = lrig(true);
    let out = l.send(DAY, l.ask("log", DAY, &[0])).await.unwrap();
    let id = out["results"][0]["worklogId"].as_str().unwrap().to_string();
    let mut rows: Vec<crate::tracker::worklog::Row> = serde_json::from_value(out["day"]["rows"].clone()).unwrap();
    rows[0].comment = "wired it, and tested it".into();
    rows[0].end = "10:00".into();
    l.r.t.time_save_day(DAY, out["day"]["version"].as_str().unwrap(), rows).expect("the owner edits a logged row and saves it");
    let up = l.send(DAY, l.ask("update", DAY, &[0])).await.unwrap();
    assert_eq!((states(&up), up["results"][0]["worklogId"].as_str()), (vec!["updated".to_string()], Some(id.as_str())), "{up}");
    assert_eq!(l.jira(), [("KA-1".to_string(), at(&eu(), "2026-11-27 09:00"), 3600, "wired it, and tested it".to_string())]);
    let del = l.send(DAY, l.ask("delete", DAY, &[0])).await.unwrap();
    assert_eq!(states(&del), ["deleted"]);
    assert!(l.jira().is_empty());
    assert!(del["day"]["rows"][0].get("worklogId").is_none(), "a proposal again: {}", del["day"]["rows"][0]);
    assert_eq!(l.audit_text().matches("\"kind\":\"worklog\"").count(), 3);
}

/// Two requests at the same time (security review, 7): while one log runs, another is `busy` and writes nothing; one after the other, the
/// second finds the file changed. Either way one worklog.
#[tokio::test]
async fn two_requests_at_the_same_time_make_one_worklog() {
    let l = lrig(true);
    let ask = l.ask("log", DAY, &[0]);
    {
        let running = l.r.t.log_lock.try_lock().expect("no log runs yet");
        assert_eq!(l.send(DAY, ask.clone()).await, Err(LogError::Busy), "a second click while the first one runs");
        drop(running);
    }
    assert!(l.m.lock().unwrap().requests.is_empty(), "the busy one asked Jira nothing");
    let (a, b) = tokio::join!(l.send(DAY, ask.clone()), l.send(DAY, ask));
    assert_eq!([&a, &b].iter().filter(|r| r.is_ok()).count(), 1, "{a:?} {b:?}");
    assert!(matches!(a.as_ref().err().or(b.as_ref().err()), Some(LogError::Busy) | Some(LogError::Conflict)), "{a:?} {b:?}");
    assert_eq!(l.jira().len(), 1);
}
