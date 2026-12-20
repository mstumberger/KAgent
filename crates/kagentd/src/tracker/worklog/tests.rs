//! The day files: the owner's format kept, saved atomically, and logged rows left alone (time-tracker.md section 12.4). Folders are
//! temporary and every row is invented.

use std::os::unix::fs::PermissionsExt;

use chrono::NaiveDate;
use serde_json::json;

use super::*;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn write(folder: &Path, rel: &str, text: &str) -> PathBuf {
    let p = folder.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

const FILE: &str = r#"{
  "date": "2026-11-27",
  "note": "kept as it is",
  "rows": [
    {"start": "09:00", "end": "10:00", "issue": "KA-1", "comment": "planned", "estimated": true, "evidence": "", "color": "blue"},
    {"start": "10:00", "end": "11:30", "issue": "KA-2", "comment": "done", "estimated": false, "evidence": ["git"], "worklogId": "10001", "color": "green"}
  ]
}
"#;

fn row(start: &str, end: &str, issue: &str) -> Row {
    Row { start: start.into(), end: end.into(), issue: issue.into(), comment: String::new(), estimated: true, evidence: json!(""), worklog_id: None, extra: Map::new() }
}

#[test]
fn a_file_is_read_and_written_back_with_every_field_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "November/2026-11-27.json", FILE);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let l = read(dir.path(), d("2026-11-27")).unwrap();
    assert!(l.exists && l.file.rows.len() == 2 && l.file.rows[1].logged() && !l.file.rows[0].logged());
    assert_eq!(l.file.rows.iter().map(Row::seconds).collect::<Vec<_>>(), [3600, 5400]);
    let mut rows = l.file.rows.clone();
    rows[0].comment = "planned, edited".into();
    rows.push(row("13:00", "13:15", "ka-3"));
    let saved = save(dir.path(), d("2026-11-27"), &l.version, rows).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!((v["note"].as_str(), v["rows"][0]["color"].as_str(), v["rows"][1]["color"].as_str()), (Some("kept as it is"), Some("blue"), Some("green")), "{text}");
    assert_eq!((v["rows"][1]["worklogId"].as_str(), v["rows"][1]["evidence"].clone()), (Some("10001"), json!(["git"])), "{text}");
    assert_eq!((v["rows"][0]["comment"].as_str(), v["rows"][2]["issue"].as_str()), (Some("planned, edited"), Some("KA-3")), "{text}");
    assert!(text.find("\"date\"").unwrap() < text.find("\"rows\"").unwrap() && text.find("\"start\"").unwrap() < text.find("\"end\"").unwrap(), "the plan's order: {text}");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640, "the mode of the file is kept");
    assert_eq!(saved.version, version_of(text.as_bytes()));
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
    assert_eq!(leftovers, ["2026-11-27.json"], "no temporary file is left: {leftovers:?}");
}

#[test]
fn a_new_day_gets_the_english_month_folder_and_an_empty_day_gets_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let none = read(dir.path(), d("2026-03-05")).unwrap();
    assert!(!none.exists && none.version == "none" && none.file.rows.is_empty());
    save(dir.path(), d("2026-03-05"), "none", Vec::new()).unwrap();
    assert!(!dir.path().join("March").exists(), "nothing to write");
    let l = save(dir.path(), d("2026-03-05"), "none", vec![row("08:00", "08:30", "KA-1")]).unwrap();
    assert!(dir.path().join("March/2026-03-05.json").is_file());
    let text = std::fs::read_to_string(dir.path().join("March/2026-03-05.json")).unwrap();
    assert!(text.contains("\"date\": \"2026-03-05\"") && text.contains("\"evidence\": \"\""), "{text}");
    save(dir.path(), d("2026-03-05"), &l.version, Vec::new()).unwrap();
    assert!(std::fs::read_to_string(dir.path().join("March/2026-03-05.json")).unwrap().contains("\"rows\": []"), "an existing file gets no rows");
}

#[test]
fn a_file_in_another_folder_under_the_folder_is_found() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Nov-2026/2026-11-27.json", FILE);
    assert_eq!(read(dir.path(), d("2026-11-27")).unwrap().file.rows.len(), 2);
    assert!(locate(dir.path(), d("2026-11-27")).ends_with("Nov-2026/2026-11-27.json"));
}

#[test]
fn a_file_that_changed_since_it_was_read_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "November/2026-11-27.json", FILE);
    let l = read(dir.path(), d("2026-11-27")).unwrap();
    std::fs::write(&path, FILE.replace("planned", "changed by the old script")).unwrap();
    assert_eq!(save(dir.path(), d("2026-11-27"), &l.version, l.file.rows.clone()).unwrap_err(), "conflict");
    assert!(std::fs::read_to_string(&path).unwrap().contains("changed by the old script"));
}

