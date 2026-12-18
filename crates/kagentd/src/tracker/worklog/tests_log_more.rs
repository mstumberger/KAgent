//! The limits of a log (time-tracker.md section 13.3 step 7), and a request that is not from KAgent's own window. The other doors are in
//! `tracker/tests/log_doors.rs`.

use axum::http::{HeaderMap, HeaderValue};
use serde_json::json;

use super::log::{span, LogError};
use super::log_http::from_the_window;
use super::tests_log::{lrig, lrig_on, states, DAY, ROWS};
use crate::tracker::jira::contract::{day, Steps};

#[test]
fn a_row_lies_inside_its_local_day_also_when_the_clock_changes() {
    let z = Steps;
    // 25 hours on 25 October: a row over the whole day is more than 24 h.
    assert_eq!(span(&z, day("2026-10-25"), "00:00", "23:59").unwrap_err(), "a worklog is at most 24 h");
    let (a, b) = span(&z, day("2026-10-25"), "01:00", "04:00").unwrap();
    assert_eq!(b - a, 4 * 3600, "01:00 to 04:00 on the long day is 4 real hours");
    // 23 hours on 29 March: 02:00 to 03:00 never happened.
    assert!(span(&z, day("2026-03-29"), "02:30", "03:00").unwrap_err().contains("skipped"));
    let (a, b) = span(&z, day("2026-03-29"), "01:00", "04:00").unwrap();
    assert_eq!(b - a, 2 * 3600, "01:00 to 04:00 on the short day is 2 real hours, and that is what Jira gets");
    for (s, e) in [("24:00", "24:30"), ("9", "10"), ("10:00", "09:00"), ("", "")] {
        assert!(span(&z, day("2026-11-27"), s, e).is_err(), "{s}-{e}");
    }
    assert!(span(&z, day("2026-11-27"), "00:00", "23:59").is_ok());
}

#[tokio::test]
async fn the_long_day_refuses_a_row_over_24_hours_and_sends_real_seconds() {
    let rows = r#"[{"start": "00:00", "end": "23:59", "issue": "KA-1", "comment": "", "estimated": true, "evidence": ""}, {"start": "01:00", "end": "04:00", "issue": "KA-2", "comment": "", "estimated": true, "evidence": ""}]"#;
    let l = lrig_on(true, json!({"dayCapMin": 1440}), "2026-10-25", rows);
    assert!(matches!(l.send("2026-10-25", l.ask("log", "2026-10-25", &[0])).await, Err(LogError::Bad(m)) if m.contains("24 h")));
    let out = l.send("2026-10-25", l.ask("log", "2026-10-25", &[1])).await.unwrap();
    assert_eq!(states(&out), ["logged"]);
    assert_eq!(l.jira()[0].2, 4 * 3600, "the hour that happened twice is counted");
    assert_eq!(l.m.lock().unwrap().worklogs[0].sent, "2026-10-25T01:00:00.000+0200", "the offset in force at that instant");
}

/// The cap is the daemon's (security review, 4): what Jira holds for the day plus the rows sent, and a tick counts only for the total the
/// owner saw.
#[tokio::test]
async fn a_day_over_the_cap_counts_what_jira_holds_and_needs_the_tick_on_the_total_seen() {
    let l = lrig_on(true, json!({"dayCapMin": 60}), DAY, ROWS);
    {
        let mut m = l.m.lock().unwrap();
        m.log("KA-1", true, crate::tracker::jira::contract::at(&crate::tracker::jira::contract::eu(), "2026-11-27 13:00"), 3600, "in Jira already");
        m.log("KA-2", false, crate::tracker::jira::contract::at(&crate::tracker::jira::contract::eu(), "2026-11-27 13:00"), 7200, "a colleague's: not counted");
    }
    assert!(matches!(l.send(DAY, l.ask("log", DAY, &[0])).await, Err(LogError::OverCap(m)) if m.contains("1.75 h")));
    let mut ticked = l.ask("log", DAY, &[0]);
    ticked["overCap"] = json!(true);
    assert!(matches!(l.send(DAY, ticked.clone()).await, Err(LogError::OverCap(m)) if m.contains("not what the confirmation showed")), "a tick without the total");
    ticked["seenTotalSeconds"] = json!(2700);
    assert!(matches!(l.send(DAY, ticked.clone()).await, Err(LogError::OverCap(_))), "a total the page made up from the file alone");
    assert_eq!(l.jira().len(), 2, "nothing written");
    ticked["seenTotalSeconds"] = json!(6300);
    assert_eq!(states(&l.send(DAY, ticked).await.unwrap()), ["logged"]);
}

/// On the day the clock goes back, 01:00 to 04:00 is 4 h for the cap too, not the 3 h of the wall clock (security review, nit).
#[tokio::test]
async fn the_cap_counts_elapsed_time_on_the_long_day() {
    let rows = r#"[{"start": "01:00", "end": "04:00", "issue": "KA-2", "comment": "", "estimated": true, "evidence": ""}]"#;
    let l = lrig_on(true, json!({"dayCapMin": 200}), "2026-10-25", rows);
    assert!(matches!(l.send("2026-10-25", l.ask("log", "2026-10-25", &[0])).await, Err(LogError::OverCap(m)) if m.contains("4.00 h")));
    assert!(l.jira().is_empty());
}

