use super::*;

fn p(id: &str, value: u64) -> Point {
    Point { id: id.into(), text: format!("{id} {value}"), value }
}

fn run(time: i64, findings: Vec<Point>) -> Run {
    Run { time, findings, unread: vec![] }
}

fn hist(runs: Vec<Run>) -> History {
    let mut h = History::empty();
    for r in runs {
        h.push(r);
    }
    h
}

fn change(t: &[Trend], id: &str) -> (Change, i64) {
    let x = t.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("no {id}"));
    (x.change, x.since)
}

#[test]
fn an_empty_history_has_no_trend_and_one_run_is_all_new() {
    assert!(History::empty().trend().is_empty());
    let t = hist(vec![run(100, vec![p("units", 2)])]).trend();
    assert_eq!(change(&t, "units"), (Change::New, 100));
    assert_eq!(trend_line(&t), None);
}

#[test]
fn every_change_is_named_against_the_run_before() {
    let before = run(100, vec![p("units", 2), p("journal", 500), p("crash:x", 3), p("disk:/", 95)]);
    let now = run(200, vec![p("units", 3), p("journal", 300), p("crash:x", 3), p("disk:/home", 92)]);
    let t = hist(vec![before, now]).trend();
    assert_eq!(change(&t, "units"), (Change::Worse, 100));
    assert_eq!(change(&t, "journal"), (Change::Better, 100));
    assert_eq!(change(&t, "crash:x"), (Change::Same, 100));
    assert_eq!(change(&t, "disk:/home"), (Change::New, 200));
    assert_eq!(change(&t, "disk:/"), (Change::Gone, 100));
}

#[test]
fn since_is_the_start_of_the_unbroken_row() {
    let t = hist(vec![run(1, vec![p("units", 1)]), run(2, vec![]), run(3, vec![p("units", 1)]), run(4, vec![p("units", 1)]), run(5, vec![p("units", 2)])]).trend();
    assert_eq!(change(&t, "units"), (Change::Worse, 3));
}

#[test]
fn a_run_that_could_not_read_the_area_neither_breaks_nor_continues_the_row() {
    let mut gap = run(2, vec![]);
    gap.unread = vec!["journal".into()];
    let t = hist(vec![run(1, vec![p("journal", 300)]), gap, run(3, vec![p("journal", 300)])]).trend();
    assert_eq!(change(&t, "journal"), (Change::New, 1));
    // The latest run could not read the journal: its old finding is not "gone".
    let mut blind = run(4, vec![]);
    blind.unread = vec!["journal".into()];
    let t = hist(vec![run(3, vec![p("journal", 300)]), blind]).trend();
    assert!(t.is_empty());
}

#[test]
fn a_finished_problem_says_since_when_it_had_lasted() {
    let t = hist(vec![run(1, vec![p("units", 1)]), run(2, vec![p("units", 1)]), run(3, vec![])]).trend();
    assert_eq!(change(&t, "units"), (Change::Gone, 1));
    assert!(trend_line(&t).unwrap().starts_with("Trend: units 1: gone since "));
}

#[test]
fn only_twelve_runs_are_kept() {
    let h = hist((0..20).map(|i| run(i, vec![])).collect());
    assert_eq!(h.runs.len(), MAX_RUNS);
    assert_eq!(h.runs[0].time, 8);
}

#[test]
fn the_file_round_trips_and_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h.json");
    let h = hist(vec![run(1, vec![p("units", 1)])]);
    h.save(&path).unwrap();
    assert_eq!(History::load(&path), h);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_missing_damaged_or_foreign_file_is_an_empty_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h.json");
    assert!(History::load(&path).runs.is_empty());
    std::fs::write(&path, "{ not json").unwrap();
    assert!(History::load(&path).runs.is_empty());
    std::fs::write(&path, r#"{"version":9,"runs":[{"time":1,"findings":[]}]}"#).unwrap();
    assert!(History::load(&path).runs.is_empty());
}

#[test]
fn unread_areas_are_the_words_before_the_colon() {
    assert_eq!(unread_areas(&["journal: journalctl is not installed".into(), "failed units: x".into()]), ["journal", "failed units"]);
}