/// time-tracker.md section 12.4 as K5 changed it (13.5): a logged row keeps its ticket and its id and stays; its times and comment may change.
#[test]
fn a_logged_row_keeps_its_ticket_and_id_and_is_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "November/2026-11-27.json", FILE);
    let l = read(dir.path(), d("2026-11-27")).unwrap();
    let go = |rows: Vec<Row>| save(dir.path(), d("2026-11-27"), &l.version, rows);
    let mut moved = l.file.rows.clone();
    moved[1].issue = "KA-9".into();
    assert!(go(moved).unwrap_err().contains("logged in Jira"), "its ticket");
    let mut renumbered = l.file.rows.clone();
    renumbered[1].worklog_id = Some(json!("424242"));
    assert!(go(renumbered).unwrap_err().contains("logged in Jira"), "its id");
    assert!(go(vec![l.file.rows[0].clone()]).unwrap_err().contains("logged in Jira"), "removing it");
    let mut invented = l.file.rows.clone();
    invented[0].worklog_id = Some(json!("99999"));
    assert!(go(invented).unwrap_err().contains("logged in Jira"), "a row cannot claim a worklog");
    assert!(go(l.file.rows.clone()).is_ok(), "unchanged is fine");
    let now = read(dir.path(), d("2026-11-27")).unwrap();
    let mut edited = now.file.rows.clone();
    edited[1].comment = "said better".into();
    let saved = save(dir.path(), d("2026-11-27"), &now.version, edited).expect("an edit of a logged row's comment is kept: it is then changed since logged");
    assert!(saved.file.rows[1].logged() && saved.file.rows[1].comment == "said better");
}

#[test]
fn only_the_log_route_sets_or_takes_out_an_id_and_only_on_the_version_it_read() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "November/2026-11-27.json", FILE);
    let l = read(dir.path(), d("2026-11-27")).unwrap();
    assert_eq!(set_logged(dir.path(), d("2026-11-27"), "stale", 0, Some("7")).unwrap_err(), "conflict");
    let a = set_logged(dir.path(), d("2026-11-27"), &l.version, 0, Some("7")).unwrap();
    assert_eq!(a.file.rows[0].worklog_id, Some(json!("7")));
    let b = set_logged(dir.path(), d("2026-11-27"), &a.version, 1, None).unwrap();
    assert!(!b.file.rows[1].logged(), "a deleted worklog makes the row a proposal again");
    assert!(set_logged(dir.path(), d("2026-11-27"), &b.version, 9, Some("1")).is_err());
    let text = std::fs::read_to_string(dir.path().join("November/2026-11-27.json")).unwrap();
    assert!(text.contains("kept as it is") && text.contains("\"color\": \"green\""), "the rest of the file stays");
}

#[test]
fn bad_rows_are_refused_with_the_row_number() {
    let dir = tempfile::tempdir().unwrap();
    let bad = |rows: Vec<Row>| save(dir.path(), d("2026-11-27"), "none", rows).unwrap_err();
    assert!(bad(vec![row("09:00", "10:00", "not a key")]).contains("row 1"));
    assert!(bad(vec![row("09:00", "10:00", "KA-1"), row("11:00", "10:00", "KA-1")]).contains("row 2: the end is after the start"));
    assert!(bad(vec![row("9am", "10:00", "KA-1")]).contains("times like 09:30"));
    let mut long = row("09:00", "10:00", "KA-1");
    long.comment = "x".repeat(2001);
    assert!(bad(vec![long]).contains("2000"));
    let mut ctl = row("09:00", "10:00", "KA-1");
    ctl.comment = "bell\u{7}".into();
    assert!(bad(vec![ctl]).contains("comment"));
    assert!(bad((0..101).map(|_| row("09:00", "10:00", "KA-1")).collect()).contains("at most 100"));
    assert!(!dir.path().join("November").exists(), "nothing was written");
}

#[test]
fn a_file_that_is_not_a_day_file_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "November/2026-11-27.json", "[1, 2");
    assert!(read(dir.path(), d("2026-11-27")).unwrap_err().contains("left as it is"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[1, 2");
}

#[test]
fn the_folder_setting_takes_an_absolute_path_or_a_home_path_only() {
    use crate::tracker::jira::config::WorklogSection;
    assert!(WorklogSection { folder: "relative".into(), ..Default::default() }.check().is_err());
    assert!(WorklogSection { folder: "~/work/log".into(), ..Default::default() }.check().is_ok());
    assert!(WorklogSection::default().path().is_none());
    assert!(WorklogSection { target_min: 10, ..Default::default() }.check().is_err() && WorklogSection { slot_min: 0, ..Default::default() }.check().is_err());
}
