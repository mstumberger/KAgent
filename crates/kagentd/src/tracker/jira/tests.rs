//! Unit tests of the time handling, the shapes, and the two promises about the module: it logs nothing, and nothing outside it can write.

use super::contract::{day, eu, Steps};
use super::shape::{self, Kind};
use super::time::*;

#[test]
fn the_started_text_has_the_offset_without_a_colon_and_reads_back() {
    let z = eu();
    let winter = parse_started("2026-01-15T08:15:00.000+0100").unwrap();
    assert_eq!(format_started(z.as_ref(), winter), "2026-01-15T08:15:00.000+0100");
    let summer = parse_started("2026-07-15T08:15:00.000+0200").unwrap();
    assert_eq!(format_started(z.as_ref(), summer), "2026-07-15T08:15:00.000+0200");
    assert_eq!(winter, parse_started("2026-01-15T07:15:00Z").unwrap(), "Z and +hh:mm read the same");
    assert_eq!(winter, parse_started("2026-01-15T08:15:00.000+01:00").unwrap());
    assert_eq!(parse_started("2026-01-15T08:15:00.000-0500"), parse_started("2026-01-15T13:15:00Z"));
    assert!(parse_started("yesterday").is_none() && parse_started("").is_none());
}

#[test]
fn local_time_is_never_sent_as_utc() {
    let z = eu();
    // 08:00 local in July is 06:00 UTC.
    let t = super::contract::at(&z, "2026-07-15 08:00");
    assert_eq!(chrono::DateTime::from_timestamp(t, 0).unwrap().format("%H:%M").to_string(), "06:00");
    assert!(format_started(z.as_ref(), t).starts_with("2026-07-15T08:00:00.000+0200"));
}

#[test]
fn a_local_time_in_the_gap_and_one_that_happens_twice_have_an_instant() {
    let z = Steps;
    let n = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
    // 02:30 on 29 March 2026 never happened; 02:30 on 25 October happened twice, the earlier is taken.
    let gap = z.local_to_utc(n("2026-03-29 02:30"));
    assert_eq!(local_of(&z, gap).format("%H:%M").to_string(), "03:30", "after the gap");
    let twice = z.local_to_utc(n("2026-10-25 02:30"));
    assert_eq!(z.offset_at(twice), 7200, "the first one");
    assert_eq!(local_date(&z, twice), day("2026-10-25"));
}

#[test]
fn slots_round_to_the_nearest_with_half_up_and_never_to_zero() {
    assert_eq!(round_slots(0, 15), 0);
    assert_eq!(round_slots(60, 15), 900, "a minute is one slot, not nothing");
    assert_eq!(round_slots(7 * 60 + 29, 15), 900, "7 min is below half a slot but is the minimum");
    assert_eq!(round_slots(22 * 60 + 29, 15), 900);
    assert_eq!(round_slots(22 * 60 + 30, 15), 1800, "half rounds up");
    assert_eq!(round_slots(3599, 15), 3600);
    assert_eq!(round_slots(3 * 3600 + 7 * 60, 15), 3 * 3600);
    assert_eq!(round_slots(100, 5), 300);
}

#[test]
fn hours_have_two_decimals() {
    assert_eq!((hours(3600), hours(3599), hours(27_000), hours(900), hours(0)), (1.0, 1.0, 7.5, 0.25, 0.0));
    assert_eq!(hours(1234), 0.34);
}

#[test]
fn comments_read_from_an_atlassian_document_and_plain_text() {
    let doc = shape::adf("one\n\nthree");
    assert_eq!(shape::comment_text(&doc), "one\n\nthree");
    assert_eq!(shape::comment_text(&serde_json::json!("plain")), "plain");
    assert_eq!(shape::comment_text(&serde_json::Value::Null), "");
    assert!(shape::raw(Kind::Cloud, &serde_json::json!({"id": 1, "started": "2026-01-01T00:00:00.000+0000", "timeSpentSeconds": 60})).is_err(), "no author is malformed");
}

