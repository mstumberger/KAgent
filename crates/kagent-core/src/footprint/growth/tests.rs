//! The rules of the table in docs/specs/footprint.md section 7.2, on temporary folders and an injected clock.

use std::path::Path;

use super::*;

pub(super) const NOW: i64 = 2_000_000_000;

pub(super) fn put(p: &Path, bytes: usize, age_secs: i64) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, vec![b'x'; bytes]).unwrap();
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs((NOW - age_secs) as u64);
    std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

fn names(report: &Report, store: &str) -> (u64, u64) {
    report.trimmed.iter().find(|t| t.store == store).map_or((0, 0), |t| (t.files, t.bytes))
}

#[test]
fn screenshots_go_by_age_then_by_size_and_a_fresh_one_stays() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("screenshots");
    put(&s.join("old.png"), 100, 8 * DAY);
    put(&s.join("week.png"), 100, 6 * DAY);
    put(&s.join("fresh.png"), 100, 60);
    let r = sweep(d.path(), &Caps::default(), NOW);
    assert_eq!(names(&r, "screenshots"), (1, 100));
    assert!(!s.join("old.png").exists() && s.join("week.png").exists() && s.join("fresh.png").exists());
    // 0 days: no age limit at all.
    put(&s.join("old.png"), 100, 800 * DAY);
    let r = sweep(d.path(), &Caps { screenshot_days: 0, ..Caps::default() }, NOW);
    assert_eq!(names(&r, "screenshots"), (0, 0));
    assert!(s.join("old.png").exists());
}

#[test]
fn the_routers_prompt_cache_is_cut_to_its_cap_oldest_first_and_never_a_file_of_the_last_hour() {
    let d = tempfile::tempdir().unwrap();
    let c = d.path().join("prompt-cache");
    let half = (MB / 2) as usize;
    put(&c.join("a.bin"), half, 3 * DAY);
    put(&c.join("b.bin"), half, 2 * DAY);
    put(&c.join("c.bin"), half, DAY);
    put(&c.join("fresh.bin"), half, 60);
    let r = sweep(d.path(), &Caps { prompt_cache_max_mb: 1, ..Caps::default() }, NOW);
    assert_eq!(names(&r, "prompt-cache"), (2, MB), "2 MB over a 1 MB cap: the two oldest go");
    assert!(!c.join("a.bin").exists() && !c.join("b.bin").exists() && c.join("c.bin").exists() && c.join("fresh.bin").exists());
    assert!(r.stores.iter().any(|s| s.id == "prompt-cache" && s.cap == Some(MB)));
    // Under the default cap nothing goes, and an old `.tmp` in it is not the temp-file rule's.
    put(&c.join("x.tmp"), 10, 9 * DAY);
    assert!(sweep(d.path(), &Caps::default(), NOW).trimmed.is_empty() && c.join("x.tmp").exists());
}

#[test]
fn logs_are_cut_to_the_size_oldest_first_and_never_the_last_day() {
    let d = tempfile::tempdir().unwrap();
    let l = d.path().join("logs");
    let mb = MB as usize;
    put(&l.join("kagentd.log.1"), 3 * mb, 5 * DAY);
    put(&l.join("kagentd.log.2"), 3 * mb, 3 * DAY);
    put(&l.join("kagentd.log.3"), 3 * mb, 2 * HOUR_);
    let caps = Caps { logs_max_mb: 5, ..Caps::default() };
    let r = sweep(d.path(), &caps, NOW);
    // 9 MB over a 5 MB cap: the two oldest go; the file of the last hours stays, over the cap or not.
    assert_eq!(names(&r, "logs"), (2, 6 * MB));
    assert!(!l.join("kagentd.log.1").exists() && !l.join("kagentd.log.2").exists() && l.join("kagentd.log.3").exists());
    let r = sweep(d.path(), &Caps { logs_max_mb: 1, ..Caps::default() }, NOW);
    assert_eq!(names(&r, "logs"), (0, 0), "the newest file is never trimmed, whatever the cap");
}
const HOUR_: i64 = HOUR;

#[test]
fn task_output_and_session_images_follow_their_days_and_the_text_stays() {
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("task-out/bg_1.log"), 10, 20 * DAY);
    put(&d.path().join("task-out/bg_2.log"), 10, 2 * DAY);
    let img = d.path().join("sessions/s1.images");
    put(&img.join("a.png"), 70 * 1024, 100 * DAY);
    put(&img.join("a.json"), 100, 100 * DAY);
    put(&img.join("small.png"), 1024, 100 * DAY);
    put(&img.join("b.jpg"), 70 * 1024, 10 * DAY);
    put(&d.path().join("sessions/s1.jsonl"), 100, 400 * DAY);
    put(&d.path().join("sessions/s1.artifacts/pic.png"), 70 * 1024, 400 * DAY);
    let r = sweep(d.path(), &Caps::default(), NOW);
    assert_eq!(names(&r, "task-out"), (1, 10));
    assert_eq!(names(&r, "session images"), (1, 70 * 1024));
    for kept in ["sessions/s1.images/a.json", "sessions/s1.images/small.png", "sessions/s1.images/b.jpg", "sessions/s1.jsonl", "sessions/s1.artifacts/pic.png", "task-out/bg_2.log"] {
        assert!(d.path().join(kept).exists(), "{kept}");
    }
    assert!(!d.path().join("sessions/s1.images/a.png").exists());
    // imageDays 0: never by age.
    put(&img.join("a.png"), 70 * 1024, 900 * DAY);
    assert_eq!(names(&sweep(d.path(), &Caps { image_days: 0, ..Caps::default() }, NOW), "session images"), (0, 0));
}

