//! A backup while KAgent writes (backup.md section 4): nothing torn, nothing committed before the start lost.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use super::tests::{unpacked, Home, GO};
use super::*;

#[test]
fn a_backup_while_everything_is_written_is_whole() {
    let h = Home::new();
    let big = "y".repeat(20_000);
    h.put("config/settings.json", &format!("{{\"n\":0,\"p\":\"{big}\"}}"));
    h.put("data/sessions/s.jsonl", "");
    let path = h.paths.data.join("usage.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("pragma journal_mode=wal; pragma wal_autocheckpoint=0; create table t(x integer);").unwrap();
    for i in 0..500 {
        db.execute("insert into t values (?1)", [i]).unwrap();
    }
    let stop = AtomicBool::new(false);
    let done = &stop;
    let made = std::thread::scope(|s| {
        s.spawn(move || {
            let mut i = 500;
            while !done.load(Ordering::Relaxed) {
                db.execute("insert into t values (?1)", [i]).unwrap();
                i += 1;
            }
        });
        s.spawn(|| {
            let mut n = 0;
            while !done.load(Ordering::Relaxed) {
                n += 1;
                kagent_core::atomic::write(&h.paths.config.join("settings.json"), format!("{{\"n\":{n},\"p\":\"{big}\"}}").as_bytes()).unwrap();
            }
        });
        s.spawn(|| {
            let mut f = std::fs::OpenOptions::new().append(true).open(h.paths.data.join("sessions/s.jsonl")).unwrap();
            while !done.load(Ordering::Relaxed) {
                // In two parts, so that a half line is there most of the time.
                f.write_all(b"{\"a\":").unwrap();
                f.write_all(b"1}\n").unwrap();
            }
        });
        let made: Vec<_> = (0..5).map(|_| make(&h.paths, h.to(), Utc::now(), None, &mut super::tests::NoRing, &Stop(&GO))).collect();
        done.store(true, Ordering::Relaxed);
        made
    });
    for m in made {
        let m = m.unwrap();
        assert!(m.manifest.lists.unreadable.is_empty(), "{:?}", m.manifest.lists.unreadable);
        let got = unpacked(&m.file);
        serde_json::from_slice::<serde_json::Value>(&got["config/settings.json"]).unwrap();
        for line in String::from_utf8(got["data/sessions/s.jsonl"].clone()).unwrap().lines() {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
        let copy = h.put("copy.sqlite", "");
        std::fs::write(&copy, &got["data/usage.sqlite"]).unwrap();
        let rows: i64 = rusqlite::Connection::open(&copy).unwrap().query_row("select count(*) from t where x < 500", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 500);
    }
}

#[test]
fn a_large_log_is_cut_and_copied_outside_memory() {
    let h = Home::new();
    let mut f = std::fs::File::create(h.paths.data.join("scorecard.jsonl")).unwrap();
    let line = format!("{{\"a\":\"{}\"}}\n", "z".repeat(1000));
    let n = (33 << 20) / line.len();
    f.write_all(line.repeat(n).as_bytes()).unwrap();
    f.write_all(b"{\"half").unwrap();
    let m = make(&h.paths, h.to(), Utc::now(), None, &mut super::tests::NoRing, &Stop(&GO)).unwrap();
    assert_eq!(m.manifest.files[0].size, (line.len() * n) as u64);
}