pub(crate) fn sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push((p.to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    walk(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path(), &mut out);
    out
}

#[test]
fn the_jira_module_logs_nothing() {
    for (path, text) in sources().into_iter().filter(|(p, _)| p.contains("/tracker/jira/") && !["fake", "contract", "tests.rs"].iter().any(|t| p.contains(t))) {
        for word in ["tracing::", "println!", "eprintln!", "dbg!", "log::"] {
            assert!(!text.contains(word), "{path} has {word}: a credential could reach a log");
        }
    }
}

/// time-tracker.md section 13.2: the write primitives are called by the logbook only, the logbook is made by the hub for the owner's log
/// route only, and that route is the one `/time/` route that writes to Jira. A walk of names: it cannot see a function pointer, a wrapper
/// inside an allowed file, or a tool that calls the route over HTTP. Those are covered by the door tests through the real daemon
/// (`crates/kagentd/tests/log_route.rs`), the desktop tools' refusal of KAgent's window (section 13.7.1) and the MCP and shell refusals
/// (sections 13.2.1 and 13.2.2).
#[test]
fn no_route_or_tool_can_write_a_worklog() {
    let all = sources();
    let rel = |p: &str| p.rsplit_once("/src/").map(|(_, r)| r.to_string()).unwrap_or_default();
    let tests = |r: &str| r.starts_with("tracker/jira/fake") || r.starts_with("tracker/jira/contract") || r.starts_with("tracker/jira/tests") || r.starts_with("tracker/worklog/tests_") || r == "tracker/tests/log_doors.rs";
    let rules: [(&[&str], &[&str]); 3] = [
        (&["add_worklog", "update_worklog", "delete_worklog"], &["tracker/jira/mod.rs", "tracker/jira/acli.rs", "tracker/jira/mcp.rs", "tracker/jira/rest.rs", "tracker/jira/logbook.rs"]),
        (&["confirmed_add", "confirmed_update", "confirmed_delete", ".logbook(", "Logbook::new("], &["tracker/jira/logbook.rs", "tracker/jira/hub.rs", "tracker/worklog/log.rs"]),
        (&["time_log(", "log_http::"], &["tracker/worklog/log.rs", "tracker/worklog/log_http.rs", "server.rs"]),
    ];
    for (path, text) in &all {
        let r = rel(path);
        for (words, allowed) in rules {
            for word in words {
                assert!(!text.contains(word) || allowed.contains(&r.as_str()) || tests(&r), "{r} mentions {word}: only {allowed:?} may");
            }
        }
    }
    let reader = all.iter().find(|(p, _)| p.ends_with("jira/reader.rs")).unwrap();
    assert!(!reader.1.contains("add_worklog(") && !reader.1.contains("delete_worklog("), "the Reader has no write");
    let hub = all.iter().find(|(p, _)| p.ends_with("jira/hub.rs")).unwrap();
    for line in hub.1.lines().filter(|l| l.trim_start().starts_with("pub ")) {
        assert!(!line.contains("dyn Backend") && !line.contains("dyn super::Backend"), "the hub hands out a Reader or a Logbook, never a Backend: {line}");
    }
    let router = all.iter().find(|(p, _)| p.ends_with("/server.rs")).unwrap();
    let writes: Vec<&str> = router.1.lines().filter(|l| l.contains("\"/time/") && l.contains("log_http")).collect();
    assert_eq!(writes, [r#"        .route("/time/day/{date}/log", post(crate::tracker::worklog::log_http::post))"#], "one route, POST only");
    for line in router.1.lines().filter(|l| l.contains("\"/time/")) {
        let path = line.split('"').nth(1).unwrap_or("");
        assert!(!path.to_lowercase().contains("worklog") || path.ends_with("/jira/worklogs"), "{line}");
    }
}

#[test]
fn the_jira_credential_file_is_on_the_token_guards_list() {
    let guard = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kagent-core/src/agent/hooks/protect.rs")).unwrap();
    assert!(guard.contains("jira.secret"));
}

/// Second security review, nit: an empty id of the owner is refused, so an empty author (a removed user) never matches it.
#[test]
fn the_owners_id_is_never_empty() {
    use super::shape::{me, raw, Kind};
    for kind in [Kind::Cloud, Kind::Server] {
        assert!(me(kind, &serde_json::json!({"accountId": "", "name": " ", "key": ""})).is_err());
    }
    assert!(me(Kind::Cloud, &serde_json::json!({"accountId": "acc-me"})).is_ok());
    let w = raw(Kind::Cloud, &serde_json::json!({"id": "1", "author": {"accountId": ""}, "started": "2026-11-27T09:00:00.000+0100", "timeSpentSeconds": 60})).unwrap();
    assert_eq!(w.author, "", "read, and it matches nobody");
}