#[tokio::test]
async fn a_row_that_ends_at_midnight_is_logged_to_the_end_of_its_day() {
    let rows = r#"[{"start": "23:00", "end": "24:00", "issue": "KA-1", "comment": "late", "estimated": true, "evidence": ""}]"#;
    let l = lrig_on(true, json!({}), DAY, rows);
    assert_eq!(l.day(DAY)["plannedSeconds"], 3600, "the day view reads it too");
    assert_eq!(states(&l.send(DAY, l.ask("log", DAY, &[0])).await.unwrap()), ["logged"]);
    assert_eq!(l.jira()[0].2, 3600);
}

/// Two equal (or overlapping) rows on one issue in one click are refused: they would be one worklog (security review, 6).
#[tokio::test]
async fn overlapping_rows_on_one_issue_are_refused_and_nothing_is_written() {
    let rows = r#"[{"start": "09:00", "end": "09:45", "issue": "KA-1", "comment": "a", "estimated": true, "evidence": ""}, {"start": "09:00", "end": "09:45", "issue": "KA-1", "comment": "a", "estimated": true, "evidence": ""}, {"start": "09:30", "end": "10:00", "issue": "KA-2", "comment": "", "estimated": true, "evidence": ""}]"#;
    let l = lrig_on(true, json!({}), DAY, rows);
    assert!(matches!(l.send(DAY, l.ask("log", DAY, &[0, 1])).await, Err(LogError::Bad(m)) if m.contains("overlap")));
    assert!(l.jira().is_empty() && l.m.lock().unwrap().requests.is_empty());
    assert_eq!(states(&l.send(DAY, l.ask("log", DAY, &[0, 2])).await.unwrap()), ["logged", "logged"], "another issue may overlap");
}

#[tokio::test]
async fn a_hostile_key_or_comment_in_the_file_never_reaches_jira() {
    let rows = r#"[{"start": "09:00", "end": "09:15", "issue": "--yes", "comment": "", "estimated": true, "evidence": ""}, {"start": "09:00", "end": "09:15", "issue": "KA-1", "comment": "a\u0007bell", "estimated": true, "evidence": ""}, {"start": "09:00", "end": "09:15", "issue": "ka-1", "comment": "", "estimated": true, "evidence": ""}]"#;
    let l = lrig_on(true, json!({}), DAY, rows);
    for i in 0..3 {
        assert!(matches!(l.send(DAY, l.ask("log", DAY, &[i])).await, Err(LogError::Bad(_))), "row {i}");
    }
    assert!(l.m.lock().unwrap().requests.is_empty(), "not one request");
}

#[test]
fn only_a_request_from_kagents_own_page_is_taken() {
    let port = 7878;
    let with = |o: Option<&str>| {
        let mut h = HeaderMap::new();
        if let Some(o) = o {
            h.insert(axum::http::header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        from_the_window(&h, port)
    };
    assert!(with(Some("http://127.0.0.1:7878")) && with(Some("http://localhost:7878")));
    for o in [None, Some("null"), Some("https://evil.example"), Some("http://127.0.0.1:7879"), Some("chrome-extension://abcdefghijklmnop")] {
        assert!(!with(o), "{o:?}: a script with the token, another page or an extension");
    }
}

#[tokio::test]
async fn the_day_tells_the_page_the_cap_and_whether_logging_is_on() {
    let l = lrig(true);
    let d = l.day(DAY);
    assert_eq!((d["logging"].as_bool(), d["dayCapSeconds"].as_i64()), (Some(true), Some(960 * 60)), "{d}");
    let v = l.r.t.jira().view(&l.r.t.config().jira).await;
    assert_eq!(v["site"], "MCP server atlassian", "{v}");
}

/// Second security review, nit: a row to log carries no worklog id (one would be taken off the day's sum of the cap).
#[tokio::test]
async fn a_row_to_log_with_a_worklog_id_is_refused() {
    let l = lrig(true);
    let mut ask = l.ask("log", DAY, &[0]);
    ask["rows"][0]["worklogId"] = json!("777");
    assert!(l.send(DAY, ask).await.is_err());
    assert!(l.jira().is_empty() && l.m.lock().unwrap().requests.is_empty(), "nothing was asked of Jira");
}

/// Second security review, nit: a day whose read hit the limit of issues is not summed short: the log fails closed and says why.
#[tokio::test]
async fn a_day_read_that_hit_the_issue_limit_logs_nothing() {
    let l = lrig(true);
    {
        let mut m = l.m.lock().unwrap();
        let start = crate::tracker::jira::contract::at(&crate::tracker::jira::contract::eu(), "2026-11-27 07:00");
        for i in 0..1000 {
            let key = format!("KB-{i}");
            m.add_issue(&key, "many");
            m.log(&key, true, start, 1, "");
        }
    }
    let out = l.send(DAY, l.ask("log", DAY, &[0])).await;
    assert!(matches!(&out, Err(LogError::Jira(e)) if e.to_string().contains("cannot count")), "{out:?}");
    assert_eq!(l.jira().len(), 1000, "nothing was written");
}