#[test]
fn a_browser_cache_over_the_cap_goes_whole_unless_the_profile_is_in_use() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("app-profile");
    put(&p.join("Default/Cache/data_0"), 3 * MB as usize, 1);
    put(&p.join("Default/Code Cache/js/x"), 3 * MB as usize, 1);
    put(&p.join("Default/Cookies"), 1000, 1);
    put(&p.join("Local State"), 1000, 1);
    put(&d.path().join("browser-profile/Default/Cache/data_0"), 3 * MB as usize, 1);
    let caps = Caps { cache_max_mb: 5, ..Caps::default() };
    // 6 MB over 5 MB, but the window runs.
    std::os::unix::fs::symlink("host-123", p.join("SingletonLock")).unwrap();
    let r = sweep(d.path(), &caps, NOW);
    assert!(r.trimmed.is_empty() && r.skipped.iter().any(|s| s.store == "app-profile cache" && s.why.contains("in use")), "{r:?}");
    std::fs::remove_file(p.join("SingletonLock")).unwrap();
    let r = sweep(d.path(), &caps, NOW);
    assert_eq!(names(&r, "app-profile cache"), (2, 6 * MB));
    assert!(p.join("Default/Cookies").exists() && p.join("Local State").exists());
    assert!(d.path().join("browser-profile/Default/Cache/data_0").exists(), "the agent's browser is not swept");
    // Under the cap nothing goes.
    put(&p.join("Default/Cache/data_0"), 1000, 1);
    assert!(sweep(d.path(), &caps, NOW).trimmed.is_empty());
}

#[test]
fn only_old_tmp_files_of_an_atomic_write_go_and_not_in_the_profiles() {
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("tasks.tmp"), 5, 3 * DAY);
    put(&d.path().join("sessions/s.tmp"), 5, 3 * DAY);
    put(&d.path().join("fresh.tmp"), 5, 60);
    put(&d.path().join("tasks.json"), 5, 30 * DAY);
    put(&d.path().join("models/big.tmp"), 5, 30 * DAY);
    put(&d.path().join("app-profile/x.tmp"), 5, 30 * DAY);
    put(&d.path().join("window-profile/x.tmp"), 5, 30 * DAY);
    put(&d.path().join("sessions/deeper/s.tmp"), 5, 30 * DAY);
    let r = sweep(d.path(), &Caps::default(), NOW);
    assert_eq!(names(&r, "temp files"), (2, 10));
    for kept in ["fresh.tmp", "tasks.json", "models/big.tmp", "app-profile/x.tmp", "window-profile/x.tmp", "sessions/deeper/s.tmp"] {
        assert!(d.path().join(kept).exists(), "{kept}");
    }
}

#[test]
fn the_same_folder_and_clock_give_the_same_report() {
    let make = || {
        let d = tempfile::tempdir().unwrap();
        for i in 0..5 {
            put(&d.path().join(format!("screenshots/{i}.png")), 10 + i, (8 + i as i64) * DAY);
        }
        put(&d.path().join("logs/a.log"), 10, 3 * DAY);
        d
    };
    let (a, b) = (make(), make());
    let (mut ra, mut rb) = (sweep(a.path(), &Caps::default(), NOW), sweep(b.path(), &Caps::default(), NOW));
    for r in [&mut ra, &mut rb] {
        r.stores.iter_mut().for_each(|s| s.path.clear());
    }
    assert_eq!(ra, rb);
    assert_eq!(names(&ra, "screenshots"), (5, 10 + 11 + 12 + 13 + 14));
    assert!(ra.line().contains("screenshots: 5 file(s)"));
    assert_eq!(sweep(a.path(), &Caps::default(), NOW).line(), "nothing to trim");
}

#[test]
fn a_store_that_is_a_link_is_skipped_and_what_it_points_at_is_not_touched() {
    let d = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    put(&outside.path().join("a.png"), 100, 400 * DAY);
    std::fs::create_dir_all(d.path()).unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join("screenshots")).unwrap();
    // A link inside a store pointing out is ignored too.
    put(&d.path().join("logs/new.log"), 10, 400 * DAY);
    std::os::unix::fs::symlink(outside.path().join("a.png"), d.path().join("logs/link.log")).unwrap();
    let r = sweep(d.path(), &Caps { logs_max_mb: 5, ..Caps::default() }, NOW);
    assert!(r.skipped.iter().any(|s| s.store == "screenshots" && s.why.contains("symbolic link")), "{r:?}");
    assert!(outside.path().join("a.png").exists());
    assert_eq!(r.stores.iter().find(|s| s.id == "screenshots").unwrap().bytes, 0, "a link is not counted");
}

#[test]
fn a_missing_data_folder_is_an_error_line_not_a_panic() {
    let r = sweep(Path::new("/nonexistent/kagent-sweep-test"), &Caps::default(), NOW);
    assert_eq!((r.errors.len(), r.trimmed.len(), r.stores.len()), (1, 0, 0));
}

#[test]
fn the_wal_files_are_listed_with_their_sizes() {
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("net.sqlite-wal"), 20, 1);
    put(&d.path().join("net.sqlite"), 20, 1);
    let w = wal_files(d.path());
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].1, 20);
}
