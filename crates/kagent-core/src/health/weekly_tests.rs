//! The weekly check's findings and words (docs/specs/health.md section 9), on samples.

use super::super::collect::Ran;
use super::super::disk::parse_df;
use super::super::model::*;
use super::super::tests::Fake;
use super::super::tests_group::empty_facts;
use super::*;

const NOW: i64 = 1_800_000_000;

fn crash(program: &str, days_ago: i64, n: usize) -> Vec<CoreEntry> {
    (0..n).map(|i| CoreEntry { time: NOW - days_ago * DAY - i as i64, pid: 1, uid: 1000, sig: 6, corefile: "present".into(), exe: format!("/opt/x/{program}"), size: 1 }).collect()
}

fn unit(name: &str) -> FailedUnit {
    FailedUnit { name: name.into(), description: String::new(), since: String::new() }
}

fn fs(used_pct: u32, mount: &str) -> Probe<Vec<super::super::disk::FileSystem>> {
    let sample = format!("Filesystem Type 1B-blocks Used Avail Mounted on\n/dev/sda1 ext4 1000 {used} {avail} {mount}\n", used = used_pct * 10, avail = (100 - used_pct) * 10);
    Probe::ok("df", parse_df(&sample))
}

fn run(f: &Facts, fs: &Probe<Vec<super::super::disk::FileSystem>>, j: &Probe<u64>, t: &Thresholds) -> (Vec<Finding>, NotRead) {
    evaluate(f, fs, j, t, NOW)
}

#[test]
fn journal_errors_are_the_non_empty_lines() {
    assert_eq!(parse_journal_errors("a\n\n  \nb\n-- No entries --\n"), 2);
    assert_eq!(parse_journal_errors(""), 0);
}

#[tokio::test]
async fn the_journal_collector_says_when_it_could_not_read() {
    let missing = Fake(Default::default());
    let p = collect_journal_errors(&missing).await;
    assert!(p.get().is_none() && p.unavailable.as_deref() == Some("journalctl is not installed"), "never a zero: {p:?}");
    let mut m = std::collections::HashMap::new();
    m.insert("journalctl -p err --since -1d -o cat -q --no-pager".to_string(), Ran::Out("x\ny\nz\n".into()));
    assert_eq!(collect_journal_errors(&Fake(m)).await.get(), Some(&3));
}

#[test]
fn every_threshold_is_a_finding_at_its_limit_and_none_just_under() {
    let t = Thresholds::default();
    let j_under = Probe::ok("j", 199u64);
    let j_at = Probe::ok("j", 200u64);
    // Crashes: 3 in 7 days is a finding, 2 is not; a crash 8 days ago does not count.
    let mut f = empty_facts();
    f.crashes = Probe::ok("c", [crash("jcef_helper", 1, 2), crash("other", 8, 5)].concat());
    assert!(run(&f, &fs(50, "/"), &j_under, &t).0.is_empty(), "2 crashes of one, 5 old ones of another");
    f.crashes = Probe::ok("c", [crash("jcef_helper", 1, 3), crash("brave", 2, 4)].concat());
    let (found, _) = run(&f, &fs(50, "/"), &j_under, &t);
    assert_eq!(found.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["4 crashes of brave in 7 days", "3 crashes of jcef_helper in 7 days"], "one finding per program, the worst first");
    // Failed units: system and user together.
    let mut f = empty_facts();
    assert!(run(&f, &fs(50, "/"), &j_under, &t).0.is_empty(), "no failed unit, no finding");
    f.failed_user = Probe::ok("u", vec![unit("a.service")]);
    assert_eq!(run(&f, &fs(50, "/"), &j_under, &t).0, [Finding { id: "units".into(), text: "1 failed unit".into(), value: 1 }]);
    let t2 = Thresholds { failed_units: 2, ..t };
    assert!(run(&f, &fs(50, "/"), &j_under, &t2).0.is_empty());
    f.failed_system = Probe::ok("s", vec![unit("b.service")]);
    assert_eq!(run(&f, &fs(50, "/"), &j_under, &t2).0[0].text, "2 failed units");
    // Disk: 90 % used is 10 % free: not under the limit; 91 % is.
    let f = empty_facts();
    assert!(run(&f, &fs(90, "/"), &j_under, &t).0.is_empty());
    assert_eq!(run(&f, &fs(91, "/data"), &j_under, &t).0[0].text, "/data has 9 % free");
    // Journal: 200 is a finding.
    assert_eq!(run(&f, &fs(50, "/"), &j_at, &t).0[0].text, "200 error lines in the journal in 24 hours");
}

#[test]
fn what_could_not_be_read_is_named_and_never_counted_as_nothing() {
    let mut f = empty_facts();
    f.crashes = Probe::na("c", "coredumpctl is not installed");
    let (found, not_read) = run(&f, &Probe::na("df", "df is not installed"), &Probe::na("j", "journalctl is not installed"), &Thresholds::default());
    assert!(found.is_empty());
    assert_eq!(not_read, ["crashes: coredumpctl is not installed", "disks: df is not installed", "journal: journalctl is not installed"]);
    let line = result_line(&found, None, &not_read);
    assert!(line.starts_with("nothing to do") && line.contains("Not read: crashes: coredumpctl is not installed"), "{line}");
}

#[test]
fn the_words_of_the_notice_and_the_result() {
    let two = vec![Finding { id: "a".into(), text: "3 crashes of x in 7 days".into(), value: 3 }, Finding { id: "b".into(), text: "1 failed unit".into(), value: 1 }];
    assert_eq!(notice_text(&two), "Health check: 2 things need a look: 3 crashes of x in 7 days; 1 failed unit");
    assert_eq!(notice_text(&two[1..]), "Health check: 1 thing needs a look: 1 failed unit");
    let many: Vec<Finding> = (0..7).map(|i| Finding { id: i.to_string(), text: format!("f{i}"), value: 1 }).collect();
    assert!(notice_text(&many).ends_with("f4; and 2 more"), "{}", notice_text(&many));
    assert_eq!(result_line(&[], None, &[]), "nothing to do");
    assert_eq!(result_line(&[], Some("removed 2 of KAgent's own temp files (1 MB)"), &[]), "nothing to do. removed 2 of KAgent's own temp files (1 MB)");
}
